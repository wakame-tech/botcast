//! ジョブを CMS などのレコードで受け付けて実行する、汎用のジョブランナー。
//!
//! ジョブを積む側はレコード（`status: queued`）を作るだけで、worker に直接つながない。
//! worker は置き場（[`JobStore`]）を読みに行き（外への通信だけ）、楽観ロック（`If-Match` など）で
//! `running` にして 1 件ずつ取り、種類（`args.type`）ごとに登録した [`JobHandler`] で実行して、
//! 結果（`succeeded` / `failed`・エラー・トークン数・結果の JSON・トレース ID）を書き戻す。
//!
//! - 認可は [`JobHandler::authorize`]（必須）で、実行の前に必ず呼ぶ。持ち主（`owner_id`）の無いジョブは実行しない
//! - `queue` ごとに [`JobRunner`] を分け、枠（同時実行数）を分ける（対話的な処理を長いジョブで待たせない）
//! - ハンドラーがジョブのレコードに上げたファイル（`output_*`）は、終了時の書き戻しで消さない
//! - 種類ごとのタイムアウト（[`JobHandler::timeout`]）を過ぎたら実行を打ち切って `failed` にする
//!
//! アプリ固有のもの（置き場の実装・ジョブの種類・持ち主の確かめ方）はアプリ側に置く。

use crate::agent::Usage;
use crate::trace_context;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tracing::{field::Empty, Instrument};
use tracing_opentelemetry::OpenTelemetrySpanExt;

/// 置き場を読みに行く間隔
pub const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// 1 回に読む `queued` のジョブの数（取れないジョブがあっても後ろのジョブに進めるよう、空き枠より多めに読む）
pub const QUEUED_PAGE: u32 = 20;
/// 既定の queue
pub const DEFAULT_QUEUE: &str = "default";
/// ハンドラーがジョブのレコードに上げるファイルのフィールド名の接頭辞（`output_0` など）
pub const OUTPUT_PREFIX: &str = "output_";
/// [`JobHandler::timeout`] の既定
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3600);
/// 終わったときの書き戻しの前にレコードを読み直す回数
const REREAD_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
}

impl JobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Running => "running",
            JobStatus::Succeeded => "succeeded",
            JobStatus::Failed => "failed",
        }
    }
}

/// ジョブのレコードの `data`
#[derive(Debug, Clone, PartialEq)]
pub struct JobData {
    /// ジョブの引数。`type` で種類を表す（実行するときにハンドラーが解釈する）
    pub args: Value,
    pub status: JobStatus,
    /// どの [`JobRunner`] が取るか（既定 [`DEFAULT_QUEUE`]）
    pub queue: String,
    pub error: Option<String>,
    /// ジョブを作ったときの trace context（W3C `traceparent`）。実行の span の親にする
    pub traceparent: Option<String>,
    /// ジョブを実行したトレースの ID
    pub trace_id: Option<String>,
    /// LLM のトークン数の合計（失敗したジョブの分も残す）
    pub usage: Option<Usage>,
    /// ハンドラーが返した結果の JSON（出力のファイルのフィールド名など）
    pub result: Option<Value>,
    pub worker_id: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// ハンドラーが上げたファイル（`output_*` → ファイルの情報）
    pub outputs: BTreeMap<String, Value>,
}

impl JobData {
    /// 積んだばかりのジョブ
    pub fn queued(args: Value, queue: &str, traceparent: Option<String>) -> Self {
        Self {
            args,
            status: JobStatus::Queued,
            queue: queue.to_string(),
            error: None,
            traceparent,
            trace_id: None,
            usage: None,
            result: None,
            worker_id: None,
            started_at: None,
            finished_at: None,
            outputs: BTreeMap::new(),
        }
    }

    /// ジョブの種類（`args.type`）
    pub fn kind(&self) -> &str {
        self.args["type"].as_str().unwrap_or_default()
    }

