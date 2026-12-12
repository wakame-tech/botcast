//! Cloudflare Artifacts の repo を世界の git remote にする [`GitRemotes`]。
//!
//! - 制御面（REST、Cloudflare の API トークン。権限は Artifacts > Edit）で repo を作り、repo ごとの短い TTL のトークンを出す
//! - データ面（git over HTTPS）は `world-git` が repo のトークンで clone / push する
//! - API トークンは namespace の全 repo のトークンを出せる。どの repo を開いてよいかは呼ぶ側（worker の `worlds`）が決める
//! - トークンは Debug・ログ・エラーに出さない

use async_trait::async_trait;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;
use tracing::Instrument;
use world_git::{GitRemote, GitRemotes, BRANCH};

/// repo のトークンの寿命（秒）。clone / push 1 回ぶんで足りる長さ
const TOKEN_TTL_SECS: u64 = 600;
/// 既にある repo の名前で作ろうとした
const ALREADY_EXISTS: i64 = 10201;

pub struct ArtifactsRemotes {
    api_base: String,
    git_base: String,
    namespace: String,
    api_token: String,
    http: reqwest::Client,
}

impl std::fmt::Debug for ArtifactsRemotes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtifactsRemotes")
            .field("api_base", &self.api_base)
            .field("namespace", &self.namespace)
            .field("api_token", &"***")
            .finish()
    }
}

impl ArtifactsRemotes {
    pub fn new(account_id: &str, namespace: &str, api_token: String) -> Self {
        Self::with_bases(
            &format!("https://api.cloudflare.com/client/v4/accounts/{account_id}"),
            &format!("https://{account_id}.artifacts.cloudflare.net"),
            namespace,
            api_token,
        )
    }

    /// REST と git の基底の URL を指定する（テストのフェイクのサーバーなど）
    pub fn with_bases(api_base: &str, git_base: &str, namespace: &str, api_token: String) -> Self {
        Self {
            api_base: api_base.trim_end_matches('/').to_string(),
            git_base: git_base.trim_end_matches('/').to_string(),
            namespace: namespace.to_string(),
            api_token,
            http: reqwest::Client::new(),
        }
    }

    /// `CLOUDFLARE_ACCOUNT_ID` / `CLOUDFLARE_API_TOKEN` / `ARTIFACTS_NAMESPACE`（既定は `botcast-<CMS_TENANT>`）。
    /// アカウントかトークンが無ければ `None`
    pub fn from_env() -> Option<Self> {
        let account = std::env::var("CLOUDFLARE_ACCOUNT_ID").ok()?;
        let token = std::env::var("CLOUDFLARE_API_TOKEN").ok()?;
        let namespace = std::env::var("ARTIFACTS_NAMESPACE").unwrap_or_else(|_| {
            let tenant = std::env::var("CMS_TENANT").unwrap_or_else(|_| "botcast".to_string());
            format!("botcast-{tenant}")
        });
        Some(Self::new(&account, &namespace, token))
    }

    fn url(&self, route: &str) -> String {
        format!(
            "{}/artifacts/namespaces/{}{route}",
            self.api_base, self.namespace
        )
    }

    async fn post<T: DeserializeOwned>(
        &self,
        route: &'static str,
        body: serde_json::Value,
    ) -> anyhow::Result<T> {
        let span = tracing::info_span!(
            "artifacts.request",
            otel.name = format!("POST {route}"),
            otel.kind = "client",
            http.response.status_code = tracing::field::Empty,
        );
        let res = self
            .http
            .post(self.url(route))
            .bearer_auth(&self.api_token)
            .json(&body)
            .send()
            .instrument(span.clone())
            .await?;
        let status = res.status();
        span.record("http.response.status_code", status.as_u16());
        let text = res.text().await?;
        let envelope: Envelope<T> = serde_json::from_str(&text).map_err(|e| {
            anyhow::anyhow!("Artifacts {route} returned {status} with an unreadable body: {e}")
        })?;
        match envelope.result {
            Some(result) if envelope.success => Ok(result),
            _ => Err(ApiError {
                status: status.as_u16(),
                errors: envelope.errors,
            }
            .into()),
        }
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ErrorItem>,
    result: Option<T>,
}

#[derive(Debug, Deserialize)]
pub struct ErrorItem {
    pub code: i64,
    #[serde(default)]
    pub message: String,
}

/// Artifacts の REST の失敗
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub errors: Vec<ErrorItem>,
}

