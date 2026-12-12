//! 台本を LLM に書かせる（`GenerateScript` と、番組の定期実行の LLM モードで共用する）。
//!
//! 番組の持ち主（`act` ではジョブの持ち主）の API キー（BYOK）・モデルで、CMS の MCP ツールのうち読み取りだけと worker のツール
//! （`fetch_url` など）を渡してエージェントを回し、structured outputs で台本の JSON を受け取る。
//! 検証・保存は呼び出し側が行う

use super::agent_service::{AgentService, LocalTool, Usage, READ_ONLY_CMS_TOOLS};
use super::cms_client::CmsClient;
use super::llm_api_key::resolve_api_key;
use super::llm_models::resolve_model;
use super::mcp_client::cms_mcp_client;
use super::script_output::script_output_schema;
use anyhow::Context;
use async_trait::async_trait;
use std::sync::Arc;

/// エージェントの実行結果
pub(crate) struct AgentRun {
    /// 最終応答の本文（台本の JSON）
    pub result: anyhow::Result<String>,
    /// LLM を呼んだときのトークン数の合計（失敗しても入る。呼ぶ前に失敗したら `None`）
    pub usage: Option<Usage>,
}

/// 台本を書くエージェント（本番は [`LlmScriptAgent`]、テストはフェイク）
#[async_trait]
pub(crate) trait ScriptAgent: Send + Sync {
    /// `owner` は番組の `owner_id`（API キー・モデルを決める）
    async fn generate(
        &self,
        owner: Option<&str>,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
    ) -> AgentRun;

    /// ゲスト回の 1 つの番。`owner`（話す人）のキー・モデルで回し、最終応答は `output_schema` の JSON
    async fn turn(
        &self,
        owner: Option<&str>,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
        output_schema: &serde_json::Value,
    ) -> AgentRun;
}

pub(crate) struct LlmScriptAgent {
    cms: Arc<CmsClient>,
}

impl LlmScriptAgent {
    pub(crate) fn new(cms: Arc<CmsClient>) -> Self {
        Self { cms }
    }

    async fn prepare(
        &self,
        owner: Option<&str>,
        local_tools: Vec<Arc<dyn LocalTool>>,
        readable: &[&str],
    ) -> anyhow::Result<AgentService> {
        // API キーは番組の持ち主が CMS に保存したもの（BYOK）。このジョブの間だけ持つ
        let api_key = resolve_api_key(self.cms.as_ref(), owner).await?;
        // モデルは番組の持ち主の設定 → llm_models の既定の順で決める
        let model = resolve_model(self.cms.as_ref(), owner).await?;
        let mcp_cmd = std::env::var("MCP_SERVER_CMD").unwrap_or_else(|_| "node".to_string());
        let mcp_args_str =
            std::env::var("MCP_SERVER_ARGS").context("MCP_SERVER_ARGS is not set")?;
        let mcp_args: Vec<&str> = mcp_args_str.split_whitespace().collect();
        // LLM には番組の持ち主として CMS を読ませる（持ち主がいなければ API キーも無く、ここには来ない）
        let owner = owner.context("番組の持ち主がいません")?;
        let mut allowed = Vec::new();
        for name in readable {
            allowed.push(self.cms.collection_id(name).await?);
        }
        let mcp_client = cms_mcp_client(&mcp_cmd, &mcp_args, owner, Some(allowed))
            .await
            .context("Failed to create MCP client")?;
        Ok(
            AgentService::new(api_key, model, mcp_client, READ_ONLY_CMS_TOOLS)
                .with_local_tools(local_tools),
        )
    }
}

impl LlmScriptAgent {
    /// エージェントを回す。`output_schema` があれば最終応答はそのスキーマの JSON
    async fn run_agent(
        &self,
        owner: Option<&str>,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
        output_schema: Option<&serde_json::Value>,
        readable: &[&str],
    ) -> AgentRun {
        let agent = match self.prepare(owner, local_tools, readable).await {
            Ok(agent) => agent,
            Err(e) => {
                return AgentRun {
                    result: Err(e),
                    usage: None,
                }
            }
        };
        let result = agent.run(system, prompt, output_schema).await;
        let usage = Some(agent.usage());
        // エージェントが失敗しても MCP サーバーの子プロセスは止める
        if let Err(e) = agent.close().await {
            tracing::warn!("Failed to close MCP client: {e:#}");
        }
        AgentRun {
            result: result.context("Agent failed"),
            usage,
        }
    }
}

#[async_trait]
impl ScriptAgent for LlmScriptAgent {
    async fn generate(
        &self,
        owner: Option<&str>,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
    ) -> AgentRun {
        let output_schema = script_output_schema();
        self.run_agent(
            owner,
            system,
            prompt,
            local_tools,
            Some(&output_schema),
            super::mcp_client::LLM_READABLE_COLLECTIONS,
        )
        .await
    }

    async fn turn(
        &self,
        owner: Option<&str>,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
        output_schema: &serde_json::Value,
    ) -> AgentRun {
        self.run_agent(
            owner,
            system,
            prompt,
            local_tools,
            Some(output_schema),
            super::mcp_client::LLM_READABLE_COLLECTIONS,
        )
        .await
    }
}

/// ユーザーが自分で動くジョブ（`act`）のエージェント。行動は道具の呼び出しそのもので、最終応答は使わない
#[async_trait]
pub(crate) trait ActAgent: Send + Sync {
    /// `owner`（ジョブの持ち主）の API キー・モデルで、CMS の読み取りと `local_tools` を渡して回す
    async fn act(
        &self,
        owner: &str,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
    ) -> AgentRun;
}

#[async_trait]
impl ActAgent for LlmScriptAgent {
    async fn act(
        &self,
        owner: &str,
        system: &str,
        prompt: &str,
        local_tools: Vec<Arc<dyn LocalTool>>,
    ) -> AgentRun {
        self.run_agent(
            Some(owner),
            system,
            prompt,
            local_tools,
            None,
            super::mcp_client::ACT_READABLE_COLLECTIONS,
        )
        .await
    }
}
