//! kafru の定期実行（番組の `schedule`）が発火したときのハンドラー。
//!
//! ここでは実行せず、番組の持ち主のジョブを CMS の `jobs` に積むだけにする（`X-On-Behalf-Of`）。
//! 実行は手動のジョブと同じく [`agent_kit::jobs::JobRunner`] が CMS から取って行うので、
//! 状態・結果・トークン数はどちらも CMS の `jobs` に残る。

use crate::trace_context;
use crate::usecase::job_queue::{JobData, JobInbox};
use crate::usecase::provider::Provider;
use crate::usecase::task_service::Args;
use async_trait::async_trait;
use kafru::task::{RecordId, TaskHandler};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use tracing::{field::Empty, Instrument};

static PROVIDER: OnceLock<Arc<Provider>> = OnceLock::new();

pub(crate) fn init_provider(provider: Arc<Provider>) {
    let _ = PROVIDER.set(provider);
}

pub(crate) fn create() -> Box<dyn TaskHandler> {
    Box::new(ExecuteTaskJob)
}

pub(crate) struct ExecuteTaskJob;

/// 番組の持ち主を調べる窓口（本番は CMS、テストはフェイク）
#[async_trait]
pub(crate) trait PodcastOwners: Send + Sync {
    async fn podcast_owner(&self, podcast_id: &str) -> anyhow::Result<Option<String>>;
}

#[async_trait]
impl PodcastOwners for crate::usecase::cms_client::CmsClient {
    async fn podcast_owner(&self, podcast_id: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .get_record_as_service("podcasts", podcast_id)
            .await?
            .and_then(|p| p["owner_id"].as_str().map(str::to_string)))
    }
}

#[async_trait]
impl TaskHandler for ExecuteTaskJob {
    async fn run(
        &self,
        params: HashMap<String, Value>,
        _queue_id: Option<RecordId>,
        _agent_id: Option<RecordId>,
    ) -> Result<(), String> {
        let span = tracing::info_span!(
            "schedule.fire",
            job.kind = Empty,
            otel.status_code = Empty,
            otel.status_message = Empty,
        );
        let provider = PROVIDER.get().ok_or("Provider not initialized")?;
        let cms = provider.cms.as_ref();
        let result = enqueue_scheduled(cms, cms, &params)
            .instrument(span.clone())
            .await;
        match &result {
            Ok(_) => {
                span.record("otel.status_code", "OK");
            }
            Err(e) => {
                tracing::error!(parent: &span, error = %e, "failed to enqueue scheduled job");
                trace_context::record_error(&span, e);
            }
        }
        result.map(|_| ())
    }
}

/// 定期実行の引数（`{ args: GenerateEpisode }`）から、番組の持ち主のジョブを積む。積んだジョブの ID を返す
pub(crate) async fn enqueue_scheduled(
    owners: &dyn PodcastOwners,
    inbox: &dyn JobInbox,
    params: &HashMap<String, Value>,
) -> Result<String, String> {
    let args: Args = serde_json::from_value(params.get("args").ok_or("args not found")?.clone())
        .map_err(|e| e.to_string())?;
    tracing::Span::current().record("job.kind", args.kind());
    let Args::GenerateEpisode { podcast_id } = &args else {
        return Err(format!("定期実行で積めないジョブです: {}", args.kind()));
    };
    let owner = owners
        .podcast_owner(podcast_id)
        .await
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| format!("番組 {podcast_id} が無いか、持ち主がいません"))?;
    let data = JobData::queued(
        serde_json::to_value(&args).map_err(|e| e.to_string())?,
        agent_kit::jobs::DEFAULT_QUEUE,
        trace_context::traceparent(&tracing::Span::current()),
    );
    inbox
        .enqueue(&owner, &data)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usecase::job_queue::{JobRecord, JobStatus};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        owners: HashMap<String, String>,
        enqueued: Mutex<Vec<(String, JobData)>>,
    }

    #[async_trait]
    impl PodcastOwners for Fake {
        async fn podcast_owner(&self, podcast_id: &str) -> anyhow::Result<Option<String>> {
            Ok(self.owners.get(podcast_id).cloned())
        }
    }

    #[async_trait]
    impl JobInbox for Fake {
        async fn enqueue(&self, owner: &str, data: &JobData) -> anyhow::Result<String> {
            self.enqueued
                .lock()
                .unwrap()
                .push((owner.to_string(), data.clone()));
            Ok("job1".to_string())
        }
        async fn jobs_of(&self, _: &str) -> anyhow::Result<Vec<JobRecord>> {
            Ok(vec![])
        }
    }

    fn params(args: Args) -> HashMap<String, Value> {
        HashMap::from([("args".to_string(), serde_json::to_value(args).unwrap())])
    }

    #[tokio::test]
    async fn scheduled_fire_enqueues_job_of_podcast_owner() {
        let fake = Fake {
            owners: HashMap::from([("p1".to_string(), "user:a".to_string())]),
            ..Default::default()
        };
        let id = enqueue_scheduled(
            &fake,
            &fake,
            &params(Args::GenerateEpisode {
                podcast_id: "p1".to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(id, "job1");
        let enqueued = fake.enqueued.lock().unwrap();
        assert_eq!(enqueued[0].0, "user:a");
        assert_eq!(enqueued[0].1.status, JobStatus::Queued);
        assert_eq!(enqueued[0].1.args["podcastId"], "p1");
    }

    #[tokio::test]
    async fn scheduled_fire_fails_without_podcast_or_other_kinds() {
        let fake = Fake::default();
        let missing = enqueue_scheduled(
            &fake,
            &fake,
            &params(Args::GenerateEpisode {
                podcast_id: "gone".to_string(),
            }),
        )
        .await;
        assert!(missing.is_err());
        let other = enqueue_scheduled(
            &fake,
            &fake,
            &params(Args::GenerateAudio {
                episode_id: "e".to_string(),
            }),
        )
        .await;
        assert!(other.is_err());
        assert!(fake.enqueued.lock().unwrap().is_empty());
    }
}
