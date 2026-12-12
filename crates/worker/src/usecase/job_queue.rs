//! ジョブを CMS のレコード（コレクション `jobs`）で受け付けて実行する。
//!
//! web・MCP のクライアントは CMS に `status: queued` のジョブを作るだけで、worker に直接つながない。
//! worker は CMS を読みに行き（外への通信だけ）、`If-Match` で `running` にして 1 件ずつ取り、
//! 実行して結果（`succeeded` / `failed`・エラー・トークン数・トレース ID）を書き戻す。
//!
//! 認可は CMS に寄せる。ジョブを作れるのはログインしたユーザーで、ジョブの `owner_id` はその人になる。
//! worker は実行の前に、対象（エピソードの番組・番組）の持ち主がジョブの持ち主と同じことを確かめる
//! （LLM は番組の持ち主の API キーで呼ぶので、他人の番組のジョブを実行しない）。
//! クライアントが書いた `status` 以外の項目（`usage` など）は読まない。

use super::agent_service::Usage;
use super::cms_client::{CmsClient, ListQuery};
use super::collections::JOBS;
use super::task_service::Args;
use crate::error::Error;
use crate::trace_context;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tracing::{field::Empty, Instrument};
use tracing_opentelemetry::OpenTelemetrySpanExt;

/// CMS を読みに行く間隔
const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// 同時に実行するジョブの数（TTS・Node の子プロセス・ffmpeg がメモリを使うので少なめ）
const DEFAULT_CONCURRENCY: usize = 2;
/// 1 回に読む `queued` のジョブの数（取れないジョブがあっても後ろのジョブに進めるよう、空き枠より多めに読む）
const QUEUED_PAGE: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
}

/// `jobs` のレコードの `data`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct JobData {
    /// [`Args`] の JSON（実行するときに解釈する。解釈できなければジョブを失敗させる）
    pub args: Value,
    pub status: JobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// ジョブを作ったときの trace context（W3C `traceparent`）。実行の span の親にする
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub traceparent: Option<String>,
    /// ジョブを実行したトレースの ID。Jaeger の `/trace/{traceId}` で開ける
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
    /// LLM のトークン数の合計（失敗したジョブの分も残す）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

impl JobData {
    /// 積んだばかりのジョブ
    pub(crate) fn queued(args: &Args, traceparent: Option<String>) -> anyhow::Result<Self> {
        Ok(Self {
            args: serde_json::to_value(args)?,
            status: JobStatus::Queued,
            error: None,
            traceparent,
            trace_id: None,
            usage: None,
            worker_id: None,
            started_at: None,
            finished_at: None,
        })
    }

    /// worker が取ったときの `data`。クライアントが書いた結果の項目は消す
    fn claimed(&self, worker_id: &str, now: String) -> Self {
        Self {
            args: self.args.clone(),
            status: JobStatus::Running,
            error: None,
            traceparent: self.traceparent.clone(),
            trace_id: None,
            usage: None,
            worker_id: Some(worker_id.to_string()),
            started_at: Some(now),
            finished_at: None,
        }
    }

    /// 実行を終えたときの `data`
    fn finished(
        &self,
        result: &Result<(), String>,
        usage: Option<Usage>,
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
            usage,
            trace_id,
            finished_at: Some(now),
            ..self.clone()
        }
    }

    /// レコードの `data` を寛容に読む。`status` さえ読めれば、ほかの項目は形が違えば無いものとする
    /// （持ち主が書いた壊れた項目でジョブが読めず、`queued` のまま残ってキューを詰まらせないように。
    /// `args` が解釈できないジョブは実行のときに `failed` にする）
    fn lenient(data: &Value) -> Option<Self> {
        let text = |key: &str| data[key].as_str().map(str::to_string);
        Some(Self {
            args: data["args"].clone(),
            status: serde_json::from_value(data["status"].clone()).ok()?,
            error: text("error"),
            traceparent: text("traceparent"),
            trace_id: text("trace_id"),
            usage: serde_json::from_value(data["usage"].clone()).ok(),
            worker_id: text("worker_id"),
            started_at: text("started_at"),
            finished_at: text("finished_at"),
        })
    }

    /// トレース ID（実行したトレース、まだなら積んだときのトレース）
    pub(crate) fn trace_id(&self) -> Option<String> {
        self.trace_id.clone().or_else(|| {
            let params = HashMap::from([(
                trace_context::TRACEPARENT_PARAM.to_string(),
                Value::String(self.traceparent.clone()?),
            )]);
            trace_context::trace_id_from_params(&params)
        })
    }
}