    /// レコードの `data` を寛容に読む。`status` さえ読めれば、ほかの項目は形が違えば無いものとする
    /// （持ち主が書いた壊れた項目でジョブが読めず、`queued` のまま残ってキューを詰まらせないように）
    pub fn from_value(data: &Value) -> Option<Self> {
        let text = |key: &str| data[key].as_str().map(str::to_string);
        let outputs = data
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| k.starts_with(OUTPUT_PREFIX))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            args: data["args"].clone(),
            status: serde_json::from_value(data["status"].clone()).ok()?,
            queue: text("queue").unwrap_or_else(|| DEFAULT_QUEUE.to_string()),
            error: text("error"),
            traceparent: text("traceparent"),
            trace_id: text("trace_id"),
            usage: serde_json::from_value(data["usage"].clone()).ok(),
            result: data.get("result").filter(|v| !v.is_null()).cloned(),
            worker_id: text("worker_id"),
            started_at: text("started_at"),
            finished_at: text("finished_at"),
            outputs,
        })
    }

    /// レコードの `data` にする（無い項目は書かない）
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("args".into(), self.args.clone());
        m.insert("status".into(), self.status.as_str().into());
        m.insert("queue".into(), self.queue.clone().into());
        let mut opt = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                m.insert(k.into(), v);
            }
        };
        opt("error", self.error.clone().map(Value::from));
        opt("traceparent", self.traceparent.clone().map(Value::from));
        opt("trace_id", self.trace_id.clone().map(Value::from));
        opt(
            "usage",
            self.usage.and_then(|u| serde_json::to_value(u).ok()),
        );
        opt("result", self.result.clone());
        opt("worker_id", self.worker_id.clone().map(Value::from));
        opt("started_at", self.started_at.clone().map(Value::from));
        opt("finished_at", self.finished_at.clone().map(Value::from));
        for (k, v) in &self.outputs {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }

    /// worker が取ったときの `data`。クライアントが書いた結果の項目・ファイルは消す
    pub fn claimed(&self, worker_id: &str, now: String) -> Self {
        Self {
            status: JobStatus::Running,
            error: None,
            trace_id: None,
            usage: None,
            result: None,
            worker_id: Some(worker_id.to_string()),
            started_at: Some(now),
            finished_at: None,
            outputs: BTreeMap::new(),
            ..self.clone()
        }
    }

    /// 実行を終えたときの `data`
    pub fn finished(
        &self,
        result: &Result<(), String>,
        output: JobOutput,
        trace_id: Option<String>,
        now: String,
    ) -> Self {
        Self {
            status: if result.is_ok() {
                JobStatus::Succeeded
            } else {
                JobStatus::Failed
            },
            error: result.as_ref().err().cloned(),
            usage: output.usage,
            result: output.result,
            trace_id,
            finished_at: Some(now),
            ..self.clone()
        }
    }

    /// トレース ID（実行したトレース、まだなら積んだときのトレース）
    pub fn trace_id(&self) -> Option<String> {
        self.trace_id
            .clone()
            .or_else(|| trace_id_of(self.traceparent.as_deref()?))
    }
}

fn traceparent_params(traceparent: &str) -> HashMap<String, Value> {
    HashMap::from([(
        trace_context::TRACEPARENT_PARAM.to_string(),
        Value::String(traceparent.to_string()),
    )])
}

fn trace_id_of(traceparent: &str) -> Option<String> {
    trace_context::trace_id_from_params(&traceparent_params(traceparent))
}

/// ジョブのレコード
#[derive(Debug, Clone, PartialEq)]
pub struct JobRecord {
    pub id: String,
    pub owner_id: Option<String>,
    pub version: i64,
    pub created_at: Option<String>,
    pub data: JobData,
}

impl JobRecord {
    /// `{ id, owner_id, version, created_at, data }` の JSON（CMS のレコード）から読む
    pub fn from_record(record: &Value) -> Option<Self> {
        Some(Self {
            id: record["id"].as_str()?.to_string(),
            owner_id: record["owner_id"].as_str().map(str::to_string),
            version: record["version"].as_i64()?,
            created_at: record["created_at"].as_str().map(str::to_string),
            data: JobData::from_value(&record["data"])?,
        })
    }
}

