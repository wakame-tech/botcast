//! botcast-cms の MCP サーバーのクライアント（[`agent_kit::mcp_client`]）

pub use agent_kit::mcp_client::*;

use serde_json::{Map, Value};
use tokio::process::Command;

/// MCP サーバー（Node.js の OpenTelemetry）がトレースを送る先の環境変数
const OTEL_EXPORTER_OTLP_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";

/// 子プロセスの `OTEL_EXPORTER_OTLP_ENDPOINT`。worker の環境に明示されていればそのまま引き継ぐ（`None`）。
/// 無ければ worker と同じ collector（`OTLP_COLLECTOR_ENDPOINT`。どちらも OTLP の gRPC）にする
fn mcp_otlp_endpoint(explicit: Option<String>, worker_endpoint: Option<String>) -> Option<String> {
    match explicit {
        Some(_) => None,
        None => worker_endpoint.filter(|e| !e.is_empty()),
    }
}

/// CMS のツールに worker が固定で入れる引数。LLM に見せるスキーマから外し、呼ぶたびに上書きする
/// - `tenantId`: テナント（他テナントへの越境を防ぐ）
/// - `X-On-Behalf-Of`: ジョブの番組の持ち主。service のキーで、持ち主として読む
///   （持ち主しか読めないデータを読め、他人のデータは読めない。LLM に代理のユーザーを選ばせない）
fn cms_fixed_args(tenant: String, owner: &str) -> Map<String, Value> {
    Map::from_iter([
        ("tenantId".to_string(), Value::String(tenant)),
        (
            "X-On-Behalf-Of".to_string(),
            Value::String(owner.to_string()),
        ),
    ])
}

/// botcast-cms の MCP サーバーにつなぐ。テナントと代理のユーザー（`owner`）は worker が固定する（[`cms_fixed_args`]）。
/// MCP サーバーのトレースは worker と同じ collector に送らせ、`execute_tool` の span の子にする
pub async fn cms_mcp_client(
    mcp_cmd: &str,
    mcp_args: &[&str],
    owner: &str,
    allowed_collections: Option<Vec<String>>,
) -> anyhow::Result<McpClient> {
    let tenant = std::env::var("CMS_TENANT").unwrap_or_else(|_| "botcast".to_string());
    let fixed_args = cms_fixed_args(tenant, owner);
    let mut command = Command::new(mcp_cmd);
    command.args(mcp_args);
    if let Some(endpoint) = mcp_otlp_endpoint(
        std::env::var(OTEL_EXPORTER_OTLP_ENDPOINT).ok(),
        std::env::var("OTLP_COLLECTOR_ENDPOINT").ok(),
    ) {
        command.env(OTEL_EXPORTER_OTLP_ENDPOINT, endpoint);
    }
    let client = McpClient::spawn(command, fixed_args).await?;
    Ok(match allowed_collections {
        Some(ids) => client.with_guard(allow_collections(ids)),
        None => client,
    })
}

/// 台本生成の LLM が読んでよいコレクションの名前。持ち主が読めるものでも、世界の裏設定の lint を抱えた
/// `jobs` などには届かせない（断るものを並べると増えたときに漏れるので、読んでよいものを並べる）
pub(crate) const LLM_READABLE_COLLECTIONS: &[&str] = &["podcasts", "episodes", "mails"];

/// ジョブ `act` の LLM が読めるコレクション。台本生成の分に、自分のジョブ（`jobs` は `read: owner`。前に何をしたかの記録）と
/// 自分の出演の同意（`appearances`）を足す
pub(crate) const ACT_READABLE_COLLECTIONS: &[&str] =
    &["podcasts", "episodes", "mails", "jobs", "appearances"];