/// `jobs` のレコード
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct JobRecord {
    pub id: String,
    pub owner_id: Option<String>,
    pub version: i64,
    pub created_at: Option<String>,
    pub data: JobData,
}

impl JobRecord {
    /// CMS のレコードの JSON から読む。`data` が形に合わなければ `None`
    pub(crate) fn from_record(record: &Value) -> Option<Self> {
        Some(Self {
            id: record["id"].as_str()?.to_string(),
            owner_id: record["owner_id"].as_str().map(str::to_string),
            version: record["version"].as_i64()?,
            created_at: record["created_at"].as_str().map(str::to_string),
            data: JobData::lenient(&record["data"])?,
        })
    }
}

/// `GET /jobs` の 1 件（web の `JobInfo`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobInfo {
    pub id: String,
    /// ジョブの種類（`generateAudio` など）
    pub name: String,
    pub status: JobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    /// Jaeger の `/trace/{traceId}` で開ける
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
    /// LLM のトークン数の合計（ユーザーが自分の費用を把握するため）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl From<&JobRecord> for JobInfo {
    fn from(job: &JobRecord) -> Self {
        Self {
            id: job.id.clone(),
            name: job.data.args["type"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            status: job.data.status,
            error: job.data.error.clone(),
            created_at: job.created_at.clone(),
            finished_at: job.data.finished_at.clone(),
            trace_id: job.data.trace_id(),
            usage: job.data.usage,
        }
    }
}

/// ジョブを作る・持ち主のジョブを読む窓口（`POST /jobs`・`GET /jobs`・定期実行）。テストで差し替える
#[async_trait]
pub(crate) trait JobInbox: Send + Sync {
    /// `owner` のジョブとして作り、ID を返す
    async fn enqueue(&self, owner: &str, data: &JobData) -> anyhow::Result<String>;
    /// `owner` のジョブを新しい順に 100 件
    async fn jobs_of(&self, owner: &str) -> anyhow::Result<Vec<JobRecord>>;
}

#[async_trait]
impl JobInbox for CmsClient {
    async fn enqueue(&self, owner: &str, data: &JobData) -> anyhow::Result<String> {
        self.create_record_as(JOBS, serde_json::to_value(data)?, Some(owner))
            .await
    }

    async fn jobs_of(&self, owner: &str) -> anyhow::Result<Vec<JobRecord>> {
        let records = self
            .list_records_as(
                JOBS,
                &ListQuery {
                    sort: Some("created_at".to_string()),
                    order_desc: true,
                    limit: Some(100),
                    ..Default::default()
                },
                Some(owner),
            )
            .await?;
        Ok(records.iter().filter_map(JobRecord::from_record).collect())
    }
}

/// ジョブの置き場（CMS）。テストで差し替える
#[async_trait]
pub(crate) trait JobStore: Send + Sync {
    /// 指定した状態のジョブを古い順に `limit` 件
    async fn list_by_status(&self, status: JobStatus, limit: u32)
        -> anyhow::Result<Vec<JobRecord>>;
    /// `version` のままなら `data` を書き、新しい `version` を返す。間に書き込みがあったら `None`
    async fn update_if(
        &self,
        id: &str,
        version: i64,
        data: &JobData,
    ) -> anyhow::Result<Option<i64>>;
    /// `data` を書く
    async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()>;
    /// ジョブの対象（エピソードなら番組）の持ち主。対象が無ければ `None`
    async fn target_owner(&self, args: &Args) -> anyhow::Result<Option<String>>;
}