/// ジョブの置き場（CMS など）
#[async_trait]
pub trait JobStore: Send + Sync {
    /// `queue` の、指定した状態のジョブを古い順に `limit` 件
    async fn list(
        &self,
        status: JobStatus,
        queue: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<JobRecord>>;
    /// 1 件。無ければ `None`
    async fn get(&self, id: &str) -> anyhow::Result<Option<JobRecord>>;
    /// `version` のままなら `data` を書き、新しい `version` を返す。間に書き込みがあったら `None`
    async fn update_if(
        &self,
        id: &str,
        version: i64,
        data: &JobData,
    ) -> anyhow::Result<Option<i64>>;
    /// `data` を書く（置き換える）
    async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()>;
    /// ジョブと、そのレコードに上げたファイル（`files`）を消す（[`JobRunner::with_retention`] で使う）
    async fn delete(&self, id: &str, files: &[String]) -> anyhow::Result<()> {
        let _ = (id, files);
        anyhow::bail!("this job store cannot delete jobs")
    }
}

/// ハンドラーが返す結果
#[derive(Debug, Default, Clone)]
pub struct JobOutput {
    /// LLM のトークン数の合計（失敗しても入れる）
    pub usage: Option<Usage>,
    /// 結果の JSON
    pub result: Option<Value>,
}

/// ジョブの種類ごとの処理
#[async_trait]
pub trait JobHandler: Send + Sync {
    /// 実行してよいか（ジョブの持ち主が対象の持ち主か、など）。ランナーが [`JobHandler::run`] の前に必ず呼ぶ。
    /// `Err` のメッセージはジョブの `error` になる
    async fn authorize(&self, job: &JobRecord) -> Result<(), String>;
    /// 実行する。`out` に結果・トークン数を入れる（失敗しても入れてよい）
    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String>;
    /// これを過ぎたら実行を打ち切って `failed` にする（既定 [`DEFAULT_TIMEOUT`]）
    fn timeout(&self) -> Duration {
        DEFAULT_TIMEOUT
    }
}

/// 1 つの `queue` のジョブを取って実行する
pub struct JobRunner {
    store: Arc<dyn JobStore>,
    handlers: HashMap<String, Arc<dyn JobHandler>>,
    worker_id: String,
    queue: String,
    permits: Arc<Semaphore>,
    /// 終わったジョブを残す時間（`None` なら消さない）
    retention: Option<chrono::Duration>,
}

/// 終わったジョブを消しに行く間隔
pub const PURGE_INTERVAL: Duration = Duration::from_secs(600);

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

impl JobRunner {
    pub fn new(
        store: Arc<dyn JobStore>,
        handlers: HashMap<String, Arc<dyn JobHandler>>,
        worker_id: String,
        queue: &str,
        concurrency: usize,
    ) -> Self {
        Self {
            store,
            handlers,
            worker_id,
            queue: queue.to_string(),
            permits: Arc::new(Semaphore::new(concurrency.max(1))),
            retention: None,
        }
    }

    /// 終わって（`succeeded` / `failed`）から `retention` たったジョブを、出力のファイルごと消す。
    /// 結果を一時的に渡すだけのジョブ（試聴など）で、ファイルがディスクに残り続けないようにする
    pub fn with_retention(mut self, retention: Duration) -> Self {
        self.retention = chrono::Duration::from_std(retention).ok();
        self
    }

    /// 空いている枠の数
    pub fn available(&self) -> usize {
        self.permits.available_permits()
    }

