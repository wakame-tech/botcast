use super::cms_client::CmsClient;
use super::episode_generation::EpisodeGenerationService;
use super::episode_service::EpisodeService;
use super::task_service::TaskService;
use super::voices::Engines;
use super::world_context::{WorldContexts, WorldlineContexts};
use super::worlds::{world_store_from_env, WorldAccess};
use audio_generator::{config::TtsConfig, registry::TtsRegistry};
use std::sync::Arc;
use worldline_runner::WorldlineCli;

/// ユースケース層のサービスを組み立てるプロバイダー。
///
/// # クレート依存関係
///
/// ```mermaid
/// graph TD
///   worker --> audio_generator
///   worker --> cms["botcast-cms (REST / MCP)"]
///   worker --> kafru["kafru (SurrealDB。定期実行の cron)"]
///   worker --> readable_text
///   audio_generator --> tts["TTS エンジン (VOICEVOX 互換 / OpenAI 互換)"]
/// ```
#[cfg_attr(doc, aquamarine::aquamarine)]
#[derive(Clone)]
pub struct Provider {
    pub(crate) cms: Arc<CmsClient>,
    pub(crate) tts: Arc<TtsRegistry>,
    pub(crate) engines: Arc<Engines>,
    /// CMS のテナント ID（TTS のキャッシュをテナントごとに分ける）
    pub(crate) tenant: String,
    /// 世界の置き場所（環境変数が無ければ `None`）
    pub(crate) worlds: Option<Arc<WorldAccess>>,
}

impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provider").finish()
    }
}

impl Provider {
    /// TTS エンジンの設定からレジストリを作る（設定はここで検証する）
    pub fn new(tts_config: &TtsConfig) -> anyhow::Result<Self> {
        let cms = Arc::new(CmsClient::from_env());
        let tenant = cms.tenant().to_string();
        let worlds = world_store_from_env().map(|store| {
            Arc::new(WorldAccess {
                records: cms.clone(),
                store,
            })
        });
        Ok(Self {
            worlds,
            cms,
            tts: Arc::new(TtsRegistry::from_config(tts_config)?),
            engines: Arc::new(Engines::from_config(tts_config)),
            tenant,
        })
    }

    pub(crate) fn task_service(&self) -> TaskService {
        TaskService::new(
            self.cms.clone(),
            self.episode_service(),
            self.episode_generation_service(),
        )
    }

    pub(crate) fn episode_generation_service(&self) -> EpisodeGenerationService {
        EpisodeGenerationService::new(self.cms.clone(), self.world_contexts())
    }

    /// 番組の世界から台本生成の文脈を作る（worldline の CLI は `WORLDLINE_BIN`）
    pub(crate) fn world_contexts(&self) -> Arc<dyn WorldContexts> {
        let cli = Arc::new(WorldlineCli::from_env());
        Arc::new(WorldlineContexts {
            worlds: self.worlds.clone(),
            linter: cli.clone(),
            snapshotter: cli,
        })
    }

    /// ユーザーが自分で動くジョブ `act`
    pub(crate) fn act_handler(&self) -> super::act::ActHandler {
        super::act::ActHandler {
            store: self.cms.clone(),
            agent: Arc::new(super::script_agent::LlmScriptAgent::new(self.cms.clone())),
            skills: self.episode_generation_service().skill_loader(),
            worlds: self.world_contexts(),
        }
    }

    pub(crate) fn episode_service(&self) -> EpisodeService {
        EpisodeService::new(
            self.cms.clone(),
            self.tts.clone(),
            self.engines.clone(),
            self.tenant.clone(),
        )
    }
}