/// ジョブの実行（[`super::task_service::TaskService`]）。テストで差し替える
#[async_trait]
pub(crate) trait JobExecutor: Send + Sync {
    async fn execute(&self, args: Args, usage: &mut Option<Usage>) -> Result<(), Error>;
}

#[async_trait]
impl JobStore for CmsClient {
    async fn list_by_status(
        &self,
        status: JobStatus,
        limit: u32,
    ) -> anyhow::Result<Vec<JobRecord>> {
        let status = serde_json::to_value(status)?;
        let records = self
            .list_records(
                JOBS,
                &ListQuery {
                    filter: Some(format!("status:eq:{}", status.as_str().unwrap_or_default())),
                    sort: Some("created_at".to_string()),
                    order_desc: false,
                    limit: Some(limit),
                },
            )
            .await?;
        Ok(records.iter().filter_map(JobRecord::from_record).collect())
    }

    async fn update_if(
        &self,
        id: &str,
        version: i64,
        data: &JobData,
    ) -> anyhow::Result<Option<i64>> {
        self.update_record_data_if(JOBS, id, serde_json::to_value(data)?, version)
            .await
    }

    async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()> {
        self.update_record_data(JOBS, id, serde_json::to_value(data)?)
            .await
    }

    async fn target_owner(&self, args: &Args) -> anyhow::Result<Option<String>> {
        let podcast_id = match args {
            Args::GenerateEpisode { podcast_id } => podcast_id.clone(),
            Args::GenerateAudio { episode_id } | Args::GenerateScript { episode_id, .. } => {
                let Some(episode) = self.get_record_as_service("episodes", episode_id).await?
                else {
                    return Ok(None);
                };
                match episode["data"]["podcast_id"].as_str() {
                    Some(id) => id.to_string(),
                    None => return Ok(None),
                }
            }
        };
        Ok(self
            .get_record_as_service("podcasts", &podcast_id)
            .await?
            .and_then(|p| p["owner_id"].as_str().map(str::to_string)))
    }
}

/// CMS のジョブを取って実行する
pub(crate) struct JobRunner {
    store: Arc<dyn JobStore>,
    executor: Arc<dyn JobExecutor>,
    worker_id: String,
    permits: Arc<Semaphore>,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

impl JobRunner {
    pub(crate) fn new(
        store: Arc<dyn JobStore>,
        executor: Arc<dyn JobExecutor>,
        worker_id: String,
        concurrency: usize,
    ) -> Self {
        Self {
            store,
            executor,
            worker_id,
            permits: Arc::new(Semaphore::new(concurrency.max(1))),
        }
    }

