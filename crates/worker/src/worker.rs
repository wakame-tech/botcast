use crate::{
    jobs::execute_task_job,
    usecase::{job_queue, provider::Provider, voices::RefAudioCache},
};
use audio_generator::workdir::WorkDir;
use kafru::{database::Db, manager::Manager, task::TaskRegistry};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) fn use_work_dir(task_id: &Uuid) -> anyhow::Result<WorkDir> {
    let keep = std::env::var("KEEP_WORKDIR")
        .unwrap_or("false".to_string())
        .parse()?;
    WorkDir::new(task_id, keep)
}

/// CMS の `jobs` を取って実行するループを起動する
/// （`default`: 番組・エピソード、`interactive`: 声の試聴・世界の lint。枠を分けて待たせない）
pub fn start_job_runner(provider: Arc<Provider>) {
    let worker_id = job_queue::worker_id_from_env();
    let tasks = Arc::new(job_queue::task_runner(
        provider.cms.clone(),
        Arc::new(provider.task_service()),
        worker_id.clone(),
        job_queue::concurrency_from_env(),
    ));
    let previews = Arc::new(job_queue::interactive_runner(
        job_queue::PreviewVoiceHandler {
            store: provider.cms.clone(),
            tts: provider.tts.clone(),
            engines: provider.engines.clone(),
            namespace: provider.tenant.clone(),
            ref_audios: Arc::new(RefAudioCache::default()),
            files: provider.cms.clone(),
        },
        crate::usecase::world_lint::LintWorldHandler {
            worlds: crate::usecase::worlds::world_store_from_env().map(|store| {
                Arc::new(crate::usecase::worlds::WorldAccess {
                    records: provider.cms.clone(),
                    store,
                })
            }),
            linter: Arc::new(worldline_runner::WorldlineCli::from_env()),
        },
        provider.cms.clone(),
        worker_id,
    ));
    tokio::spawn(tasks.run());
    tokio::spawn(previews.run());
}

/// kafru のスケジューラー（番組の定期実行の cron）と、発火を受けて CMS にジョブを積むハンドラーを起動する
pub fn start_worker(provider: Arc<Provider>, kafru_db: Arc<Db>) {
    execute_task_job::init_provider(provider);

    tokio::spawn(async move {
        let mut registry = TaskRegistry::new().await;
        registry
            .register("execute_task".to_string(), execute_task_job::create)
            .await;
        let registry = Arc::new(registry);

        let mut manager = Manager::new("botcast-worker".to_string(), "admin".to_string()).await;
        let _ = manager
            .worker(
                "default".to_string(),
                // 発火したら CMS にジョブを積むだけ（実行は JobRunner）
                1,
                registry,
                1,
                Some(kafru_db.clone()),
            )
            .await;
        let _ = manager
            .scheduler("default".to_string(), 1, Some(kafru_db))
            .await;

        tracing::info!("Schedules watching with kafru...");
        let _ = manager.wait().await;
    });
}

/// CMS の番組スケジュールを kafru に同期するタスクを起動する
pub fn start_schedule_sync(provider: Arc<Provider>, kafru_db: Arc<Db>) {
    tokio::spawn(async move {
        let sync =
            crate::usecase::schedule_sync::podcast_schedule_sync(provider.cms.clone(), kafru_db)
                .await;
        sync.run().await;
    });
}
