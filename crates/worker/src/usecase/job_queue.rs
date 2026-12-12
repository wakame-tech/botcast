//! botcast のジョブ。汎用のランナー（[`agent_kit::jobs`]）に、CMS の置き場（コレクション `jobs`）と
//! botcast のジョブの種類（ハンドラー）を載せる。
//!
//! web・API のクライアントは CMS に `status: queued` のジョブを作るだけで、worker に直接つながない。
//! worker は CMS を読みに行き（外への通信だけ）、`If-Match` で `running` にして 1 件ずつ取り、
//! 実行して結果を書き戻す。
//!
//! | queue | ジョブ | 枠 |
//! |---|---|---|
//! | `default` | `generateAudio`・`generateScript`・`generateEpisode` | `WORKER_CONCURRENCY`（既定 2） |
//! | `interactive` | `previewVoice`（声の試聴。wav をジョブのレコードの `output_*` に上げる） | 1。終わって 1 時間で消す |
//!
//! 認可は CMS とハンドラーに寄せる。ジョブを作れるのはログインしたユーザーで、ジョブの `owner_id` はその人になる。
//! ハンドラーは実行の前に、対象（エピソードの番組・番組・声）の持ち主がジョブの持ち主と同じことを確かめる
//! （LLM・TTS は持ち主の API キー・声で使うので、他人の番組・声のジョブを実行しない）。

use super::cms_client::{CmsClient, ListQuery};
use super::collections::{JOBS, JOB_OUTPUTS};
use super::task_service::Args;
use super::voice_preview::{is_valid_record_id, PreviewRequest, PreviewVoiceStore, VoicePreviewer};
use super::voices::{Engines, RefAudioCache};
use crate::error::Error;
use agent_kit::agent::Usage;
pub(crate) use agent_kit::jobs::{JobData, JobRecord, JobStatus};
use agent_kit::jobs::{JobHandler, JobOutput, JobRunner, JobStore, DEFAULT_QUEUE, OUTPUT_PREFIX};
use async_trait::async_trait;
use audio_generator::registry::TtsRegistry;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// 対話的なジョブ（試聴）の queue。長いエピソードの生成と枠を分け、待たせない
pub(crate) const INTERACTIVE_QUEUE: &str = "interactive";
const DEFAULT_CONCURRENCY: usize = 2;
/// 試聴のジョブ（と wav）を残す時間
const PREVIEW_RETENTION: Duration = Duration::from_secs(3600);
/// 番組・エピソードのジョブのタイムアウト（LLM と音声の合成で長くかかる）
const TASK_TIMEOUT: Duration = Duration::from_secs(2 * 3600);
/// 試聴のジョブのタイムアウト（合成を打ち切る [`super::voice_preview::PREVIEW_TIMEOUT`] より少し長く）
const PREVIEW_JOB_TIMEOUT: Duration = Duration::from_secs(300);
/// 声の試聴のジョブの種類
pub(crate) const PREVIEW_VOICE: &str = "previewVoice";

/// `previewVoice` の引数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[serde(deny_unknown_fields)]
pub(crate) enum PreviewArgs {
    PreviewVoice {
        voice_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
    },
}