    /// 環境変数の `WORKER_ID`（既定 `botcast-worker`）・`WORKER_CONCURRENCY`（既定 2）で作る
    pub(crate) fn from_env(store: Arc<dyn JobStore>, executor: Arc<dyn JobExecutor>) -> Self {
        let worker_id = std::env::var("WORKER_ID").unwrap_or_else(|_| "botcast-worker".to_string());
        let concurrency = std::env::var("WORKER_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_CONCURRENCY);
        Self::new(store, executor, worker_id, concurrency)
    }

    /// 起動時の後始末と、CMS を読みに行くループ
    pub(crate) async fn run(self: Arc<Self>) {
        if let Err(e) = self.fail_interrupted().await {
            tracing::warn!("failed to clean up interrupted jobs: {e:#}");
        }
        tracing::info!(worker_id = %self.worker_id, "watching jobs in CMS");
        loop {
            if let Err(e) = self.clone().poll_once().await {
                tracing::warn!("failed to poll jobs: {e:#}");
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// この worker が `running` のまま残したジョブ（実行中に止まった）を失敗にする。
    /// エピソードの生成は冪等でなく、やり直すと持ち主の API キーを二重に使うので、自動では再試行しない
    pub(crate) async fn fail_interrupted(&self) -> anyhow::Result<usize> {
        let running = self.store.list_by_status(JobStatus::Running, 100).await?;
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
                job.data.usage,
                job.data.trace_id.clone(),
                now(),
            );
            self.store.update(&job.id, &data).await?;
        }
        Ok(mine.len())
    }

    /// 空いている枠の数だけ `queued` のジョブを取り、実行を始める。始めたジョブの数を返す
    pub(crate) async fn poll_once(self: Arc<Self>) -> anyhow::Result<usize> {
        let free = self.permits.available_permits();
        if free == 0 {
            return Ok(0);
        }
        let queued = self
            .store
            .list_by_status(JobStatus::Queued, QUEUED_PAGE)
            .await?;
        let mut started = 0;
        for job in queued {
            let Ok(permit) = self.permits.clone().try_acquire_owned() else {
                break;
            };
            let claimed = job.data.claimed(&self.worker_id, now());
            match self.store.update_if(&job.id, job.version, &claimed).await {
                // 別の worker・持ち主が先に書き換えた
                Ok(None) => {
                    tracing::info!(job.id = %job.id, "job was changed before claiming; skipped");
                    continue;
                }
                Err(e) => {
                    tracing::warn!(job.id = %job.id, "failed to claim job: {e:#}");
                    continue;
                }
                Ok(Some(_)) => {}
            }
            started += 1;
            let runner = self.clone();
            let job = JobRecord {
                data: claimed,
                ..job
            };
            tokio::spawn(async move {
                runner.execute(job).await;
                drop(permit);
            });
        }
        Ok(started)
    }

    /// 取ったジョブを実行し、結果を書き戻す
    pub(crate) async fn execute(&self, job: JobRecord) {
        let span = tracing::info_span!(
            "execute_task",
            otel.kind = "consumer",
            job.id = %job.id,
            job.kind = Empty,
            otel.status_code = Empty,
            otel.status_message = Empty,
        );
        if let Some(traceparent) = &job.data.traceparent {
            let params = HashMap::from([(
                trace_context::TRACEPARENT_PARAM.to_string(),
                Value::String(traceparent.clone()),
            )]);
            if let Some(parent) = trace_context::extract_from_params(&params) {
                span.set_parent(parent);
            }
        }
        let mut usage = None;
        let result = self
            .authorize_and_execute(&job, &mut usage)
            .instrument(span.clone())
            .await;
        match &result {
            Ok(()) => {
                span.record("otel.status_code", "OK");
            }
            Err(e) => {
                tracing::error!(parent: &span, job.id = %job.id, error = %e, "job failed");
                trace_context::record_error(&span, e);
            }
        }
        let trace_id = trace_context::traceparent(&span).and_then(|tp| {
            let params = HashMap::from([(
                trace_context::TRACEPARENT_PARAM.to_string(),
                Value::String(tp),
            )]);
            trace_context::trace_id_from_params(&params)
        });
        let data = job.data.finished(&result, usage, trace_id, now());
        if let Err(e) = self.store.update(&job.id, &data).await {
            tracing::error!(job.id = %job.id, "failed to record job result: {e:#}");
        }
    }

    /// 引数を解釈し、対象の持ち主がジョブの持ち主と同じなら実行する
    async fn authorize_and_execute(
        &self,
        job: &JobRecord,
        usage: &mut Option<Usage>,
    ) -> Result<(), String> {
        let args: Args = serde_json::from_value(job.data.args.clone())
            .map_err(|e| format!("ジョブの引数が正しくありません: {e}"))?;
        tracing::Span::current().record("job.kind", args.kind());
        let owner = self
            .store
            .target_owner(&args)
            .await
            .map_err(|e| format!("ジョブの対象を読めませんでした: {e:#}"))?;
        if owner.is_none() || owner != job.owner_id {
            return Err(
                "ジョブの対象が見つからないか、ジョブを積んだ人の番組ではありません".to_string(),
            );
        }
        self.executor
            .execute(args, usage)
            .await
            // context の連鎖まで含めてジョブのメッセージ・span に残す
            .map_err(|Error::Other(e)| format!("{e:#}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeStore {
        jobs: Mutex<Vec<JobRecord>>,
        /// 対象の ID → 持ち主
        owners: HashMap<String, String>,
    }

    impl FakeStore {
        fn job(&self, id: &str) -> JobRecord {
            self.jobs
                .lock()
                .unwrap()
                .iter()
                .find(|j| j.id == id)
                .unwrap()
                .clone()
        }
    }

    #[async_trait]
    impl JobStore for FakeStore {
        async fn list_by_status(
            &self,
            status: JobStatus,
            limit: u32,
        ) -> anyhow::Result<Vec<JobRecord>> {
            Ok(self
                .jobs
                .lock()
                .unwrap()
                .iter()
                .filter(|j| j.data.status == status)
                .take(limit as usize)
                .cloned()
                .collect())
        }

        async fn update_if(
            &self,
            id: &str,
            version: i64,
            data: &JobData,
        ) -> anyhow::Result<Option<i64>> {
            let mut jobs = self.jobs.lock().unwrap();
            let job = jobs.iter_mut().find(|j| j.id == id).unwrap();
            if job.version != version {
                return Ok(None);
            }
            job.version += 1;
            job.data = data.clone();
            Ok(Some(job.version))
        }

        async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()> {
            let mut jobs = self.jobs.lock().unwrap();
            let job = jobs.iter_mut().find(|j| j.id == id).unwrap();
            job.version += 1;
            job.data = data.clone();
            Ok(())
        }

        async fn target_owner(&self, args: &Args) -> anyhow::Result<Option<String>> {
            let id = match args {
                Args::GenerateEpisode { podcast_id } => podcast_id,
                Args::GenerateAudio { episode_id } | Args::GenerateScript { episode_id, .. } => {
                    episode_id
                }
            };
            Ok(self.owners.get(id).cloned())
        }
    }

    #[derive(Default)]
    struct FakeExecutor {
        ran: Mutex<Vec<Args>>,
        fail: bool,
    }

    #[async_trait]
    impl JobExecutor for FakeExecutor {
        async fn execute(&self, args: Args, usage: &mut Option<Usage>) -> Result<(), Error> {
            self.ran.lock().unwrap().push(args);
            *usage = Some(Usage {
                input_tokens: 10,
                output_tokens: 5,
                ..Default::default()
            });
            if self.fail {
                return Err(Error::Other(anyhow::anyhow!("boom")));
            }
            Ok(())
        }
    }

    fn job(id: &str, owner: &str, args: Value, status: JobStatus) -> JobRecord {
        JobRecord {
            id: id.to_string(),
            owner_id: Some(owner.to_string()),
            version: 1,
            created_at: None,
            data: JobData {
                args,
                status,
                // クライアントが書いた結果は取ったときに消える
                usage: Some(Usage {
                    input_tokens: 999,
                    ..Default::default()
                }),
                error: None,
                traceparent: None,
                trace_id: None,
                worker_id: None,
                started_at: None,
                finished_at: None,
            },
        }
    }

    fn runner(store: Arc<FakeStore>, executor: Arc<FakeExecutor>) -> Arc<JobRunner> {
        Arc::new(JobRunner::new(store, executor, "w1".to_string(), 2))
    }

    async fn wait_until_idle(runner: &JobRunner) {
        for _ in 0..100 {
            if runner.permits.available_permits() == 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("jobs did not finish");
    }

    #[tokio::test]
    async fn runs_queued_job_of_the_target_owner() {
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(vec![job(
                "j1",
                "user:a",
                serde_json::json!({ "type": "generateAudio", "episodeId": "e1" }),
                JobStatus::Queued,
            )]),
            owners: HashMap::from([("e1".to_string(), "user:a".to_string())]),
        });
        let executor = Arc::new(FakeExecutor::default());
        let runner = runner(store.clone(), executor.clone());

        assert_eq!(runner.clone().poll_once().await.unwrap(), 1);
        wait_until_idle(&runner).await;

        let done = store.job("j1");
        assert_eq!(done.data.status, JobStatus::Succeeded);
        assert_eq!(done.data.worker_id.as_deref(), Some("w1"));
        assert_eq!(done.data.usage.unwrap().input_tokens, 10);
        assert!(done.data.finished_at.is_some());
        assert_eq!(executor.ran.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn refuses_job_on_someone_elses_podcast() {
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(vec![job(
                "j1",
                "user:b",
                serde_json::json!({ "type": "generateEpisode", "podcastId": "p1" }),
                JobStatus::Queued,
            )]),
            owners: HashMap::from([("p1".to_string(), "user:a".to_string())]),
        });
        let executor = Arc::new(FakeExecutor::default());
        let runner = runner(store.clone(), executor.clone());

        runner.clone().poll_once().await.unwrap();
        wait_until_idle(&runner).await;

        let done = store.job("j1");
        assert_eq!(done.data.status, JobStatus::Failed);
        assert!(done.data.error.unwrap().contains("番組ではありません"));
        // 持ち主の API キーを使う処理は呼ばない。クライアントが書いた usage も残さない
        assert!(executor.ran.lock().unwrap().is_empty());
        assert_eq!(done.data.usage, None);
    }

    #[tokio::test]
    async fn fails_job_with_invalid_args_or_missing_target() {
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(vec![
                job(
                    "bad",
                    "user:a",
                    serde_json::json!({ "type": "generateAudio" }),
                    JobStatus::Queued,
                ),
                job(
                    "missing",
                    "user:a",
                    serde_json::json!({ "type": "generateAudio", "episodeId": "nope" }),
                    JobStatus::Queued,
                ),
            ]),
            owners: HashMap::new(),
        });
        let executor = Arc::new(FakeExecutor::default());
        let runner = runner(store.clone(), executor.clone());

        assert_eq!(runner.clone().poll_once().await.unwrap(), 2);
        wait_until_idle(&runner).await;

        assert_eq!(store.job("bad").data.status, JobStatus::Failed);
        assert!(store
            .job("bad")
            .data
            .error
            .unwrap()
            .contains("引数が正しくありません"));
        assert_eq!(store.job("missing").data.status, JobStatus::Failed);
        assert!(executor.ran.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn records_failure_and_usage_of_failed_job() {
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(vec![job(
                "j1",
                "user:a",
                serde_json::json!({ "type": "generateEpisode", "podcastId": "p1" }),
                JobStatus::Queued,
            )]),
            owners: HashMap::from([("p1".to_string(), "user:a".to_string())]),
        });
        let executor = Arc::new(FakeExecutor {
            fail: true,
            ..Default::default()
        });
        let runner = runner(store.clone(), executor);

        runner.clone().poll_once().await.unwrap();
        wait_until_idle(&runner).await;

        let done = store.job("j1");
        assert_eq!(done.data.status, JobStatus::Failed);
        assert_eq!(done.data.error.as_deref(), Some("boom"));
        assert_eq!(done.data.usage.unwrap().input_tokens, 10);
    }

    #[tokio::test]
    async fn skips_job_claimed_by_someone_else() {
        struct Conflict(FakeStore);
        #[async_trait]
        impl JobStore for Conflict {
            async fn list_by_status(&self, s: JobStatus, l: u32) -> anyhow::Result<Vec<JobRecord>> {
                self.0.list_by_status(s, l).await
            }
            async fn update_if(&self, _: &str, _: i64, _: &JobData) -> anyhow::Result<Option<i64>> {
                Ok(None)
            }
            async fn update(&self, id: &str, d: &JobData) -> anyhow::Result<()> {
                self.0.update(id, d).await
            }
            async fn target_owner(&self, a: &Args) -> anyhow::Result<Option<String>> {
                self.0.target_owner(a).await
            }
        }
        let store = Arc::new(Conflict(FakeStore {
            jobs: Mutex::new(vec![job(
                "j1",
                "user:a",
                serde_json::json!({ "type": "generateAudio", "episodeId": "e1" }),
                JobStatus::Queued,
            )]),
            owners: HashMap::new(),
        }));
        let executor = Arc::new(FakeExecutor::default());
        let runner = Arc::new(JobRunner::new(store, executor.clone(), "w1".to_string(), 2));

        assert_eq!(runner.clone().poll_once().await.unwrap(), 0);
        assert_eq!(runner.permits.available_permits(), 2);
        assert!(executor.ran.lock().unwrap().is_empty());
    }

    #[test]
    fn malformed_fields_written_by_the_owner_do_not_hide_the_job() {
        let record = serde_json::json!({
            "id": "j1",
            "owner_id": "user:a",
            "version": 3,
            "data": {
                "args": { "type": "generateAudio", "episodeId": "e1" },
                "status": "queued",
                "usage": { "inputTokens": "x" },
                "error": 1
            }
        });
        let job = JobRecord::from_record(&record).unwrap();
        assert_eq!(job.data.status, JobStatus::Queued);
        assert_eq!(job.data.usage, None);
        assert_eq!(job.data.error, None);
    }

    #[tokio::test]
    async fn job_that_cannot_be_claimed_does_not_block_the_next() {
        /// 1 件目は取るたびにエラーになる
        struct Broken(FakeStore);
        #[async_trait]
        impl JobStore for Broken {
            async fn list_by_status(&self, s: JobStatus, l: u32) -> anyhow::Result<Vec<JobRecord>> {
                self.0.list_by_status(s, l).await
            }
            async fn update_if(
                &self,
                id: &str,
                v: i64,
                d: &JobData,
            ) -> anyhow::Result<Option<i64>> {
                if id == "broken" {
                    anyhow::bail!("CMS rejected the update");
                }
                self.0.update_if(id, v, d).await
            }
            async fn update(&self, id: &str, d: &JobData) -> anyhow::Result<()> {
                self.0.update(id, d).await
            }
            async fn target_owner(&self, a: &Args) -> anyhow::Result<Option<String>> {
                self.0.target_owner(a).await
            }
        }
        let args = serde_json::json!({ "type": "generateAudio", "episodeId": "e1" });
        let store = Arc::new(Broken(FakeStore {
            jobs: Mutex::new(vec![
                job("broken", "user:a", args.clone(), JobStatus::Queued),
                job("broken", "user:a", args.clone(), JobStatus::Queued),
                job("good", "user:a", args, JobStatus::Queued),
            ]),
            owners: HashMap::from([("e1".to_string(), "user:a".to_string())]),
        }));
        let executor = Arc::new(FakeExecutor::default());
        let runner = Arc::new(JobRunner::new(
            store.clone(),
            executor.clone(),
            "w1".to_string(),
            2,
        ));

        assert_eq!(runner.clone().poll_once().await.unwrap(), 1);
        wait_until_idle(&runner).await;
        assert_eq!(store.0.job("good").data.status, JobStatus::Succeeded);
    }

    #[tokio::test]
    async fn takes_no_more_jobs_than_free_slots() {
        let jobs = (0..5)
            .map(|i| {
                job(
                    &format!("j{i}"),
                    "user:a",
                    serde_json::json!({ "type": "generateAudio", "episodeId": "e1" }),
                    JobStatus::Queued,
                )
            })
            .collect();
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(jobs),
            owners: HashMap::from([("e1".to_string(), "user:a".to_string())]),
        });
        let runner = runner(store.clone(), Arc::new(FakeExecutor::default()));