/// `allowed`（コレクションの ID）のレコードを読む呼び出しだけを通す guard（知らない形は断る）。
/// - 通すのは `CollectionApi_list`（コレクションの名前とスキーマだけ）と、`collectionId` が許可リストにある呼び出し
/// - `RecordApi_referencedBy` は結果のコレクション（`collection_id`）も許可リストにあること
///   （指定しないと、指しているレコードをコレクションを問わず返すため）
/// - `eval` / `input`（`x-reactive` の評価。入力に任意のレコード ID を渡せる）は断る
pub(crate) fn allow_collections(allowed: Vec<String>) -> agent_kit::mcp_client::ToolGuard {
    std::sync::Arc::new(move |name: &str, args: &serde_json::Value| {
        let ok = |key: &str| {
            args.get(key)
                .and_then(|v| v.as_str())
                .map(|c| c.strip_prefix("collection:").unwrap_or(c))
                .is_some_and(|c| allowed.iter().any(|a| a == c))
        };
        let present = |key: &str| args.get(key).is_some_and(|v| !v.is_null());
        let allowed_call = name == "CollectionApi_list"
            || (ok("collectionId")
                && (name != "RecordApi_referencedBy" || ok("collection_id"))
                && !present("eval")
                && !present("input"));
        (!allowed_call).then(|| {
            "このコレクションは読めません（読めるのは許されたコレクションだけ）".to_string()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_allows_only_listed_collections() {
        use serde_json::json;
        let g = allow_collections(vec!["p".to_string(), "e".to_string(), "m".to_string()]);
        assert!(g("RecordApi_list", &json!({ "collectionId": "e" })).is_none());
        assert!(g(
            "RecordApi_read",
            &json!({ "collectionId": "collection:p", "recordId": "r" })
        )
        .is_none());
        assert!(g("CollectionApi_list", &json!({})).is_none());
        // 世界・ジョブ・知らないコレクションは断る
        assert!(g("RecordApi_list", &json!({ "collectionId": "worlds_id" })).is_some());
        assert!(g("RecordApi_list", &json!({ "collectionId": "jobs_id" })).is_some());
        assert!(g("RecordApi_list", &json!({ "collectionId": 1 })).is_some());
        // collectionId の無い呼び出しは CollectionApi_list のほか断る（引数名が違っても素通りさせない）
        assert!(g("RecordApi_list", &json!({})).is_some());
        assert!(g("RecordApi_list", &json!({ "collection_id": "e" })).is_some());
        assert!(g("SomethingNew", &json!({ "recordId": "r" })).is_some());
        // x-reactive の評価で他のレコードを入力にさせない
        assert!(g(
            "RecordApi_read",
            &json!({ "collectionId": "e", "recordId": "r", "eval": "f" })
        )
        .is_some());
        assert!(g(
            "RecordApi_list",
            &json!({ "collectionId": "e", "input": "{\"a\":\"jobs:1\"}" })
        )
        .is_some());
        // referencedBy は結果のコレクションの指定が要る
        assert!(g(
            "RecordApi_referencedBy",
            &json!({ "collectionId": "p", "recordId": "r" })
        )
        .is_some());
        assert!(g(
            "RecordApi_referencedBy",
            &json!({ "collectionId": "p", "recordId": "r", "collection_id": "e" })
        )
        .is_none());
        assert!(g(
            "RecordApi_referencedBy",
            &json!({ "collectionId": "p", "recordId": "r", "collection_id": "jobs_id" })
        )
        .is_some());
    }

    #[test]
    fn tenant_and_owner_are_fixed_by_the_worker() {
        let args = cms_fixed_args("botcast".to_string(), "user:a");
        assert_eq!(args["tenantId"], "botcast");
        assert_eq!(args["X-On-Behalf-Of"], "user:a");
    }

    #[test]
    fn mcp_otlp_endpoint_defaults_to_worker_collector() {
        let worker = Some("http://otel-collector:4317".to_string());
        assert_eq!(
            mcp_otlp_endpoint(None, worker.clone()),
            Some("http://otel-collector:4317".to_string())
        );
        // 明示されていれば子プロセスがそのまま引き継ぐので上書きしない
        assert_eq!(
            mcp_otlp_endpoint(Some("http://x:4317".to_string()), worker),
            None
        );
        assert_eq!(mcp_otlp_endpoint(None, None), None);
        assert_eq!(mcp_otlp_endpoint(None, Some(String::new())), None);
    }

    fn test_owner() -> String {
        std::env::var("CMS_TEST_OWNER").expect("CMS_TEST_OWNER is not set")
    }

    fn mcp_server_path() -> String {
        std::env::var("MCP_SERVER_ARGS").expect("MCP_SERVER_ARGS is not set")
    }

    async fn make_client() -> McpClient {
        let path = mcp_server_path();
        let args: Vec<&str> = path.split_whitespace().collect();
        cms_mcp_client("node", &args, &test_owner(), None)
            .await
            .expect("failed to create client")
    }

    async fn resolve_collection_id(client: &McpClient, name: &str) -> String {
        let raw = client
            .call_tool("CollectionApi_list", serde_json::json!({}))
            .await
            .expect("failed to list collections");
        let start = raw
            .find('[')
            .or_else(|| raw.find('{'))
            .expect("no JSON in response");
        let json: serde_json::Value = serde_json::from_str(&raw[start..]).expect("invalid JSON");
        json.as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .and_then(|c| c["id"].as_str())
            .and_then(|id| id.strip_prefix("collection:"))
            .unwrap_or_else(|| panic!("collection '{}' not found", name))
            .to_string()
    }

    fn parse_created_id(result: &str) -> String {
        let start = result.find('{').expect("no JSON in result");
        let json: serde_json::Value = serde_json::from_str(&result[start..]).expect("invalid JSON");
        json["id"].as_str().expect("id field missing").to_string()
    }

    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server to be built"]
    async fn mcp_client_lists_tools() {
        let path = mcp_server_path();
        let args: Vec<&str> = path.split_whitespace().collect();
        let client = cms_mcp_client("node", &args, &test_owner(), None)
            .await
            .expect("failed to create client");
        let tools = client.tools();
        assert!(!tools.is_empty(), "expected at least one tool");
        // テナントと代理のユーザーは worker が固定するので、LLM に見せるスキーマに出さない
        for tool in tools {
            let schema = serde_json::to_string(&tool.input_schema).unwrap();
            assert!(!schema.contains("X-On-Behalf-Of"), "{}", tool.name);
            assert!(!schema.contains("tenantId"), "{}", tool.name);
        }
        let tool_names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert!(
            tool_names.contains(&"RecordApi_list"),
            "expected RecordApi_list tool"
        );
        client.close().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server to be built"]
    async fn mcp_client_creates_podcast() {
        let client = make_client().await;
        let col_id = resolve_collection_id(&client, "podcasts").await;

        let result = client
            .call_tool(
                "RecordApi_create",
                serde_json::json!({
                    "collectionId": col_id,
                    "requestBody": { "data": { "title": "test podcast", "icon": "🎙️" } }
                }),
            )
            .await
            .expect("failed to call tool");
        eprintln!("result: {}", result);
        assert!(result.contains("201"), "expected 201: {}", result);
        client.close().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server to be built"]
    async fn mcp_client_creates_episode() {
        let client = make_client().await;

        // まず podcast を作成して podcast_id を取得
        let podcast_col_id = resolve_collection_id(&client, "podcasts").await;
        let podcast_result = client
            .call_tool(
                "RecordApi_create",
                serde_json::json!({
                    "collectionId": podcast_col_id,
                    "requestBody": { "data": { "title": "podcast for episode test", "icon": "🎙️" } }
                }),
            )
            .await
            .expect("failed to create podcast");
        assert!(
            podcast_result.contains("201"),
            "podcast creation failed: {}",
            podcast_result
        );
        let podcast_record_id = parse_created_id(&podcast_result);
        eprintln!("created podcast id: {}", podcast_record_id);

        // episode を作成
        let ep_col_id = resolve_collection_id(&client, "episodes").await;
        let result = client
            .call_tool(
                "RecordApi_create",
                serde_json::json!({
                    "collectionId": ep_col_id,
                    "requestBody": {
                        "data": {
                            "title": "test episode",
                            "podcast_id": podcast_record_id
                        }
                    }
                }),
            )
            .await
            .expect("failed to call tool");
        eprintln!("result: {}", result);
        assert!(result.contains("201"), "expected 201: {}", result);
        client.close().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server to be built"]
    async fn mcp_client_calls_record_list() {
        let path = mcp_server_path();
        let args: Vec<&str> = path.split_whitespace().collect();
        let client = cms_mcp_client("node", &args, &test_owner(), None)
            .await
            .expect("failed to create client");
        let tool_names: Vec<&str> = client.tools().iter().map(|t| t.name.as_ref()).collect();
        eprintln!("available tools: {:?}", tool_names);
        let collection = resolve_collection_id(&client, "episodes").await;
        let result = client
            .call_tool(
                "RecordApi_list",
                serde_json::json!({ "collectionId": collection }),
            )
            .await
            .expect("failed to call tool");
        assert!(!result.is_empty(), "expected non-empty result");
        eprintln!("result: {}", result);
        assert!(
            result.contains("Status:"),
            "expected API response in: {}",
            result
        );
        client.close().await.unwrap();
    }

    /// 実物の MCP で、許可リストの外（jobs）が断られ、中（episodes）は読める
    /// `MCP_SERVER_ARGS=... CMS_URL=... API_KEY=... CMS_TEST_OWNER=user:xxxx cargo test -p worker -- --ignored mcp_guard`
    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server and a CMS (CMS_URL, API_KEY, CMS_TEST_OWNER)"]
    async fn mcp_guard_denies_collections_outside_the_allowlist() {
        let path = mcp_server_path();
        let args: Vec<&str> = path.split_whitespace().collect();
        let cms = crate::usecase::cms_client::CmsClient::from_env();
        let episodes = cms.collection_id("episodes").await.unwrap();
        let jobs = cms.collection_id("jobs").await.unwrap();
        let client = cms_mcp_client("node", &args, &test_owner(), Some(vec![episodes.clone()]))
            .await
            .unwrap();
        let denied = client
            .call_tool(
                "RecordApi_list",
                serde_json::json!({ "collectionId": jobs }),
            )
            .await
            .unwrap();
        assert!(denied.contains("読めません"), "{denied}");
        let ok = client
            .call_tool(
                "RecordApi_list",
                serde_json::json!({ "collectionId": episodes }),
            )
            .await
            .unwrap();
        assert!(!ok.contains("読めません"), "{ok}");
        client.close().await.unwrap();
    }

    /// LLM が MCP で読むのは番組の持ち主として。持ち主の声は読め、ほかの人（service が作ったもの）の声は読めない
    #[tokio::test]
    #[ignore = "requires botcast-cms MCP server and a CMS (CMS_URL, API_KEY, CMS_TEST_OWNER)"]
    async fn mcp_reads_as_the_owner() {
        let cms = crate::usecase::cms_client::CmsClient::from_env();
        crate::usecase::collections::seed(&cms).await.unwrap();
        let owner = test_owner();
        let voice = |slug: &str| serde_json::json!({ "slug": slug, "name": slug, "engine": "irodori", "voice_id": "none" });
        let slug = |who: &str| format!("{who}-{}", uuid::Uuid::new_v4().simple());
        let mine = cms
            .create_record_as("voices", voice(&slug("mine")), Some(&owner))
            .await
            .unwrap();
        let others = cms
            .create_record_as("voices", voice(&slug("others")), None)
            .await
            .unwrap();

        let client = make_client().await;
        let collection = resolve_collection_id(&client, "voices").await;
        let result = client
            .call_tool(
                "RecordApi_list",
                serde_json::json!({ "collectionId": collection, "limit": 100 }),
            )
            .await
            .unwrap();
        assert!(result.contains(&mine), "{result}");
        assert!(!result.contains(&others), "{result}");
        client.close().await.unwrap();
    }
}
