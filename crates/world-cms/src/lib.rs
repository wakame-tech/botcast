//! 世界を botcast-cms に置く [`WorldStore`]。
//!
//! - 世界は `worlds` のレコード（`{ title, head }`）、ファイルは `world_files` のレコード（`{ world_id, path, body }`）
//! - 版は `worlds` のレコードの `version`。保存は batch 1 回（`worlds` の更新に `expected_version` を付け、
//!   ファイルの作成・更新・削除と一緒に、全部書くか何も書かない）
//! - 持ち主は [`CmsWorldStore::new`] の `owner`（`X-On-Behalf-Of`）。サービスのキーで持ち主として読み書きする
//! - スキーマの正本は worker の `collections.rs`。ここはその形のレコードを作るだけ
//! - worker の `CmsClient` は使わない（worker がこの crate に依存するので、逆向きは循環になる）

mod trace;

use async_trait::async_trait;
use cms_client::apis::{
    batch_api, collections_api, configuration::Configuration, record_api, Error as CmsError,
};
use cms_client::models;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use trace::{cms_error, traced};
use world::{Change, FilePath, Revision, SaveError, WorldFile, WorldSnapshot, WorldStore};

pub const WORLDS: &str = "worlds";
pub const WORLD_FILES: &str = "world_files";
/// 一覧を 1 回で読む件数
const PAGE: i32 = 200;

/// CMS の接続（設定とテナントと、コレクション名 → ID のキャッシュ）。持ち主ごとの [`CmsWorldStore`] で共有する
pub struct CmsConn {
    config: Configuration,
    tenant: String,
    collection_ids: Mutex<HashMap<String, String>>,
}

impl CmsConn {
    pub fn new(base_url: &str, tenant: &str, api_key: Option<String>) -> Self {
        let config = Configuration {
            base_path: base_url.trim_end_matches('/').to_string(),
            api_key: api_key
                .map(|key| cms_client::apis::configuration::ApiKey { prefix: None, key }),
            ..Configuration::new()
        };
        Self {
            config,
            tenant: tenant.to_string(),
            collection_ids: Mutex::new(HashMap::new()),
        }
    }

    /// worker と同じ環境変数（`CMS_URL` / `CMS_TENANT` / `API_KEY`）
    pub fn from_env() -> Self {
        let base_url =
            std::env::var("CMS_URL").unwrap_or_else(|_| "http://localhost:3002".to_string());
        let tenant = std::env::var("CMS_TENANT").unwrap_or_else(|_| "botcast".to_string());
        Self::new(&base_url, &tenant, std::env::var("API_KEY").ok())
    }

    /// コレクション名を ID（`collection:` 接頭辞なし）にする
    pub async fn collection_id(&self, name: &str) -> anyhow::Result<String> {
        let mut ids = self.collection_ids.lock().await;
        if let Some(id) = ids.get(name) {
            return Ok(id.clone());
        }
        let collections = traced(
            "GET",
            "/t/{tenantId}/collections",
            collections_api::collection_api_list(
                &self.config,
                collections_api::CollectionApiListParams {
                    tenant_id: self.tenant.clone(),
                    x_on_behalf_of: None,
                },
            ),
        )
        .await
        .map_err(cms_error)?;
        *ids = collections
            .into_iter()
            .map(|c| {
                let id =
                    c.id.strip_prefix("collection:")
                        .unwrap_or(&c.id)
                        .to_string();
                (c.name, id)
            })
            .collect();
        ids.get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("CMS collection '{name}' not found"))
    }
}

/// `worlds` のレコードの `data`
pub fn world_data(title: &str, head: i64) -> Value {
    json!({ "title": title, "head": head })
}

/// `world_files` のレコードの `data`
pub fn file_data(world_id: &str, file: &WorldFile) -> Value {
    json!({ "world_id": world_id, "path": file.path.as_str(), "body": file.body })
}

/// 持ち主として世界を読み書きする
pub struct CmsWorldStore {
    conn: Arc<CmsConn>,
    owner: Option<String>,
}

impl CmsWorldStore {
    /// `owner` は `user:<id>`（`X-On-Behalf-Of`）。`None` ならサービスとして（API キーのユーザーとして）読み書きする
    pub fn new(conn: Arc<CmsConn>, owner: Option<String>) -> Self {
        Self { conn, owner }
    }