        assert_eq!(runner.clone().poll_once().await.unwrap(), 2);
        wait_until_idle(&runner).await;
        assert_eq!(runner.clone().poll_once().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn fails_only_this_workers_interrupted_jobs() {
        let mut mine = job(
            "mine",
            "user:a",
            serde_json::json!({ "type": "generateAudio", "episodeId": "e1" }),
            JobStatus::Running,
        );
        mine.data.worker_id = Some("w1".to_string());
        let mut other = mine.clone();
        other.id = "other".to_string();
        other.data.worker_id = Some("w2".to_string());
        let store = Arc::new(FakeStore {
            jobs: Mutex::new(vec![mine, other]),
            owners: HashMap::new(),
        });
        let runner = runner(store.clone(), Arc::new(FakeExecutor::default()));

        assert_eq!(runner.fail_interrupted().await.unwrap(), 1);
        assert_eq!(store.job("mine").data.status, JobStatus::Failed);
        assert_eq!(store.job("other").data.status, JobStatus::Running);
    }

    #[test]
    fn trace_id_falls_back_to_traceparent_of_creation() {
        let mut data = JobData::queued(
            &Args::GenerateAudio {
                episode_id: "e".to_string(),
            },
            Some("00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01".to_string()),
        )
        .unwrap();
        assert_eq!(
            data.trace_id().as_deref(),
            Some("0af7651916cd43dd8448eb211c80319c")
        );
        data.trace_id = Some("x".to_string());
        assert_eq!(data.trace_id().as_deref(), Some("x"));
    }

    /// 実物の CMS で、積む → `queued` の一覧 → `If-Match` で取る（2 回目は 412 で取れない）→ 結果を書く を確かめる。
    /// `CMS_URL=... CMS_TENANT=botcast API_KEY=... CMS_TEST_OWNER=user:xxxx cargo test -p worker -- --ignored jobs_against_cms`
    #[tokio::test]
    #[ignore = "requires a running botcast-cms"]
    async fn jobs_against_cms() {
        let cms = CmsClient::from_env();
        crate::usecase::collections::seed(&cms).await.unwrap();
        let owner = std::env::var("CMS_TEST_OWNER").expect("CMS_TEST_OWNER");

        let args = Args::GenerateAudio {
            episode_id: format!("e-{}", uuid::Uuid::new_v4()),
        };
        let id = cms
            .enqueue(&owner, &JobData::queued(&args, None).unwrap())
            .await
            .unwrap();
        let queued = cms.list_by_status(JobStatus::Queued, 100).await.unwrap();
        let job = queued.into_iter().find(|j| j.id == id).expect("queued job");
        assert_eq!(job.owner_id.as_deref(), Some(owner.as_str()));

        let claimed = job.data.claimed("test", now());
        assert!(cms
            .update_if(&id, job.version, &claimed)
            .await
            .unwrap()
            .is_some());
        // 読んだときの version ではもう書けない（別の worker が取った）
        assert!(cms
            .update_if(&id, job.version, &claimed)
            .await
            .unwrap()
            .is_none());

        let done = claimed.finished(&Err("test".to_string()), None, None, now());
        cms.update(&id, &done).await.unwrap();
        let mine = cms.jobs_of(&owner).await.unwrap();
        let mine = mine.iter().find(|j| j.id == id).expect("owner's job");
        assert_eq!(mine.data.status, JobStatus::Failed);
        // 対象のエピソードが無ければ持ち主は無い
        assert_eq!(cms.target_owner(&args).await.unwrap(), None);
    }
}