impl ApiError {
    pub fn has_code(&self, code: i64) -> bool {
        self.errors.iter().any(|e| e.code == code)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Artifacts returned {}", self.status)?;
        for e in &self.errors {
            write!(f, "; {} {}", e.code, e.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ApiError {}

#[derive(Deserialize)]
struct CreatedToken {
    plaintext: String,
}

#[async_trait]
impl GitRemotes for ArtifactsRemotes {
    async fn create_repo(&self, repo: &str) -> anyhow::Result<()> {
        let created: anyhow::Result<serde_json::Value> = self
            .post("/repos", json!({ "name": repo, "default_branch": BRANCH }))
            .await;
        match created {
            Ok(_) => Ok(()),
            Err(e) => match e.downcast_ref::<ApiError>() {
                Some(api) if api.has_code(ALREADY_EXISTS) => {
                    anyhow::bail!("Artifacts repo {repo} already exists")
                }
                _ => Err(e),
            },
        }
    }

    async fn remote(&self, repo: &str, write: bool) -> anyhow::Result<GitRemote> {
        let scope = if write { "write" } else { "read" };
        let token: CreatedToken = self
            .post(
                "/tokens",
                json!({ "repo": repo, "scope": scope, "ttl": TOKEN_TTL_SECS }),
            )
            .await?;
        Ok(GitRemote {
            url: format!("{}/git/{}/{repo}.git", self.git_base, self.namespace),
            bearer: Some(token.plaintext),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(String, String, serde_json::Value)>>>;

    async fn serve(seen: Seen) -> String {
        async fn repos(
            State(seen): State<Seen>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> (axum::http::StatusCode, Json<serde_json::Value>) {
            let auth = headers["authorization"].to_str().unwrap().to_string();
            seen.lock()
                .unwrap()
                .push(("repos".into(), auth, body.clone()));
            if body["name"] == "taken" {
                return (
                    axum::http::StatusCode::CONFLICT,
                    Json(
                        json!({ "success": false, "errors": [{ "code": 10201, "message": "Already exists" }], "result": null }),
                    ),
                );
            }
            (
                axum::http::StatusCode::OK,
                Json(
                    json!({ "success": true, "errors": [], "result": { "id": "r1", "name": body["name"], "default_branch": "main", "remote": "x", "token": "t" } }),
                ),
            )
        }
        async fn tokens(
            State(seen): State<Seen>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            let auth = headers["authorization"].to_str().unwrap().to_string();
            seen.lock().unwrap().push(("tokens".into(), auth, body));
            Json(
                json!({ "success": true, "errors": [], "result": { "id": "t1", "plaintext": "art_v2_x_abc?expires=1", "scope": "read", "expires_at": "2026-12-12T00:00:00Z" } }),
            )
        }
        let app = Router::new()
            .route("/artifacts/namespaces/ns/repos", post(repos))
            .route("/artifacts/namespaces/ns/tokens", post(tokens))
            .with_state(seen);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn creates_repos_and_issues_short_tokens() {
        let seen: Seen = Default::default();
        let base = serve(seen.clone()).await;
        let r = ArtifactsRemotes::with_bases(
            &base,
            "https://acc.artifacts.example",
            "ns",
            "API".into(),
        );

        r.create_repo("w-1").await.unwrap();
        let remote = r.remote("w-1", false).await.unwrap();
        assert_eq!(remote.url, "https://acc.artifacts.example/git/ns/w-1.git");
        assert_eq!(remote.bearer.as_deref(), Some("art_v2_x_abc?expires=1"));

        let err = r.create_repo("taken").await.unwrap_err();
        assert!(format!("{err:#}").contains("already exists"));

        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].1, "Bearer API");
        assert_eq!(
            seen[0].2,
            json!({ "name": "w-1", "default_branch": "main" })
        );
        assert_eq!(
            seen[1].2,
            json!({ "repo": "w-1", "scope": "read", "ttl": 600 })
        );
        // Debug にトークンを出さない
        assert!(!format!("{r:?}").contains("API\""));
        assert!(!format!("{remote:?}").contains("art_v2"));
    }

    /// 実物の Artifacts で、文書に無い 3 点を確かめる: 作った repo（最初の commit を push）を浅く clone できるか・
    /// 浅い clone から push できるか（`save`）・先を越された push が断られるか（楽観ロック）。
    /// `CLOUDFLARE_ACCOUNT_ID=... CLOUDFLARE_API_TOKEN=... ARTIFACTS_NAMESPACE=botcast-test cargo test -p world-artifacts -- --ignored against_artifacts`
    /// （repo を 1 つ作って残す。課金のあるアカウントへの操作）
    #[tokio::test]
    #[ignore = "needs a Cloudflare account with Artifacts"]
    async fn against_artifacts() {
        use world::{Change, FilePath, SaveError, WorldStore};
        use world_git::GitWorldStore;
        let remotes = ArtifactsRemotes::from_env().expect("CLOUDFLARE_* not set");
        let repo = format!(
            "w-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );
        let store = GitWorldStore::new(remotes);
        store.create(&repo).await.unwrap();
        let base = store.load(&repo).await.unwrap();
        assert!(base.files.is_empty());
        let put = |p: &str, b: &str| Change::Put {
            path: FilePath::new(p).unwrap(),
            body: b.to_string(),
        };
        let rev = store
            .save(&repo, &base.revision, vec![put("chapters/a.pug", "A")])
            .await
            .unwrap();
        assert_eq!(store.load(&repo).await.unwrap().revision, rev);

        // 2 つの浅い clone から続けて push すると、後の方が断られる
        let remotes = ArtifactsRemotes::from_env().unwrap();
        let remote = remotes.remote(&repo, true).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let git = |dir: &std::path::Path, args: &[&str]| {
            std::process::Command::new("git")
                .current_dir(dir)
                .env("LC_ALL", "C")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_COUNT", "3")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!(
                        "Authorization: Bearer {}",
                        remote.bearer.as_deref().unwrap()
                    ),
                )
                .env("GIT_CONFIG_KEY_1", "user.name")
                .env("GIT_CONFIG_VALUE_1", "t")
                .env("GIT_CONFIG_KEY_2", "user.email")
                .env("GIT_CONFIG_VALUE_2", "t@example.invalid")
                .args(args)
                .output()
                .unwrap()
        };
        for name in ["a", "b"] {
            let dir = tmp.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            assert!(git(
                &dir,
                &["clone", "--quiet", "--depth", "1", &remote.url, "."]
            )
            .status
            .success());
            std::fs::write(dir.join(format!("{name}.txt")), name).unwrap();
            assert!(git(&dir, &["add", "-A"]).status.success());
            assert!(git(&dir, &["commit", "--quiet", "-m", name])
                .status
                .success());
        }
        let first = git(
            &tmp.path().join("a"),
            &["push", "--quiet", &remote.url, "HEAD:main"],
        );
        assert!(
            first.status.success(),
            "{}",
            String::from_utf8_lossy(&first.stderr)
        );
        let second = git(
            &tmp.path().join("b"),
            &["push", "--quiet", &remote.url, "HEAD:main"],
        );
        assert!(
            !second.status.success(),
            "the stale push was accepted: optimistic locking does not hold"
        );
        eprintln!("rejected: {}", String::from_utf8_lossy(&second.stderr));

        // store から見ても、古い版での保存は Conflict
        let err = store
            .save(&repo, &rev, vec![put("chapters/b.pug", "B")])
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }
}