    async fn read_world(&self, world: &str) -> anyhow::Result<models::Record> {
        traced(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_read(
                &self.conn.config,
                record_api::RecordApiReadParams {
                    tenant_id: self.conn.tenant.clone(),
                    collection_id: self.conn.collection_id(WORLDS).await?,
                    record_id: world.to_string(),
                    x_on_behalf_of: self.owner.clone(),
                    eval: None,
                    input: None,
                    vars: None,
                },
            ),
        )
        .await
        .map_err(cms_error)
    }

    /// 世界のファイルのレコードを全部読む（`(レコード ID, ファイル)` を `path` の順に）
    async fn read_files(&self, world: &str) -> anyhow::Result<Vec<(String, WorldFile)>> {
        let collection_id = self.conn.collection_id(WORLD_FILES).await?;
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let page = traced(
                "GET",
                "/t/{tenantId}/records/{collectionId}",
                record_api::record_api_list(
                    &self.conn.config,
                    record_api::RecordApiListParams {
                        tenant_id: self.conn.tenant.clone(),
                        collection_id: collection_id.clone(),
                        x_on_behalf_of: self.owner.clone(),
                        filter: Some(vec![format!("world_id:eq:{world}")]),
                        sort: Some("path".to_string()),
                        order: None,
                        limit: Some(PAGE),
                        offset: Some(offset),
                        eval: None,
                        input: None,
                        vars: None,
                    },
                ),
            )
            .await
            .map_err(cms_error)?;
            // CMS が limit を切り詰めても欠けないように、空のページが返るまで読む
            if page.is_empty() {
                break;
            }
            offset += page.len() as i32;
            for r in page {
                let path = FilePath::new(r.data["path"].as_str().unwrap_or_default())?;
                let body = r.data["body"].as_str().unwrap_or_default().to_string();
                out.push((r.id, WorldFile { path, body }));
            }
        }
        out.sort_by(|a, b| a.1.path.cmp(&b.1.path));
        // 同じ path のレコードが 2 件あると、どちらを書き換えるか決まらない
        if let Some(w) = out.windows(2).find(|w| w[0].1.path == w[1].1.path) {
            anyhow::bail!("world {world} has two records for {}", w[0].1.path);
        }
        Ok(out)
    }
}

fn op(kind: models::batch_operation::Op, collection_id: &str) -> models::BatchOperation {
    models::BatchOperation::new(kind, collection_id.to_string())
}

impl CmsWorldStore {
    /// 題名から世界を作り、CMS が決めた ID を返す
    pub async fn create_world(&self, title: &str) -> anyhow::Result<String> {
        let record = traced(
            "POST",
            "/t/{tenantId}/records/{collectionId}",
            record_api::record_api_create(
                &self.conn.config,
                record_api::RecordApiCreateParams {
                    tenant_id: self.conn.tenant.clone(),
                    collection_id: self.conn.collection_id(WORLDS).await?,
                    create_or_update_record: models::CreateOrUpdateRecord::new(world_data(
                        title, 0,
                    )),
                    x_on_behalf_of: self.owner.clone(),
                },
            ),
        )
        .await
        .map_err(cms_error)?;
        Ok(record.id)
    }
}