    /// 起動時の後始末と、置き場を読みに行くループ
    pub async fn run(self: Arc<Self>) {
        if let Err(e) = self.fail_interrupted().await {
            tracing::warn!(queue = %self.queue, "failed to clean up interrupted jobs: {e:#}");
        }
        tracing::info!(worker_id = %self.worker_id, queue = %self.queue, "watching jobs");
        let mut last_purge: Option<std::time::Instant> = None;
        loop {
            if let Err(e) = self.clone().poll_once().await {
                tracing::warn!(queue = %self.queue, "failed to poll jobs: {e:#}");
            }
            if self.retention.is_some() && last_purge.is_none_or(|t| t.elapsed() >= PURGE_INTERVAL)
            {
                last_purge = Some(std::time::Instant::now());
                if let Err(e) = self.purge_finished(chrono::Utc::now()).await {
                    tracing::warn!(queue = %self.queue, "failed to purge finished jobs: {e:#}");
                }
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// 終わってから保持期間がたったジョブを消す。消した数を返す
    pub async fn purge_finished(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> anyhow::Result<usize> {
        let Some(retention) = self.retention else {
            return Ok(0);
        };
        let mut purged = 0;
        for status in [JobStatus::Succeeded, JobStatus::Failed] {
            for job in self.store.list(status, &self.queue, 100).await? {
                let finished = job
                    .data
                    .finished_at
                    .as_deref()
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
                // 終わった時刻が読めないジョブも、作られてからの時間で消す
                let since = finished.map(|t| t.with_timezone(&chrono::Utc)).or_else(|| {
                    job.created_at
                        .as_deref()
                        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                        .map(|t| t.with_timezone(&chrono::Utc))
                });
                if since.is_none_or(|t| now - t < retention) {
                    continue;
                }
                let files: Vec<String> = job.data.outputs.keys().cloned().collect();
                match self.store.delete(&job.id, &files).await {
                    Ok(()) => purged += 1,
                    Err(e) => tracing::warn!(job.id = %job.id, "failed to purge job: {e:#}"),
                }
            }
        }
        Ok(purged)
    }

    /// この worker が `running` のまま残したジョブ（実行中に止まった）を失敗にする。
    /// 冪等でないジョブがあるので自動では再試行しない
    pub async fn fail_interrupted(&self) -> anyhow::Result<usize> {
        let running = self
            .store
            .list(JobStatus::Running, &self.queue, 100)
            .await?;
        let mine: Vec<_> = running
            .into_iter()
            .filter(|j| j.data.worker_id.as_deref() == Some(self.worker_id.as_str()))
            .collect();
        for job in &mine {
            let data = job.data.finished(
                &Err(
                    "worker が止まったため中断しました。必要ならもう一度実行してください"
                        .to_string(),
                ),
                JobOutput {
                    usage: job.data.usage,
                    result: None,
                },
                job.data.trace_id.clone(),
                now(),
            );
            self.store.update(&job.id, &data).await?;
        }
        Ok(mine.len())
    }

    /// 空いている枠の数だけ `queued` のジョブを取り、実行を始める。始めたジョブの数を返す
    pub async fn poll_once(self: Arc<Self>) -> anyhow::Result<usize> {
        if self.available() == 0 {
            return Ok(0);
        }
        let queued = self
            .store
            .list(JobStatus::Queued, &self.queue, QUEUED_PAGE)
            .await?;
        let mut started = 0;
        for job in queued {
            let Ok(permit) = self.permits.clone().try_acquire_owned() else {
                break;
            };
            let claimed = job.data.claimed(&self.worker_id, now());
            match self.store.update_if(&job.id, job.version, &claimed).await {
                Ok(Some(version)) => {
                    started += 1;
                    let runner = self.clone();
                    let job = JobRecord {
                        version,
                        data: claimed,
                        ..job
                    };
                    tokio::spawn(async move {
                        runner.execute(job).await;
                        drop(permit);
                    });
                }
                // 別の worker・持ち主が先に書き換えた
                Ok(None) => {
                    tracing::info!(job.id = %job.id, "job was changed before claiming; skipped")
                }
                Err(e) => tracing::warn!(job.id = %job.id, "failed to claim job: {e:#}"),
            }
        }
        Ok(started)
    }

    /// 取ったジョブを実行し、結果を書き戻す
    pub async fn execute(&self, job: JobRecord) {
        let span = tracing::info_span!(
            "execute_task",
            otel.kind = "consumer",
            job.id = %job.id,
            job.kind = %job.data.kind(),
            job.queue = %job.data.queue,
            otel.status_code = Empty,
            otel.status_message = Empty,
        );
        if let Some(parent) = job
            .data
            .traceparent
            .as_deref()
            .and_then(|tp| trace_context::extract_from_params(&traceparent_params(tp)))
        {
            span.set_parent(parent);
        }
        let mut out = JobOutput::default();
        let timeout = self
            .handlers
            .get(job.data.kind())
            .map_or(DEFAULT_TIMEOUT, |h| h.timeout());
        let result = tokio::time::timeout(timeout, self.authorize_and_run(&job, &mut out))
            .instrument(span.clone())
            .await
            .unwrap_or_else(|_| {
                Err(format!(
                    "時間内に終わりませんでした（{} 秒）",
                    timeout.as_secs()
                ))
            });
        match &result {
            Ok(()) => {
                span.record("otel.status_code", "OK");
            }
            Err(e) => {
                tracing::error!(parent: &span, job.id = %job.id, error = %e, "job failed");
                trace_context::record_error(&span, e);
            }
        }
        let trace_id = trace_context::traceparent(&span).and_then(|tp| trace_id_of(&tp));
        // 実行中にハンドラーが上げたファイル（`output_*`）は置き場のレコードにしか無いので、読み直して残す
        let mut data = job.data.finished(&result, out, trace_id, now());
        // 読み直せないまま書くとファイルの情報が消え、ファイルだけが残るので、そのときは書かない
        // （ジョブは `running` のまま残り、次に worker を起動したときに `failed` になる）
        let mut current = None;
        for attempt in 1..=REREAD_ATTEMPTS {
            match self.store.get(&job.id).await {
                Ok(record) => {
                    current = Some(record);
                    break;
                }
                Err(e) => {
                    tracing::warn!(job.id = %job.id, attempt, "failed to re-read job: {e:#}");
                    if attempt < REREAD_ATTEMPTS {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }
        match current {
            Some(Some(current)) => data.outputs = current.data.outputs,
            // 消された（持ち主が消した）ジョブには書かない
            Some(None) => return,
            None => {
                tracing::error!(job.id = %job.id, "could not re-read job; leaving it running");
                return;
            }
        }
        if let Err(e) = self.store.update(&job.id, &data).await {
            tracing::error!(job.id = %job.id, "failed to record job result: {e:#}");
        }
    }

    async fn authorize_and_run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        if job.owner_id.is_none() {
            return Err("ジョブの持ち主がいません".to_string());
        }
        let handler = self
            .handlers
            .get(job.data.kind())
            .ok_or_else(|| format!("知らない種類のジョブです: {:?}", job.data.kind()))?;
        handler.authorize(job).await?;
        handler.run(job, out).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// CMS と同じく `data` を丸ごと置き換え、`version` を進める。
    /// `upload` はアップロードと同じく `data.<field>` だけを書く
    #[derive(Default)]
    struct FakeStore {
        records: Mutex<Vec<Value>>,
        deleted: Mutex<Vec<(String, Vec<String>)>>,
        /// `get` を失敗させる（読み直せない場合）
        get_fails: std::sync::atomic::AtomicBool,
    }

    impl FakeStore {
        fn with(records: Vec<Value>) -> Arc<Self> {
            Arc::new(Self {
                records: Mutex::new(records),
                ..Default::default()
            })
        }
        fn job(&self, id: &str) -> JobRecord {
            let records = self.records.lock().unwrap();
            JobRecord::from_record(records.iter().find(|r| r["id"] == id).unwrap()).unwrap()
        }
        fn upload(&self, id: &str, field: &str) {
            let mut records = self.records.lock().unwrap();
            let r = records.iter_mut().find(|r| r["id"] == id).unwrap();
            r["data"][field] =
                json!({ "pointer": "p", "content_type": "audio/wav", "size": 1, "url": "u" });
        }
    }

    #[async_trait]
    impl JobStore for FakeStore {
        async fn list(
            &self,
            status: JobStatus,
            queue: &str,
            limit: u32,
        ) -> anyhow::Result<Vec<JobRecord>> {
            Ok(self
                .records
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r["data"]["status"] == status.as_str() && r["data"]["queue"] == queue)
                .take(limit as usize)
                .filter_map(JobRecord::from_record)
                .collect())
        }
        async fn get(&self, id: &str) -> anyhow::Result<Option<JobRecord>> {
            if self.get_fails.load(std::sync::atomic::Ordering::SeqCst) {
                anyhow::bail!("CMS is down");
            }
            Ok(self
                .records
                .lock()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .and_then(JobRecord::from_record))
        }
        async fn update_if(
            &self,
            id: &str,
            version: i64,
            data: &JobData,
        ) -> anyhow::Result<Option<i64>> {
            if id.starts_with("broken") {
                anyhow::bail!("CMS rejected the update");
            }
            let mut records = self.records.lock().unwrap();
            let r = records.iter_mut().find(|r| r["id"] == id).unwrap();
            if r["version"] != version || id.starts_with("taken") {
                return Ok(None);
            }
            r["version"] = (version + 1).into();
            r["data"] = data.to_value();
            Ok(Some(version + 1))
        }
        async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()> {
            let mut records = self.records.lock().unwrap();
            let r = records.iter_mut().find(|r| r["id"] == id).unwrap();
            r["version"] = (r["version"].as_i64().unwrap() + 1).into();
            r["data"] = data.to_value();
            Ok(())
        }
        async fn delete(&self, id: &str, files: &[String]) -> anyhow::Result<()> {
            self.deleted
                .lock()
                .unwrap()
                .push((id.to_string(), files.to_vec()));
            self.records.lock().unwrap().retain(|r| r["id"] != id);
            Ok(())
        }
    }

    /// `owner` のジョブだけを許し、`ran` に記録する。`upload_to` があれば実行中にそのレコードへファイルを上げる
    struct FakeHandler {
        owner: &'static str,
        ran: Mutex<Vec<String>>,
        fail: bool,
        store: Option<Arc<FakeStore>>,
        /// 実行にかかる時間
        delay: Duration,
        timeout: Duration,
    }

    impl FakeHandler {
        fn new(owner: &'static str) -> Self {
            Self {
                owner,
                ran: Mutex::default(),
                fail: false,
                store: None,
                delay: Duration::ZERO,
                timeout: DEFAULT_TIMEOUT,
            }
        }
    }

    #[async_trait]
    impl JobHandler for FakeHandler {
        async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
            if job.owner_id.as_deref() == Some(self.owner) {
                Ok(())
            } else {
                Err("not the owner".to_string())
            }
        }
        async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
            self.ran.lock().unwrap().push(job.id.clone());
            tokio::time::sleep(self.delay).await;
            if let Some(store) = &self.store {
                store.upload(&job.id, "output_0");
            }
            out.usage = Some(Usage {
                input_tokens: 10,
                ..Default::default()
            });
            out.result = Some(json!({ "files": ["output_0"] }));
            if self.fail {
                return Err("boom".to_string());
            }
            Ok(())
        }
        fn timeout(&self) -> Duration {
            self.timeout
        }
    }

    fn record(id: &str, owner: Option<&str>, kind: &str, status: &str, queue: &str) -> Value {
        json!({
            "id": id,
            "owner_id": owner,
            "version": 1,
            "data": {
                "args": { "type": kind },
                "status": status,
                "queue": queue,
                // クライアントが書いた結果は取ったときに消える
                "usage": { "inputTokens": 999, "outputTokens": 0 },
                "output_9": { "pointer": "spoofed" }
            }
        })
    }

    fn runner(store: Arc<FakeStore>, handler: Arc<FakeHandler>, queue: &str) -> Arc<JobRunner> {
        let handlers: HashMap<String, Arc<dyn JobHandler>> =
            HashMap::from([("work".to_string(), handler as Arc<dyn JobHandler>)]);
        Arc::new(JobRunner::new(store, handlers, "w1".to_string(), queue, 2))
    }

    async fn wait_until_idle(runner: &JobRunner) {
        for _ in 0..100 {
            if runner.available() == 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("jobs did not finish");
    }

    #[tokio::test]
    async fn runs_authorized_job_and_keeps_uploaded_outputs() {
        let store = FakeStore::with(vec![record(
            "j1",
            Some("user:a"),
            "work",
            "queued",
            "default",
        )]);
        let handler = Arc::new(FakeHandler {
            store: Some(store.clone()),
            ..FakeHandler::new("user:a")
        });
        let runner = runner(store.clone(), handler.clone(), DEFAULT_QUEUE);

        assert_eq!(runner.clone().poll_once().await.unwrap(), 1);
        wait_until_idle(&runner).await;

        let done = store.job("j1");
        assert_eq!(done.data.status, JobStatus::Succeeded);
        assert_eq!(done.data.worker_id.as_deref(), Some("w1"));
        assert_eq!(done.data.usage.unwrap().input_tokens, 10);
        assert_eq!(done.data.result, Some(json!({ "files": ["output_0"] })));
        // 実行中に上げたファイルは終了時の書き戻しで消えず、クライアントが書いたファイルは消える
        assert_eq!(
            done.data.outputs.keys().collect::<Vec<_>>(),
            vec!["output_0"]
        );
        assert_eq!(done.data.queue, DEFAULT_QUEUE);
        assert_eq!(*handler.ran.lock().unwrap(), vec!["j1"]);
    }

    #[tokio::test]
    async fn refuses_unauthorized_ownerless_and_unknown_jobs() {
        let store = FakeStore::with(vec![
            record("other", Some("user:b"), "work", "queued", "default"),
            record("nobody", None, "work", "queued", "default"),
            record("unknown", Some("user:a"), "dropTables", "queued", "default"),
        ]);
        let handler = Arc::new(FakeHandler::new("user:a"));
        let runner = Arc::new(JobRunner::new(
            store.clone(),
            HashMap::from([("work".to_string(), handler.clone() as Arc<dyn JobHandler>)]),
            "w1".to_string(),
            DEFAULT_QUEUE,
            3,
        ));

        assert_eq!(runner.clone().poll_once().await.unwrap(), 3);
        for _ in 0..100 {
            if runner.available() == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        for id in ["other", "nobody", "unknown"] {
            let done = store.job(id);
            assert_eq!(done.data.status, JobStatus::Failed, "{id}");
            assert_eq!(done.data.usage, None, "{id}");
        }
        assert!(store
            .job("unknown")
            .data
            .error
            .unwrap()
            .contains("知らない種類"));
        assert!(handler.ran.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn records_failure_and_usage_of_failed_job() {
        let store = FakeStore::with(vec![record(
            "j1",
            Some("user:a"),
            "work",
            "queued",
            "default",
        )]);
        let handler = Arc::new(FakeHandler {
            fail: true,
            ..FakeHandler::new("user:a")
        });
        let runner = runner(store.clone(), handler, DEFAULT_QUEUE);

        runner.clone().poll_once().await.unwrap();
        wait_until_idle(&runner).await;

        let done = store.job("j1");
        assert_eq!(done.data.status, JobStatus::Failed);
        assert_eq!(done.data.error.as_deref(), Some("boom"));
        assert_eq!(done.data.usage.unwrap().input_tokens, 10);
    }

    #[tokio::test]
    async fn takes_only_its_own_queue() {
        let store = FakeStore::with(vec![
            record("slow", Some("user:a"), "work", "queued", "default"),
            record("quick", Some("user:a"), "work", "queued", "interactive"),
        ]);
        let handler = Arc::new(FakeHandler::new("user:a"));
        let runner = runner(store.clone(), handler.clone(), "interactive");

        assert_eq!(runner.clone().poll_once().await.unwrap(), 1);
        wait_until_idle(&runner).await;
        assert_eq!(*handler.ran.lock().unwrap(), vec!["quick"]);
        assert_eq!(store.job("slow").data.status, JobStatus::Queued);
    }

    #[tokio::test]
    async fn jobs_that_cannot_be_claimed_do_not_block_the_next() {
        let store = FakeStore::with(vec![
            record("broken1", Some("user:a"), "work", "queued", "default"),
            record("taken1", Some("user:a"), "work", "queued", "default"),
            record("broken2", Some("user:a"), "work", "queued", "default"),
            record("good", Some("user:a"), "work", "queued", "default"),
        ]);
        let handler = Arc::new(FakeHandler::new("user:a"));
        let runner = runner(store.clone(), handler.clone(), DEFAULT_QUEUE);

        assert_eq!(runner.clone().poll_once().await.unwrap(), 1);
        wait_until_idle(&runner).await;
        assert_eq!(store.job("good").data.status, JobStatus::Succeeded);
    }

    #[tokio::test]
    async fn takes_no_more_jobs_than_free_slots() {
        let store = FakeStore::with(
            (0..5)
                .map(|i| {
                    record(
                        &format!("j{i}"),
                        Some("user:a"),
                        "work",
                        "queued",
                        "default",
                    )
                })
                .collect(),
        );
        let runner = runner(store, Arc::new(FakeHandler::new("user:a")), DEFAULT_QUEUE);

        assert_eq!(runner.clone().poll_once().await.unwrap(), 2);
        wait_until_idle(&runner).await;
        assert_eq!(runner.clone().poll_once().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn fails_only_this_workers_interrupted_jobs() {
        let mut mine = record("mine", Some("user:a"), "work", "running", "default");
        mine["data"]["worker_id"] = "w1".into();
        let mut other = record("other", Some("user:a"), "work", "running", "default");
        other["data"]["worker_id"] = "w2".into();
        let store = FakeStore::with(vec![mine, other]);
        let runner = runner(
            store.clone(),
            Arc::new(FakeHandler::new("user:a")),
            DEFAULT_QUEUE,
        );

        assert_eq!(runner.fail_interrupted().await.unwrap(), 1);
        assert_eq!(store.job("mine").data.status, JobStatus::Failed);
        assert_eq!(store.job("other").data.status, JobStatus::Running);
    }

    #[tokio::test]
    async fn times_out_long_running_job() {
        let store = FakeStore::with(vec![record(
            "slow",
            Some("user:a"),
            "work",
            "queued",
            "default",
        )]);
        let handler = Arc::new(FakeHandler {
            delay: Duration::from_secs(5),
            timeout: Duration::from_millis(50),
            ..FakeHandler::new("user:a")
        });
        let runner = runner(store.clone(), handler, DEFAULT_QUEUE);

        runner.clone().poll_once().await.unwrap();
        wait_until_idle(&runner).await;
        let done = store.job("slow");
        assert_eq!(done.data.status, JobStatus::Failed);
        assert!(done
            .data
            .error
            .unwrap()
            .contains("時間内に終わりませんでした"));
    }

    #[tokio::test]
    async fn leaves_job_running_when_it_cannot_be_reread() {
        let store = FakeStore::with(vec![record(
            "j1",
            Some("user:a"),
            "work",
            "queued",
            "default",
        )]);
        let handler = Arc::new(FakeHandler {
            store: Some(store.clone()),
            ..FakeHandler::new("user:a")
        });
        let runner = runner(store.clone(), handler, DEFAULT_QUEUE);

        runner.clone().poll_once().await.unwrap();
        // 実行が終わる前に、読み直しが失敗するようにする
        store
            .get_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        for _ in 0..500 {
            if runner.available() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // 上げたファイルの情報を消して書かず、起動時の後始末に任せる
        let job = store.job("j1");
        assert_eq!(job.data.status, JobStatus::Running);
        assert!(job.data.outputs.contains_key("output_0"));
    }

    #[tokio::test]
    async fn purges_only_old_finished_jobs_with_their_files() {
        let finished = |id: &str, status: &str, at: &str| {
            let mut r = record(id, Some("user:a"), "work", status, "interactive");
            r["data"]["finished_at"] = at.into();
            r["data"]["output_0"] = json!({ "pointer": "p" });
            r
        };
        let store = FakeStore::with(vec![
            finished("old", "succeeded", "2026-01-01T00:00:00Z"),
            finished("old_failed", "failed", "2026-01-01T00:00:00Z"),
            finished("recent", "succeeded", "2026-01-01T00:59:00Z"),
            finished("other_queue", "succeeded", "2026-01-01T00:00:00Z"),
            record("running", Some("user:a"), "work", "running", "interactive"),
        ]);
        store.records.lock().unwrap()[3]["data"]["queue"] = "default".into();
        let runner = Arc::new(
            JobRunner::new(
                store.clone(),
                HashMap::new(),
                "w1".to_string(),
                "interactive",
                1,
            )
            .with_retention(Duration::from_secs(3600)),
        );

        let now = chrono::DateTime::parse_from_rfc3339("2026-01-01T01:30:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(runner.purge_finished(now).await.unwrap(), 2);
        let deleted = store.deleted.lock().unwrap();
        assert_eq!(
            *deleted,
            vec![
                (
                    "old".to_string(),
                    vec!["output_0".to_string(), "output_9".to_string()]
                ),
                (
                    "old_failed".to_string(),
                    vec!["output_0".to_string(), "output_9".to_string()]
                ),
            ]
        );
    }

    #[tokio::test]
    async fn keeps_finished_jobs_without_retention() {
        let mut r = record("old", Some("user:a"), "work", "succeeded", "default");
        r["data"]["finished_at"] = "2020-01-01T00:00:00Z".into();
        let store = FakeStore::with(vec![r]);
        let runner = runner(
            store.clone(),
            Arc::new(FakeHandler::new("user:a")),
            DEFAULT_QUEUE,
        );
        assert_eq!(runner.purge_finished(chrono::Utc::now()).await.unwrap(), 0);
    }

    #[test]
    fn malformed_fields_do_not_hide_the_job() {
        let job = JobRecord::from_record(&json!({
            "id": "j1",
            "owner_id": "user:a",
            "version": 3,
            "data": {
                "args": { "type": "work" },
                "status": "queued",
                "usage": { "inputTokens": "x" },
                "error": 1,
                "result": null
            }
        }))
        .unwrap();
        assert_eq!(job.data.status, JobStatus::Queued);
        assert_eq!(job.data.queue, DEFAULT_QUEUE);
        assert_eq!(job.data.usage, None);
        assert_eq!(job.data.error, None);
        assert_eq!(job.data.result, None);
    }

    #[test]
    fn data_round_trips_and_omits_missing_fields() {
        let data = JobData::queued(json!({ "type": "work" }), "interactive", None);
        let value = data.to_value();
        assert_eq!(
            value,
            json!({ "args": { "type": "work" }, "status": "queued", "queue": "interactive" })
        );
        assert_eq!(JobData::from_value(&value).unwrap(), data);
    }

    #[test]
    fn trace_id_falls_back_to_traceparent_of_creation() {
        let mut data = JobData::queued(
            json!({ "type": "work" }),
            DEFAULT_QUEUE,
            Some("00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01".to_string()),
        );
        assert_eq!(
            data.trace_id().as_deref(),
            Some("0af7651916cd43dd8448eb211c80319c")
        );
        data.trace_id = Some("x".to_string());
        assert_eq!(data.trace_id().as_deref(), Some("x"));
    }
}
