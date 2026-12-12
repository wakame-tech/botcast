use crate::{
    jobs::execute_task_job,
    usecase::{job_queue::JobRunner, provider::Provider},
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
pub fn start_job_runner(provider: Arc<Provider>) {
    let runner = Arc::new(JobRunner::from_env(
        provider.cms.clone(),
        Arc::new(provider.task_service()),
    ));
    tokio::spawn(runner.run());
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