#[async_trait]
impl WorldStore for CmsWorldStore {
    /// CMS はレコードの ID をサーバーが決めるので、呼ぶ側の ID では作れない
    async fn create(&self, world: &str) -> anyhow::Result<()> {
        anyhow::bail!(
            "CMS assigns world ids; use CmsWorldStore::create_world instead of create({world})"
        )
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        let record = self.read_world(world).await?;
        let files = self
            .read_files(world)
            .await?
            .into_iter()
            .map(|(_, f)| f)
            .collect();
        Ok(WorldSnapshot {
            revision: Revision(record.version.to_string()),
            files,
        })
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        let record = self.read_world(world).await?;
        let current = Revision(record.version.to_string());
        if &current != base {
            return Err(SaveError::Conflict { current });
        }
        let worlds_id = self.conn.collection_id(WORLDS).await?;
        let files_id = self.conn.collection_id(WORLD_FILES).await?;
        let existing: HashMap<FilePath, String> = self
            .read_files(world)
            .await?
            .into_iter()
            .map(|(id, f)| (f.path, id))
            .collect();

        let title = record.data["title"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let head = record.data["head"].as_i64().unwrap_or(0) + 1;
        let mut world_op = op(models::batch_operation::Op::Update, &worlds_id);
        world_op.record_id = Some(world.to_string());
        world_op.data = Some(world_data(&title, head));
        world_op.expected_version = Some(record.version);
        let mut ops = vec![world_op];
        for change in &changes {
            match change {
                Change::Put { path, body } => {
                    let file = WorldFile {
                        path: path.clone(),
                        body: body.clone(),
                    };
                    let mut o = match existing.get(path) {
                        Some(id) => {
                            let mut o = op(models::batch_operation::Op::Update, &files_id);
                            o.record_id = Some(id.clone());
                            o
                        }
                        None => op(models::batch_operation::Op::Create, &files_id),
                    };
                    o.data = Some(file_data(world, &file));
                    ops.push(o);
                }
                Change::Delete { path } => {
                    if let Some(id) = existing.get(path) {
                        let mut o = op(models::batch_operation::Op::Delete, &files_id);
                        o.record_id = Some(id.clone());
                        ops.push(o);
                    }
                }
            }
        }

        let result = traced(
            "POST",
            "/t/{tenantId}/batch",
            batch_api::batch_api_execute(
                &self.conn.config,
                batch_api::BatchApiExecuteParams {
                    tenant_id: self.conn.tenant.clone(),
                    batch_request: models::BatchRequest::new(ops),
                    x_on_behalf_of: self.owner.clone(),
                },
            ),
        )
        .await;
        match result {
            Ok(res) => {
                // 結果は操作の順。先頭が worlds の更新
                let version = res
                    .results
                    .first()
                    .and_then(|r| r.record.as_ref())
                    .map(|r| r.version)
                    .ok_or_else(|| anyhow::anyhow!("batch returned no world record"))?;
                Ok(Revision(version.to_string()))
            }
            Err(CmsError::ResponseError(res))
                if res.status == reqwest::StatusCode::PRECONDITION_FAILED =>
            {
                let current = Revision(self.read_world(world).await?.version.to_string());
                Err(SaveError::Conflict { current })
            }
            Err(e) => Err(cms_error(e).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_data_shapes() {
        assert_eq!(world_data("t", 3), json!({ "title": "t", "head": 3 }));
        let f = WorldFile {
            path: FilePath::new("chapters/a.pug").unwrap(),
            body: "b".to_string(),
        };
        assert_eq!(
            file_data("w1", &f),
            json!({ "world_id": "w1", "path": "chapters/a.pug", "body": "b" })
        );
    }

    /// `CMS_URL=... CMS_TENANT=... API_KEY=...（service） CMS_TEST_OWNER=user:xxxx cargo test -p world-cms -- --ignored against_cms`
    /// （先に worker の seed でコレクションを作っておく）
    #[tokio::test]
    #[ignore = "needs a running botcast-cms"]
    async fn round_trip_against_cms() {
        let owner = std::env::var("CMS_TEST_OWNER").ok();
        let store = CmsWorldStore::new(Arc::new(CmsConn::from_env()), owner);
        let id = store.create_world("結合テスト").await.unwrap();
        let s = store.load(&id).await.unwrap();
        let put = |p: &str, b: &str| Change::Put {
            path: FilePath::new(p).unwrap(),
            body: b.to_string(),
        };
        let rev = store
            .save(
                &id,
                &s.revision,
                vec![put("chapters/a.pug", "A"), put("text/t.md", "T")],
            )
            .await
            .unwrap();
        let rev = store
            .save(
                &id,
                &rev,
                vec![
                    put("chapters/a.pug", "A2"),
                    Change::Delete {
                        path: FilePath::new("text/t.md").unwrap(),
                    },
                ],
            )
            .await
            .unwrap();
        let s = store.load(&id).await.unwrap();
        assert_eq!(s.revision, rev);
        assert_eq!(s.files.len(), 1);
        assert_eq!(s.files[0].body, "A2");
        // 古い版では書けない
        let err = store
            .save(
                &id,
                &Revision("1".to_string()),
                vec![put("chapters/b.pug", "B")],
            )
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }
}