/// クライアントが送った引数（`type` で種類を表す）から、積むジョブを作る。種類に応じて queue を決める
pub(crate) fn new_job(args: &Value, traceparent: Option<String>) -> Result<JobData, String> {
    if args["type"].as_str() == Some(PREVIEW_VOICE) {
        let preview: PreviewArgs =
            serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let PreviewArgs::PreviewVoice { voice_id, .. } = &preview;
        if !is_valid_record_id(voice_id) {
            return Err(format!("{voice_id:?} is not a valid voice id"));
        }
        let args = serde_json::to_value(&preview).map_err(|e| e.to_string())?;
        return Ok(JobData::queued(args, INTERACTIVE_QUEUE, traceparent));
    }
    let args: Args = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let args = serde_json::to_value(&args).map_err(|e| e.to_string())?;
    Ok(JobData::queued(args, DEFAULT_QUEUE, traceparent))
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
    /// ハンドラーが返した結果（試聴なら各テイクの seed と、wav を置いたフィールド）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

impl From<&JobRecord> for JobInfo {
    fn from(job: &JobRecord) -> Self {
        Self {
            id: job.id.clone(),
            name: job.data.kind().to_string(),
            status: job.data.status,
            error: job.data.error.clone(),
            created_at: job.created_at.clone(),
            finished_at: job.data.finished_at.clone(),
            trace_id: job.data.trace_id(),
            usage: job.data.usage,
            result: job.data.result.clone(),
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
        self.create_record_as(JOBS, data.to_value(), Some(owner))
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

#[async_trait]
impl JobStore for CmsClient {
    async fn list(
        &self,
        status: JobStatus,
        queue: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<JobRecord>> {
        let records = self
            .list_records_where(
                JOBS,
                vec![
                    format!("status:eq:{}", status.as_str()),
                    format!("queue:eq:{queue}"),
                ],
                "created_at",
                limit,
            )
            .await?;
        Ok(records.iter().filter_map(JobRecord::from_record).collect())
    }

    async fn get(&self, id: &str) -> anyhow::Result<Option<JobRecord>> {
        Ok(self
            .get_record_as_service(JOBS, id)
            .await?
            .as_ref()
            .and_then(JobRecord::from_record))
    }

    async fn update_if(
        &self,
        id: &str,
        version: i64,
        data: &JobData,
    ) -> anyhow::Result<Option<i64>> {
        self.update_record_data_if(JOBS, id, data.to_value(), version)
            .await
    }

    async fn update(&self, id: &str, data: &JobData) -> anyhow::Result<()> {
        self.update_record_data(JOBS, id, data.to_value()).await
    }

    async fn delete(&self, id: &str, files: &[String]) -> anyhow::Result<()> {
        // レコードを消してもファイルは残るので、先にファイルを消す
        for field in files {
            self.delete_file(JOBS, id, field).await?;
        }
        self.delete_record(JOBS, id).await
    }
}

/// ジョブの対象（エピソードなら番組）の持ち主を調べる窓口。テストで差し替える
#[async_trait]
pub(crate) trait TargetOwners: Send + Sync {
    /// 対象が無ければ `None`
    async fn target_owner(&self, args: &Args) -> anyhow::Result<Option<String>>;
}

#[async_trait]
impl TargetOwners for CmsClient {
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

/// ジョブの実行（[`super::task_service::TaskService`]）。テストで差し替える
#[async_trait]
pub(crate) trait JobExecutor: Send + Sync {
    async fn execute(&self, args: Args, usage: &mut Option<Usage>) -> Result<(), Error>;
}

fn parse_args(job: &JobRecord) -> Result<Args, String> {
    serde_json::from_value(job.data.args.clone())
        .map_err(|e| format!("ジョブの引数が正しくありません: {e}"))
}

/// 番組・エピソードのジョブ（`generateAudio`・`generateScript`・`generateEpisode`）
pub(crate) struct TaskHandler {
    pub owners: Arc<dyn TargetOwners>,
    pub executor: Arc<dyn JobExecutor>,
}

#[async_trait]
impl JobHandler for TaskHandler {
    async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
        let args = parse_args(job)?;
        let owner = self
            .owners
            .target_owner(&args)
            .await
            .map_err(|e| format!("ジョブの対象を読めませんでした: {e:#}"))?;
        if owner.is_none() || owner != job.owner_id {
            return Err(
                "ジョブの対象が見つからないか、ジョブを積んだ人の番組ではありません".to_string(),
            );
        }
        Ok(())
    }

    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        self.executor
            .execute(parse_args(job)?, &mut out.usage)
            .await
            // context の連鎖まで含めてジョブのメッセージ・span に残す
            .map_err(|Error::Other(e)| format!("{e:#}"))
    }

    fn timeout(&self) -> Duration {
        TASK_TIMEOUT
    }
}

/// ジョブのレコードにファイルを上げる窓口。テストで差し替える
#[async_trait]
pub(crate) trait JobFiles: Send + Sync {
    async fn upload(
        &self,
        job_id: &str,
        field: &str,
        data: &[u8],
        content_type: &str,
    ) -> anyhow::Result<()>;
}

#[async_trait]
impl JobFiles for CmsClient {
    async fn upload(
        &self,
        job_id: &str,
        field: &str,
        data: &[u8],
        content_type: &str,
    ) -> anyhow::Result<()> {
        self.upload_file(JOBS, job_id, field, data, content_type)
            .await
            .map(|_| ())
    }
}

/// 声の試聴（`previewVoice`）。テイクごとに wav を `output_0` 〜 に上げ、結果に seed とフィールド名を返す
pub(crate) struct PreviewVoiceHandler {
    pub store: Arc<dyn PreviewVoiceStore>,
    pub tts: Arc<TtsRegistry>,
    pub engines: Arc<Engines>,
    /// TTS の名前空間（CMS のテナント ID）
    pub namespace: String,
    pub ref_audios: Arc<RefAudioCache>,
    pub files: Arc<dyn JobFiles>,
}

fn parse_preview(job: &JobRecord) -> Result<(String, PreviewRequest), String> {
    let PreviewArgs::PreviewVoice {
        voice_id,
        text,
        count,
    } = serde_json::from_value(job.data.args.clone())
        .map_err(|e| format!("ジョブの引数が正しくありません: {e}"))?;
    Ok((voice_id, PreviewRequest { text, count }))
}

#[async_trait]
impl JobHandler for PreviewVoiceHandler {
    async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
        let (voice_id, _) = parse_preview(job)?;
        let owner = job.owner_id.as_deref().ok_or("ジョブの持ち主がいません")?;
        if !is_valid_record_id(&voice_id) {
            return Err(format!("{voice_id:?} is not a valid voice id"));
        }
        let voice = self
            .store
            .voice_as(&voice_id, owner)
            .await
            .map_err(|e| format!("声を読めませんでした: {e:#}"))?;
        // CMS の read: owner に加えて、持ち主を確かめる（管理者・サービスでも他人の声は使わない）
        if voice.and_then(|v| v.owner_id).as_deref() != Some(owner) {
            return Err("声が見つからないか、ジョブを積んだ人の声ではありません".to_string());
        }
        Ok(())
    }

    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        let (voice_id, req) = parse_preview(job)?;
        let owner = job.owner_id.as_deref().ok_or("ジョブの持ち主がいません")?;
        let previewer = VoicePreviewer {
            store: self.store.as_ref(),
            tts: &self.tts,
            engines: &self.engines,
            namespace: &self.namespace,
            ref_audios: &self.ref_audios,
        };
        let preview = previewer
            .generate(owner, &voice_id, &req)
            .await
            .map_err(|e| format!("{e:#}"))?;
        let mut takes = vec![];
        for (i, take) in preview.takes.iter().take(JOB_OUTPUTS).enumerate() {
            let field = format!("{OUTPUT_PREFIX}{i}");
            let audio = BASE64
                .decode(&take.audio_base64)
                .map_err(|e| format!("音声を読めませんでした: {e}"))?;
            self.files
                .upload(&job.id, &field, &audio, &take.content_type)
                .await
                .map_err(|e| format!("音声を保存できませんでした: {e:#}"))?;
            takes.push(json!({
                "seed": take.seed,
                "field": field,
                "contentType": take.content_type,
                "elapsedMs": take.elapsed_ms,
            }));
        }
        out.result = Some(json!({
            "voiceId": preview.voice_id,
            "engine": preview.engine,
            "text": preview.text,
            "takes": takes,
        }));
        Ok(())
    }

    fn timeout(&self) -> Duration {
        PREVIEW_JOB_TIMEOUT
    }
}

/// 環境変数の `WORKER_ID`（既定 `botcast-worker`）
pub(crate) fn worker_id_from_env() -> String {
    std::env::var("WORKER_ID").unwrap_or_else(|_| "botcast-worker".to_string())
}

/// 環境変数の `WORKER_CONCURRENCY`（既定 2）
pub(crate) fn concurrency_from_env() -> usize {
    std::env::var("WORKER_CONCURRENCY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_CONCURRENCY)
}

/// `default` の queue（番組・エピソードのジョブ）のランナー
pub(crate) fn task_runner(
    cms: Arc<CmsClient>,
    executor: Arc<dyn JobExecutor>,
    worker_id: String,
    concurrency: usize,
) -> JobRunner {
    let handler: Arc<dyn JobHandler> = Arc::new(TaskHandler {
        owners: cms.clone(),
        executor,
    });
    let handlers = ["generateAudio", "generateScript", "generateEpisode"]
        .into_iter()
        .map(|kind| (kind.to_string(), handler.clone()))
        .collect();
    JobRunner::new(cms, handlers, worker_id, DEFAULT_QUEUE, concurrency)
}

/// `interactive` の queue（試聴）のランナー。終わったジョブは wav ごと 1 時間で消す
pub(crate) fn interactive_runner(
    handler: PreviewVoiceHandler,
    store: Arc<dyn JobStore>,
    worker_id: String,
) -> JobRunner {
    let handlers: HashMap<String, Arc<dyn JobHandler>> = HashMap::from([(
        PREVIEW_VOICE.to_string(),
        Arc::new(handler) as Arc<dyn JobHandler>,
    )]);
    JobRunner::new(store, handlers, worker_id, INTERACTIVE_QUEUE, 1)
        .with_retention(PREVIEW_RETENTION)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usecase::voice_preview::test_support::{Fixture, OWNER};
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeOwners {
        /// 対象の ID → 持ち主
        owners: HashMap<String, String>,
    }

    #[async_trait]
    impl TargetOwners for FakeOwners {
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
                return Err(Error::Other(
                    anyhow::anyhow!("boom").context("generating script"),
                ));
            }
            Ok(())
        }
    }

    fn job(owner: &str, args: Value) -> JobRecord {
        JobRecord {
            id: "j1".to_string(),
            owner_id: Some(owner.to_string()),
            version: 1,
            created_at: None,
            data: JobData::queued(args, DEFAULT_QUEUE, None),
        }
    }

    fn task_handler(executor: Arc<FakeExecutor>) -> TaskHandler {
        TaskHandler {
            owners: Arc::new(FakeOwners {
                owners: HashMap::from([
                    ("e1".to_string(), "user:a".to_string()),
                    ("p1".to_string(), "user:a".to_string()),
                ]),
            }),
            executor,
        }
    }

    #[tokio::test]
    async fn task_handler_runs_only_jobs_on_the_owners_podcast() {
        let executor = Arc::new(FakeExecutor::default());
        let handler = task_handler(executor.clone());

        let mine = job(
            "user:a",
            json!({ "type": "generateAudio", "episodeId": "e1" }),
        );
        handler.authorize(&mine).await.unwrap();
        let mut out = JobOutput::default();
        handler.run(&mine, &mut out).await.unwrap();
        assert_eq!(out.usage.unwrap().input_tokens, 10);

        let others = job(
            "user:b",
            json!({ "type": "generateEpisode", "podcastId": "p1" }),
        );
        assert!(handler.authorize(&others).await.is_err());
        let missing = job(
            "user:a",
            json!({ "type": "generateAudio", "episodeId": "gone" }),
        );
        assert!(handler.authorize(&missing).await.is_err());
        let bad = job("user:a", json!({ "type": "generateAudio" }));
        assert!(handler
            .authorize(&bad)
            .await
            .unwrap_err()
            .contains("引数が正しくありません"));
        assert_eq!(executor.ran.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn task_handler_keeps_error_context_and_usage_of_failed_job() {
        let handler = task_handler(Arc::new(FakeExecutor {
            fail: true,
            ..Default::default()
        }));
        let mut out = JobOutput::default();
        let err = handler
            .run(
                &job(
                    "user:a",
                    json!({ "type": "generateAudio", "episodeId": "e1" }),
                ),
                &mut out,
            )
            .await
            .unwrap_err();
        assert_eq!(err, "generating script: boom");
        assert_eq!(out.usage.unwrap().input_tokens, 10);
    }

    #[test]
    fn new_job_puts_previews_on_the_interactive_queue() {
        let preview = new_job(
            &json!({ "type": "previewVoice", "voiceId": "v1", "count": 2 }),
            None,
        )
        .unwrap();
        assert_eq!(preview.queue, INTERACTIVE_QUEUE);
        assert_eq!(
            preview.args,
            json!({ "type": "previewVoice", "voiceId": "v1", "count": 2 })
        );
        let task = new_job(
            &json!({ "type": "generateEpisode", "podcastId": "p1" }),
            None,
        )
        .unwrap();
        assert_eq!(task.queue, DEFAULT_QUEUE);
        assert_eq!(task.status, JobStatus::Queued);

        for bad in [
            json!({ "type": "previewVoice", "voiceId": "../x" }),
            json!({ "type": "previewVoice", "voiceId": "v1", "extra": 1 }),
            json!({ "type": "dropTables" }),
            json!({ "type": "generateAudio" }),
        ] {
            assert!(new_job(&bad, None).is_err(), "{bad}");
        }
    }

    #[derive(Default)]
    struct FakeFiles {
        uploaded: Mutex<Vec<(String, String, usize, String)>>,
    }

    #[async_trait]
    impl JobFiles for FakeFiles {
        async fn upload(
            &self,
            job_id: &str,
            field: &str,
            data: &[u8],
            content_type: &str,
        ) -> anyhow::Result<()> {
            self.uploaded.lock().unwrap().push((
                job_id.to_string(),
                field.to_string(),
                data.len(),
                content_type.to_string(),
            ));
            Ok(())
        }
    }

    fn preview_handler(files: Arc<FakeFiles>) -> PreviewVoiceHandler {
        let fixture = Fixture::new();
        PreviewVoiceHandler {
            store: Arc::new(fixture.store),
            tts: Arc::new(fixture.tts),
            engines: Arc::new(fixture.engines),
            namespace: "botcast".to_string(),
            ref_audios: Arc::new(fixture.ref_audios),
            files,
        }
    }

    #[tokio::test]
    async fn preview_handler_uploads_each_take_and_returns_fields() {
        let files = Arc::new(FakeFiles::default());
        let handler = preview_handler(files.clone());
        let job = job(
            OWNER,
            json!({ "type": "previewVoice", "voiceId": "v1", "text": "こんにちは", "count": 2 }),
        );

        handler.authorize(&job).await.unwrap();
        let mut out = JobOutput::default();
        handler.run(&job, &mut out).await.unwrap();

        let uploaded = files.uploaded.lock().unwrap();
        assert_eq!(
            uploaded
                .iter()
                .map(|(id, f, size, ct)| (id.as_str(), f.as_str(), *size > 0, ct.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("j1", "output_0", true, "audio/wav"),
                ("j1", "output_1", true, "audio/wav")
            ]
        );
        let result = out.result.unwrap();
        assert_eq!(result["voiceId"], "v1");
        assert_eq!(result["text"], "こんにちは");
        assert_eq!(result["takes"][1]["field"], "output_1");
        assert!(result["takes"][0]["seed"].is_i64());
    }

    /// 実行中に CMS へ wav を上げるだけのハンドラー（結合テスト用）
    struct UploadingHandler(Arc<CmsClient>);

    #[async_trait]
    impl JobHandler for UploadingHandler {
        async fn authorize(&self, _: &JobRecord) -> Result<(), String> {
            Ok(())
        }
        async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
            self.0
                .upload(&job.id, "output_0", b"RIFF....WAVE", "audio/wav")
                .await
                .map_err(|e| format!("{e:#}"))?;
            out.result = Some(json!({ "takes": [{ "field": "output_0" }] }));
            Ok(())
        }
    }

    /// 本物の CMS で、積む → 取る（2 回目は取れない）→ 実行中にファイルを上げる → 結果を書く（ファイルは残る）
    /// → 持ち主が読める → 保持期間のあとファイルごと消える、を確かめる。
    /// `CMS_URL`・`CMS_TENANT`・`API_KEY`（service）・`CMS_TEST_OWNER`（`user:xxxx`）を設定して
    /// `cargo test -p worker -- --ignored jobs_against_cms` で走らせる（コレクションを seed する）
    #[tokio::test]
    #[ignore]
    async fn jobs_against_cms() {
        let cms = Arc::new(CmsClient::from_env());
        crate::usecase::collections::seed(&cms).await.unwrap();
        let owner = std::env::var("CMS_TEST_OWNER").expect("CMS_TEST_OWNER");

        let id = cms
            .enqueue(
                &owner,
                &new_job(&json!({ "type": "previewVoice", "voiceId": "v1" }), None).unwrap(),
            )
            .await
            .unwrap();
        let queued = cms
            .list(JobStatus::Queued, INTERACTIVE_QUEUE, 100)
            .await
            .unwrap();
        let job = queued.into_iter().find(|j| j.id == id).expect("queued job");
        assert_eq!(job.owner_id.as_deref(), Some(owner.as_str()));
        // 別の queue からは見えない
        assert!(!cms
            .list(JobStatus::Queued, DEFAULT_QUEUE, 100)
            .await
            .unwrap()
            .iter()
            .any(|j| j.id == id));

        let handlers: HashMap<String, Arc<dyn JobHandler>> = HashMap::from([(
            PREVIEW_VOICE.to_string(),
            Arc::new(UploadingHandler(cms.clone())) as Arc<dyn JobHandler>,
        )]);
        let runner = Arc::new(
            JobRunner::new(
                cms.clone(),
                handlers,
                "it".to_string(),
                INTERACTIVE_QUEUE,
                1,
            )
            .with_retention(Duration::from_secs(60)),
        );
        assert!(runner.clone().poll_once().await.unwrap() >= 1);
        for _ in 0..100 {
            if runner.available() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // 読んだときの version ではもう書けない（別の worker が取った）
        let stale = job.data.claimed("other", "now".to_string());
        assert!(cms
            .update_if(&id, job.version, &stale)
            .await
            .unwrap()
            .is_none());

        let done = cms.get(&id).await.unwrap().expect("job");
        assert_eq!(
            done.data.status,
            JobStatus::Succeeded,
            "{:?}",
            done.data.error
        );
        assert_eq!(done.data.worker_id.as_deref(), Some("it"));
        assert_eq!(
            done.data.outputs.keys().collect::<Vec<_>>(),
            vec!["output_0"]
        );
        assert_eq!(
            done.data.result.as_ref().unwrap()["takes"][0]["field"],
            "output_0"
        );

        let mine = cms.jobs_of(&owner).await.unwrap();
        assert!(mine.iter().any(|j| j.id == id));

        let later = chrono::Utc::now() + chrono::Duration::hours(1);
        assert!(runner.purge_finished(later).await.unwrap() >= 1);
        assert!(cms.get(&id).await.unwrap().is_none());
        // もう無いジョブ・ファイルを消してもエラーにしない（途中で失敗した掃除をやり直せる）
        cms.delete(&id, &["output_0".to_string()]).await.unwrap();

        // 対象のエピソードが無ければ持ち主は無い
        let args = Args::GenerateAudio {
            episode_id: format!("e-{}", uuid::Uuid::new_v4()),
        };
        assert_eq!(cms.target_owner(&args).await.unwrap(), None);
    }

    #[tokio::test]
    async fn preview_handler_refuses_someone_elses_or_missing_voice() {
        let handler = preview_handler(Arc::new(FakeFiles::default()));
        for voice_id in ["v2", "gone"] {
            let job = job(
                OWNER,
                json!({ "type": "previewVoice", "voiceId": voice_id }),
            );
            assert!(handler.authorize(&job).await.is_err(), "{voice_id}");
        }
    }
}
