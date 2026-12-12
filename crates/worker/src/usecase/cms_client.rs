use super::llm_api_key::ApiKey;
use anyhow::Context;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use cms_client::apis::{
    collections_api, configuration::Configuration, record_api, script_api, secrets_api,
    Error as CmsError,
};
use cms_client::models;
use std::collections::HashMap;
use std::fmt::Debug;
use tokio::sync::Mutex;
use tracing::Instrument;

/// `GET /records/{collection}` のクエリ
#[derive(Debug, Default, Clone)]
pub(crate) struct ListQuery {
    /// `<field>:<op>:<value>` 形式 (1 件のみ)
    pub filter: Option<String>,
    pub sort: Option<String>,
    pub order_desc: bool,
    pub limit: Option<u32>,
}

/// CMS から取得・アップロードするファイルの大きさの上限（web のアップロードも同じ値）
pub(crate) const MAX_FILE_SIZE: usize = 20 * 1024 * 1024;

/// レコードのファイルのフィールド（CMS が `/images/{field}` のアップロードで書き込む
/// `pointer` / `content_type` / `size` / `url`）のうち worker が使うもの
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct FileField {
    pub content_type: String,
    pub size: u64,
}

/// 取得したファイルの中身
#[derive(Debug, Clone)]
pub(crate) struct FileContent {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

/// `POST /scripts` の結果
#[derive(Debug, Clone)]
pub(crate) struct ScriptOutput {
    pub stdout: String,
    pub error: String,
}

/// botcast-cms の REST API クライアント。
///
/// - 通信は botcast-cms の spec から生成した `cms-client`（`crates/cms-client`。`just sync-cms-client` で取り込み直す）
/// - 認証は `X-Api-Key`（環境変数 `API_KEY` = CMS でテナント `botcast` の役割 `service` の機械用のユーザーに発行したキー）
/// - CMS はマルチテナントで、全エンドポイントが `/t/{tenantId}/...` 配下にある。
///   テナント (`CMS_TENANT`、既定 `botcast`) はクライアントが保持して毎回渡す
/// - collection ID は自動採番のため、名前から ID を `/collections` で解決してキャッシュする
/// - 音声・字幕ファイルは `/records/{c}/{r}/images/{field}` に Base64 で保存する
pub(crate) struct CmsClient {
    config: Configuration,
    tenant: String,
    collection_ids: Mutex<HashMap<String, String>>,
}

impl CmsClient {
    pub(crate) fn from_env() -> Self {
        let base_url =
            std::env::var("CMS_URL").unwrap_or_else(|_| "http://localhost:3002".to_string());
        let tenant = std::env::var("CMS_TENANT").unwrap_or_else(|_| "botcast".to_string());
        let api_key = std::env::var("API_KEY").ok();
        Self::new(base_url, tenant, api_key)
    }

    pub(crate) fn new(base_url: String, tenant: String, api_key: Option<String>) -> Self {
        let config = Configuration {
            base_path: base_url.trim_end_matches('/').to_string(),
            api_key: api_key
                .map(|key| cms_client::apis::configuration::ApiKey { prefix: None, key }),
            ..Configuration::new()
        };
        Self {
            config,
            tenant,
            collection_ids: Mutex::new(HashMap::new()),
        }
    }

    /// テナント ID
    pub(crate) fn tenant(&self) -> &str {
        &self.tenant
    }

    async fn list_collections(&self) -> anyhow::Result<Vec<models::Collection>> {
        traced_cms_call(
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
    }

    /// collection 名を ID（`collection:` 接頭辞なし）に解決する
    pub(crate) async fn collection_id(&self, name: &str) -> anyhow::Result<String> {
        let mut ids = self.collection_ids.lock().await;
        if let Some(id) = ids.get(name) {
            return Ok(id.clone());
        }
        *ids = parse_collection_ids(&self.list_collections().await?);
        ids.get(name)
            .cloned()
            .with_context(|| format!("CMS collection '{name}' not found"))
    }

    /// レコード全体 (`id` / `data` / `owner_id` / ...) を取得する
    pub(crate) async fn get_record(
        &self,
        collection: &str,
        record_id: &str,
    ) -> anyhow::Result<serde_json::Value> {
        let record = traced_cms_call(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_read(
                &self.config,
                record_api::RecordApiReadParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    x_on_behalf_of: None,
                    eval: None,
                    input: None,
                    vars: None,
                },
            ),
        )
        .await?;
        Ok(serde_json::to_value(record)?)
    }

    /// サービスとしてレコード全体を取得する。無い（404）なら `None`
    pub(crate) async fn get_record_as_service(
        &self,
        collection: &str,
        record_id: &str,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let result = traced_cms_call_raw(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_read(
                &self.config,
                record_api::RecordApiReadParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    x_on_behalf_of: None,
                    eval: None,
                    input: None,
                    vars: None,
                },
            ),
        )
        .await;
        match result {
            Ok(record) => Ok(Some(serde_json::to_value(record)?)),
            Err(CmsError::ResponseError(res)) if res.status == reqwest::StatusCode::NOT_FOUND => {
                Ok(None)
            }
            Err(e) => Err(cms_error(e)),
        }
    }

    /// `owner` として（`X-On-Behalf-Of`）レコード全体を取得する。無い・読めない（404 / 403）なら `None`
    pub(crate) async fn get_record_as(
        &self,
        collection: &str,
        record_id: &str,
        owner: &str,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let result = traced_cms_call_raw(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_read(
                &self.config,
                record_api::RecordApiReadParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    x_on_behalf_of: Some(owner.to_string()),
                    eval: None,
                    input: None,
                    vars: None,
                },
            ),
        )
        .await;
        match result {
            Ok(record) => Ok(Some(serde_json::to_value(record)?)),
            Err(CmsError::ResponseError(res))
                if res.status == reqwest::StatusCode::NOT_FOUND
                    || res.status == reqwest::StatusCode::FORBIDDEN =>
            {
                Ok(None)
            }
            Err(e) => Err(cms_error(e)),
        }
    }

    /// レコードの `data` を取得する
    pub(crate) async fn get_record_data(
        &self,
        collection: &str,
        record_id: &str,
    ) -> anyhow::Result<serde_json::Value> {
        Ok(self.get_record(collection, record_id).await?["data"].clone())
    }

    /// レコード一覧 (レコード全体の配列) を取得する
    pub(crate) async fn list_records(
        &self,
        collection: &str,
        query: &ListQuery,
    ) -> anyhow::Result<Vec<serde_json::Value>> {
        self.list_records_as(collection, query, None).await
    }

    /// レコード一覧を取得する。`owner` を指定すると `X-On-Behalf-Of` でそのユーザーとして読む
    /// （`read: owner` のコレクションはそのユーザーのレコードだけになる）
    pub(crate) async fn list_records_as(
        &self,
        collection: &str,
        query: &ListQuery,
        owner: Option<&str>,
    ) -> anyhow::Result<Vec<serde_json::Value>> {
        let mut params = list_params(
            self.tenant.clone(),
            self.collection_id(collection).await?,
            query,
        );
        params.x_on_behalf_of = owner.map(str::to_string);
        let records = traced_cms_call(
            "GET",
            "/t/{tenantId}/records/{collectionId}",
            record_api::record_api_list(&self.config, params),
        )
        .await?;
        records
            .into_iter()
            .map(|r| Ok(serde_json::to_value(r)?))
            .collect()
    }

    /// サービスとして、`filters`（`<field>:<op>:<value>`。AND）に合うレコードを `sort` の昇順に `limit` 件取得する
    pub(crate) async fn list_records_where(
        &self,
        collection: &str,
        filters: Vec<String>,
        sort: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<serde_json::Value>> {
        let mut params = list_params(
            self.tenant.clone(),
            self.collection_id(collection).await?,
            &ListQuery {
                sort: Some(sort.to_string()),
                limit: Some(limit),
                ..Default::default()
            },
        );
        params.filter = Some(filters);
        let records = traced_cms_call(
            "GET",
            "/t/{tenantId}/records/{collectionId}",
            record_api::record_api_list(&self.config, params),
        )
        .await?;
        records
            .into_iter()
            .map(|r| Ok(serde_json::to_value(r)?))
            .collect()
    }

    /// レコードを削除する（ファイルは消えないので、先に [`Self::delete_file`] で消す）。無ければ何もしない
    pub(crate) async fn delete_record(
        &self,
        collection: &str,
        record_id: &str,
    ) -> anyhow::Result<()> {
        let result = traced_cms_call_raw(
            "DELETE",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_delete(
                &self.config,
                record_api::RecordApiDeleteParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    x_on_behalf_of: None,
                    if_match: None,
                },
            ),
        )
        .await;
        ok_if_missing(result)
    }

    /// レコードのフィールドに保存したファイルを削除する。レコードが無ければ何もしない
    /// （CMS はファイルが無くてもフィールドを消して成功する）
    pub(crate) async fn delete_file(
        &self,
        collection: &str,
        record_id: &str,
        field: &str,
    ) -> anyhow::Result<()> {
        let result = traced_cms_call_raw(
            "DELETE",
            "/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
            record_api::record_api_delete_image(
                &self.config,
                record_api::RecordApiDeleteImageParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    field_name: field.to_string(),
                    x_on_behalf_of: None,
                },
            ),
        )
        .await;
        ok_if_missing(result)
    }

    /// `owner` の秘密情報 `name` の値を `X-On-Behalf-Of` で取り出す。設定が無ければ（404）`None`。
    /// 値はエラー・span に入れない（失敗は状態コードだけ）
    pub(crate) async fn secret_value_as(
        &self,
        owner: &str,
        name: &str,
    ) -> anyhow::Result<Option<ApiKey>> {
        let result = traced_cms_call_raw(
            "GET",
            "/t/{tenantId}/me/secrets/{name}/value",
            secrets_api::secrets_api_value(
                &self.config,
                secrets_api::SecretsApiValueParams {
                    tenant_id: self.tenant.clone(),
                    name: name.to_string(),
                    x_on_behalf_of: Some(owner.to_string()),
                },
            ),
        )
        .await;
        match result {
            Ok(secret) => Ok(Some(ApiKey::new(secret.value))),
            Err(CmsError::ResponseError(res)) if res.status == reqwest::StatusCode::NOT_FOUND => {
                Ok(None)
            }
            Err(CmsError::ResponseError(res)) => {
                anyhow::bail!("CMS returned {} for secret '{name}'", res.status)
            }
            // 応答の本文を含みうる（JSON の解析エラーなど）ので、種類だけにする
            Err(_) => anyhow::bail!("Failed to fetch secret '{name}' from CMS"),
        }
    }

    /// コレクションを作成し、既にあればスキーマ・access を合わせる。ID を返す
    pub(crate) async fn ensure_collection(
        &self,
        name: &str,
        schema: serde_json::Value,
        access: serde_json::Value,
    ) -> anyhow::Result<String> {
        let existing = self
            .list_collections()
            .await?
            .into_iter()
            .find(|c| c.name == name);
        let typed_access: models::CollectionAccess =
            serde_json::from_value(access.clone()).context("invalid collection access")?;
        let collection = match existing {
            Some(c) if collection_needs_update(&c, &schema, &access) => {
                tracing::info!("updating collection '{name}'");
                traced_cms_call(
                    "PUT",
                    "/t/{tenantId}/collections/{collectionId}",
                    collections_api::collection_api_update(
                        &self.config,
                        collections_api::CollectionApiUpdateParams {
                            tenant_id: self.tenant.clone(),
                            collection_id: collection_key(&c.id),
                            update_collection: models::UpdateCollection {
                                name: name.to_string(),
                                schema: Some(schema),
                                access: Some(typed_access),
                            },
                            x_on_behalf_of: None,
                        },
                    ),
                )
                .await
                .with_context(|| format!("Failed to update collection '{name}'"))?
            }
            Some(c) => c,
            None => {
                tracing::info!("creating collection '{name}'");
                traced_cms_call(
                    "POST",
                    "/t/{tenantId}/collections",
                    collections_api::collection_api_create(
                        &self.config,
                        collections_api::CollectionApiCreateParams {
                            tenant_id: self.tenant.clone(),
                            create_or_update_collection: models::CreateOrUpdateCollection {
                                name: name.to_string(),
                                schema,
                                access: Some(typed_access),
                            },
                            x_on_behalf_of: None,
                        },
                    ),
                )
                .await
                .with_context(|| format!("Failed to create collection '{name}'"))?
            }
        };
        let id = collection_key(&collection.id);
        self.collection_ids
            .lock()
            .await
            .insert(name.to_string(), id.clone());
        Ok(id)
    }

    /// レコードを作成し、ID を返す。`owner` を指定すると `X-On-Behalf-Of` でそのユーザーの所有として作成する
    pub(crate) async fn create_record_as(
        &self,
        collection: &str,
        data: serde_json::Value,
        owner: Option<&str>,
    ) -> anyhow::Result<String> {
        let record = traced_cms_call(
            "POST",
            "/t/{tenantId}/records/{collectionId}",
            record_api::record_api_create(
                &self.config,
                record_api::RecordApiCreateParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    create_or_update_record: models::CreateOrUpdateRecord::new(data),
                    x_on_behalf_of: owner.map(str::to_string),
                },
            ),
        )
        .await?;
        Ok(record.id)
    }

    /// Node.js のコードを CMS (Dify Sandbox) で実行する
    pub(crate) async fn execute_script(&self, code: &str) -> anyhow::Result<ScriptOutput> {
        let res = traced_cms_call(
            "POST",
            "/t/{tenantId}/scripts",
            script_api::script_api_execute(
                &self.config,
                script_api::ScriptApiExecuteParams {
                    tenant_id: self.tenant.clone(),
                    execute_script_request: models::ExecuteScriptRequest::new(
                        models::execute_script_request::Language::Nodejs,
                        code.to_string(),
                    ),
                    x_on_behalf_of: None,
                },
            ),
        )
        .await?;
        Ok(ScriptOutput {
            stdout: res.data.stdout,
            error: res.data.error,
        })
    }

    /// レコードの `data` を置き換える
    pub(crate) async fn update_record_data(
        &self,
        collection: &str,
        record_id: &str,
        data: serde_json::Value,
    ) -> anyhow::Result<()> {
        traced_cms_call(
            "PUT",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_update(
                &self.config,
                record_api::RecordApiUpdateParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    create_or_update_record: models::CreateOrUpdateRecord::new(data),
                    x_on_behalf_of: None,
                    if_match: None,
                },
            ),
        )
        .await?;
        Ok(())
    }

    /// 読んだときの `version` のままなら `data` を置き換え（`If-Match`）、新しい `version` を返す。
    /// 間に別の書き込みが入っていた（412）なら `None`
    pub(crate) async fn update_record_data_if(
        &self,
        collection: &str,
        record_id: &str,
        data: serde_json::Value,
        version: i64,
    ) -> anyhow::Result<Option<i64>> {
        let result = traced_cms_call_raw(
            "PUT",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_update(
                &self.config,
                record_api::RecordApiUpdateParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    create_or_update_record: models::CreateOrUpdateRecord::new(data),
                    x_on_behalf_of: None,
                    if_match: Some(version.to_string()),
                },
            ),
        )
        .await;
        match result {
            Ok(record) => Ok(Some(record.version)),
            Err(CmsError::ResponseError(res))
                if res.status == reqwest::StatusCode::PRECONDITION_FAILED =>
            {
                Ok(None)
            }
            Err(e) => Err(cms_error(e)),
        }
    }

    /// レコードのフィールドに保存したファイル（`/records/{c}/{r}/images/{field}`）の中身を取得する。
    /// `max_size` バイトより大きければデコードせずにエラーにする
    pub(crate) async fn get_file(
        &self,
        collection: &str,
        record_id: &str,
        field: &str,
        max_size: usize,
    ) -> anyhow::Result<FileContent> {
        let res = traced_cms_call(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
            record_api::record_api_get_image(
                &self.config,
                record_api::RecordApiGetImageParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    field_name: field.to_string(),
                    x_on_behalf_of: None,
                },
            ),
        )
        .await?;
        decode_file(res, max_size)
    }

    /// ファイルをレコードのフィールドに保存し、取得用の URL（CMS からの相対パス）を返す。
    /// CMS がオブジェクトストレージに置いていれば署名付き URL へ直接 PUT し（Base64 にしない）、
    /// できない CMS（ローカル保存は 501、`upload-url` の無い版は 404/405）なら Base64 で送る
    pub(crate) async fn upload_file(
        &self,
        collection: &str,
        record_id: &str,
        field: &str,
        data: &[u8],
        content_type: &str,
    ) -> anyhow::Result<String> {
        if let Some(url) = self
            .upload_file_direct(collection, record_id, field, data, content_type)
            .await?
        {
            return Ok(url);
        }
        self.upload_file_base64(collection, record_id, field, data, content_type)
            .await
    }

    /// 署名付き URL への直接アップロード（CMS の `upload-url` → PUT → `complete`）。CMS ができなければ `None`
    async fn upload_file_direct(
        &self,
        collection: &str,
        record_id: &str,
        field: &str,
        data: &[u8],
        content_type: &str,
    ) -> anyhow::Result<Option<String>> {
        let collection_id = self.collection_id(collection).await?;
        let requested = traced_cms_call_raw(
            "POST",
            "/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}/upload-url",
            record_api::record_api_create_image_upload_url(
                &self.config,
                record_api::RecordApiCreateImageUploadUrlParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: collection_id.clone(),
                    record_id: record_id.to_string(),
                    field_name: field.to_string(),
                    image_upload_url_request: models::ImageUploadUrlRequest {
                        content_type: serde_json::from_value(serde_json::json!(content_type))
                            .with_context(|| {
                                format!("CMS does not accept content type '{content_type}'")
                            })?,
                        size: data.len() as i64,
                    },
                    x_on_behalf_of: None,
                },
            ),
        )
        .await;
        let upload = match requested {
            Ok(upload) => upload,
            Err(CmsError::ResponseError(res)) if direct_upload_unsupported(res.status) => {
                return Ok(None);
            }
            Err(e) => return Err(cms_error(e)),
        };
        // 署名付き URL はそれ自体が鍵なので、ログにも span にも出さない
        let put = self
            .config
            .client
            .put(&upload.url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(data.to_vec())
            .send()
            .await
            .context("failed to upload the file to the object storage")?;
        anyhow::ensure!(
            put.status().is_success(),
            "the object storage refused the upload: {}",
            put.status()
        );
        let done = traced_cms_call(
            "POST",
            "/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}/complete",
            record_api::record_api_complete_image_upload(
                &self.config,
                record_api::RecordApiCompleteImageUploadParams {
                    tenant_id: self.tenant.clone(),
                    collection_id,
                    record_id: record_id.to_string(),
                    field_name: field.to_string(),
                    complete_image_upload_request: models::CompleteImageUploadRequest {
                        content_type: serde_json::from_value(serde_json::json!(content_type))?,
                    },
                    x_on_behalf_of: None,
                },
            ),
        )
        .await?;
        Ok(Some(done.url))
    }

    /// Base64 の JSON でのアップロード（`POST .../images/{field}`）
    async fn upload_file_base64(
        &self,
        collection: &str,
        record_id: &str,
        field: &str,
        data: &[u8],
        content_type: &str,
    ) -> anyhow::Result<String> {
        let content_type = serde_json::from_value(serde_json::json!(content_type))
            .with_context(|| format!("CMS does not accept content type '{content_type}'"))?;
        let res = traced_cms_call(
            "POST",
            "/t/{tenantId}/records/{collectionId}/{recordId}/images/{fieldName}",
            record_api::record_api_upload_image(
                &self.config,
                record_api::RecordApiUploadImageParams {
                    tenant_id: self.tenant.clone(),
                    collection_id: self.collection_id(collection).await?,
                    record_id: record_id.to_string(),
                    field_name: field.to_string(),
                    upload_image_request: models::UploadImageRequest {
                        data: BASE64.encode(data),
                        content_type,
                        filename: None,
                    },
                    x_on_behalf_of: None,
                },
            ),
        )
        .await?;
        Ok(res.url)
    }
}

/// CMS の呼び出し 1 回を span（`cms.request`）で包み、エラーを [`cms_error`] にする
pub(crate) async fn traced_cms_call<T, E: Debug>(
    method: &'static str,
    route: &'static str,
    call: impl std::future::Future<Output = Result<T, CmsError<E>>>,
) -> anyhow::Result<T> {
    traced_cms_call_raw(method, route, call)
        .await
        .map_err(cms_error)
}

/// CMS の呼び出し 1 回を span（`cms.request`）で包む。
/// span にはメソッド・パスのテンプレート（ID を埋める前の形）・失敗したときの状態コードを入れる。
/// 生成クライアントは成功時の状態コードを返さないので、成功時は status を OK にするだけ
pub(crate) async fn traced_cms_call_raw<T, E>(
    method: &'static str,
    route: &'static str,
    call: impl std::future::Future<Output = Result<T, CmsError<E>>>,
) -> Result<T, CmsError<E>> {
    let span = tracing::info_span!(
        "cms.request",
        otel.name = format!("{method} {route}"),
        otel.kind = "client",
        http.request.method = method,
        url.template = route,
        http.response.status_code = tracing::field::Empty,
        otel.status_code = tracing::field::Empty,
        otel.status_message = tracing::field::Empty,
    );
    let result = call.instrument(span.clone()).await;
    match &result {
        Ok(_) => {
            span.record("otel.status_code", "OK");
        }
        Err(e) => {
            if let CmsError::ResponseError(res) = e {
                span.record("http.response.status_code", res.status.as_u16());
            }
            // ResponseError は状態コードだけ（本文は入れない）
            crate::trace_context::record_error(&span, &e.to_string());
        }
    }
    result
}

/// 消す操作で、もう無い（404）なら成功とする（途中で失敗した掃除をやり直せるように）
fn ok_if_missing<E: Debug>(result: Result<(), CmsError<E>>) -> anyhow::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(CmsError::ResponseError(res)) if res.status == reqwest::StatusCode::NOT_FOUND => Ok(()),
        Err(e) => Err(cms_error(e)),
    }
}

/// 直接アップロードができない CMS の応答か（ローカル保存は 501、`upload-url` の無い版は 404/405）
fn direct_upload_unsupported(status: reqwest::StatusCode) -> bool {
    matches!(
        status,
        reqwest::StatusCode::NOT_IMPLEMENTED
            | reqwest::StatusCode::NOT_FOUND
            | reqwest::StatusCode::METHOD_NOT_ALLOWED
    )
}

/// 生成クライアントのエラーを、CMS の状態コードと本文が分かる anyhow のエラーにする
pub(crate) fn cms_error<T: Debug>(e: CmsError<T>) -> anyhow::Error {
    match e {
        CmsError::ResponseError(res) => {
            anyhow::anyhow!("CMS returned {}: {}", res.status, res.content)
        }
        other => anyhow::Error::msg(other.to_string()).context("CMS request failed"),
    }
}

/// `GET .../images/{field}` の応答（`GetImageResponse`。Base64 の JSON）からファイルの中身を取り出す
fn decode_file(file: models::GetImageResponse, max_size: usize) -> anyhow::Result<FileContent> {
    // Base64 は 3 バイトを 4 文字にする
    if usize::try_from(file.size).map_or(true, |size| size > max_size)
        || file.data.len() > max_size.div_ceil(3) * 4
    {
        anyhow::bail!(
            "file from CMS is too large ({} bytes; limit {max_size} bytes)",
            file.size
        );
    }
    let bytes = BASE64
        .decode(file.data)
        .context("file from CMS is not valid Base64")?;
    Ok(FileContent {
        bytes,
        content_type: file.content_type,
    })
}

fn list_params(
    tenant_id: String,
    collection_id: String,
    query: &ListQuery,
) -> record_api::RecordApiListParams {
    record_api::RecordApiListParams {
        tenant_id,
        collection_id,
        x_on_behalf_of: None,
        filter: query.filter.clone().map(|f| vec![f]),
        sort: query.sort.clone(),
        order: query.order_desc.then(|| "desc".to_string()),
        limit: query.limit.map(|l| l as i32),
        offset: None,
        eval: None,
        input: None,
        vars: None,
    }
}

/// コレクションの ID（`collection:` 接頭辞なし）
fn collection_key(id: &str) -> String {
    id.strip_prefix("collection:").unwrap_or(id).to_string()
}

/// 既存コレクションのスキーマ・access が望む値と違うか
fn collection_needs_update(
    current: &models::Collection,
    schema: &serde_json::Value,
    access: &serde_json::Value,
) -> bool {
    let current_access = current
        .access
        .as_ref()
        .and_then(|a| serde_json::to_value(a).ok())
        .unwrap_or(serde_json::Value::Null);
    &current.schema != schema || &current_access != access
}

fn parse_collection_ids(collections: &[models::Collection]) -> HashMap<String, String> {
    collections
        .iter()
        .map(|c| (c.name.clone(), collection_key(&c.id)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn collection(id: &str, name: &str, schema: serde_json::Value) -> models::Collection {
        models::Collection::new(id.to_string(), name.to_string(), schema, String::new())
    }

    #[test]
    fn new_trims_trailing_slash_of_base_url() {
        // 生成クライアントは `{base_path}/t/{tenantId}/...` を組み立てる
        let cms = CmsClient::new("http://cms:3002/".to_string(), "socia".to_string(), None);
        assert_eq!(cms.config.base_path, "http://cms:3002");
        assert_eq!(cms.tenant, "socia");
    }

    #[test]
    fn new_sends_api_key_as_is() {
        let cms = CmsClient::new(
            "http://cms".to_string(),
            "botcast".to_string(),
            Some("bck_x".to_string()),
        );
        let key = cms.config.api_key.unwrap();
        assert_eq!((key.prefix, key.key.as_str()), (None, "bck_x"));
    }

    #[test]
    fn list_query_to_params() {
        let q = ListQuery {
            filter: Some("podcast_id:eq:p1".to_string()),
            sort: Some("created_at".to_string()),
            order_desc: true,
            limit: Some(1),
        };
        let p = list_params("botcast".to_string(), "c1".to_string(), &q);
        assert_eq!(p.filter, Some(vec!["podcast_id:eq:p1".to_string()]));
        assert_eq!(p.sort.as_deref(), Some("created_at"));
        assert_eq!(p.order.as_deref(), Some("desc"));
        assert_eq!(p.limit, Some(1));
        let empty = list_params(
            "botcast".to_string(),
            "c1".to_string(),
            &ListQuery::default(),
        );
        assert_eq!(
            (empty.filter, empty.sort, empty.order, empty.limit),
            (None, None, None, None)
        );
    }

    #[test]
    fn parse_collection_ids_strips_prefix() {
        let ids = parse_collection_ids(&[
            collection("collection:abc", "episodes", json!({})),
            collection("def", "podcasts", json!({})),
        ]);
        assert_eq!(ids.get("episodes").map(String::as_str), Some("abc"));
        assert_eq!(ids.get("podcasts").map(String::as_str), Some("def"));
    }

    #[test]
    fn collection_needs_update_when_schema_or_access_differs() {
        let schema = json!({ "type": "object" });
        let access = json!({ "read": "public", "write": "owner" });
        let mut same = collection("c", "p", schema.clone());
        same.access = Some(serde_json::from_value(access.clone()).unwrap());
        assert!(!collection_needs_update(&same, &schema, &access));
        let mut other_schema = collection("c", "p", json!({ "type": "string" }));
        other_schema.access = same.access.clone();
        assert!(collection_needs_update(&other_schema, &schema, &access));
        let no_access = collection("c", "p", schema.clone());
        assert!(collection_needs_update(&no_access, &schema, &access));
    }

    fn file_response(data: &str, size: i64) -> models::GetImageResponse {
        models::GetImageResponse::new(data.to_string(), "audio/wav".to_string(), size)
    }

    #[test]
    fn decode_file_reads_base64_body() {
        let file = decode_file(file_response(&BASE64.encode(b"RIFF"), 4), 4).unwrap();
        assert_eq!(
            (file.bytes.as_slice(), file.content_type.as_str()),
            (&b"RIFF"[..], "audio/wav")
        );
        assert!(decode_file(file_response("!!", 1), 4).is_err());
    }

    #[test]
    fn get_image_response_parses_the_cms_json_body() {
        // CMS は `application/json` で `{ data, content_type, size }` を返す（生成クライアントはこれを型に読む）
        let res: models::GetImageResponse = serde_json::from_value(json!({
            "data": BASE64.encode(b"RIFF"),
            "content_type": "audio/wav",
            "size": 4
        }))
        .unwrap();
        let file = decode_file(res, 4).unwrap();
        assert_eq!(file.bytes, b"RIFF");
        assert!(
            serde_json::from_value::<models::GetImageResponse>(json!({ "url": "/x" })).is_err()
        );
    }

    #[test]
    fn decode_file_rejects_files_over_the_limit_before_decoding() {
        // 申告の size が上限を超える
        let err = decode_file(file_response(&BASE64.encode(b"RIFF"), 5), 4)
            .unwrap_err()
            .to_string();
        assert!(err.contains("too large"), "{err}");
        // size を偽っても Base64 の長さで弾く
        assert!(
            decode_file(file_response(&BASE64.encode(b"RIFFRIFF"), 1), 4)
                .unwrap_err()
                .to_string()
                .contains("too large")
        );
        assert!(decode_file(file_response("", -1), 4).is_err());
    }

    #[test]
    fn upload_content_types_used_by_the_worker_are_accepted() {
        for ct in ["audio/mpeg", "text/plain"] {
            serde_json::from_value::<models::upload_image_request::ContentType>(json!(ct)).unwrap();
            serde_json::from_value::<models::image_upload_url_request::ContentType>(json!(ct))
                .unwrap();
            serde_json::from_value::<models::complete_image_upload_request::ContentType>(json!(ct))
                .unwrap();
        }
    }

    /// CMS と同じ形の応答（`application/json` の `{ data, content_type, size }`）を返す HTTP サーバーに、
    /// 生成クライアントを通して `get_file` を送る（以前の CMS は `*/*` で返し、生成クライアントが読めなかった）
    #[tokio::test]
    async fn get_file_reads_the_json_response_through_the_generated_client() {
        use axum::{extract::Path, routing::get, Json, Router};

        async fn get_image(
            Path((tenant, collection, record, field)): Path<(String, String, String, String)>,
        ) -> Json<serde_json::Value> {
            assert_eq!(
                [tenant, collection, record, field],
                ["botcast", "c_voices", "v1", "ref_audio"]
            );
            Json(json!({
                "data": BASE64.encode(b"RIFF"),
                "content_type": "audio/wav",
                "size": 4
            }))
        }
        let router = Router::new().route(
            "/t/:tenant/records/:collection/:record/images/:field",
            get(get_image),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let cms = CmsClient::new(format!("http://{addr}"), "botcast".to_string(), None);
        cms.collection_ids
            .lock()
            .await
            .insert("voices".to_string(), "c_voices".to_string());
        let file = cms
            .get_file("voices", "v1", "ref_audio", 1024)
            .await
            .unwrap();
        assert_eq!(
            (file.bytes.as_slice(), file.content_type.as_str()),
            (&b"RIFF"[..], "audio/wav")
        );
        let err = cms
            .get_file("voices", "v1", "ref_audio", 3)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
    }

    /// 直接アップロード: CMS が出した署名付き URL へ PUT し（CMS のキーは付けない）、`complete` で確定する。
    /// CMS が直接アップロードできない（501 / 404）ときは Base64 の `POST .../images/{field}` に戻る
    #[tokio::test]
    async fn upload_file_puts_to_the_signed_url_or_falls_back_to_base64() {
        use axum::{
            extract::{Path, State},
            http::{HeaderMap, StatusCode},
            routing::{post, put},
            Json, Router,
        };
        use std::sync::{Arc, Mutex};

        #[derive(Default)]
        struct Seen {
            put: Option<(Vec<u8>, String, bool)>,
            completed: Option<String>,
            base64: Option<String>,
        }
        type S = (Arc<Mutex<Seen>>, String, StatusCode);

        async fn upload_url(
            State((_, base, status)): State<S>,
            Path((_, _, _, field)): Path<(String, String, String, String)>,
            Json(body): Json<serde_json::Value>,
        ) -> Result<Json<serde_json::Value>, StatusCode> {
            if status != StatusCode::OK {
                return Err(status);
            }
            assert_eq!(body, json!({ "content_type": "audio/mpeg", "size": 3 }));
            Ok(Json(json!({
                "url": format!("{base}/bucket/{field}.mp3?X-Amz-Signature=x"),
                "expires_at": "2026-12-12T00:00:00Z"
            })))
        }
        async fn bucket(
            State((seen, _, _)): State<S>,
            headers: HeaderMap,
            body: axum::body::Bytes,
        ) -> StatusCode {
            seen.lock().unwrap().put = Some((
                body.to_vec(),
                headers["content-type"].to_str().unwrap().to_string(),
                headers.contains_key("x-api-key"),
            ));
            StatusCode::OK
        }
        async fn complete(
            State((seen, _, _)): State<S>,
            Path((_, c, r, field)): Path<(String, String, String, String)>,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            seen.lock().unwrap().completed = Some(body["content_type"].as_str().unwrap().into());
            Json(json!({
                "pointer": format!("images:/{c}/{r}/{field}"),
                "url": format!("/records/{c}/{r}/images/{field}")
            }))
        }
        async fn base64_upload(
            State((seen, _, _)): State<S>,
            Path((_, c, r, field)): Path<(String, String, String, String)>,
            Json(body): Json<serde_json::Value>,
        ) -> (StatusCode, Json<serde_json::Value>) {
            seen.lock().unwrap().base64 = Some(body["data"].as_str().unwrap().into());
            (
                StatusCode::CREATED,
                Json(json!({
                    "pointer": format!("images:/{c}/{r}/{field}"),
                    "url": format!("/records/{c}/{r}/images/{field}")
                })),
            )
        }

        async fn serve(status: StatusCode) -> (CmsClient, Arc<Mutex<Seen>>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Seen::default()));
            let files = "/t/:tenant/records/:collection/:record/images/:field";
            let router = Router::new()
                .route(&format!("{files}/upload-url"), post(upload_url))
                .route(&format!("{files}/complete"), post(complete))
                .route(files, post(base64_upload))
                .route("/bucket/:key", put(bucket))
                .with_state((seen.clone(), base.clone(), status));
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            let cms = CmsClient::new(base, "botcast".to_string(), Some("key".to_string()));
            cms.collection_ids
                .lock()
                .await
                .insert("episodes".to_string(), "c_ep".to_string());
            (cms, seen)
        }

        // R2 に置く CMS: 署名付き URL へ PUT して complete
        let (cms, seen) = serve(StatusCode::OK).await;
        let url = cms
            .upload_file("episodes", "e1", "audio", b"ID3", "audio/mpeg")
            .await
            .unwrap();
        assert_eq!(url, "/records/c_ep/e1/images/audio");
        {
            let seen = seen.lock().unwrap();
            assert_eq!(
                seen.put,
                Some((b"ID3".to_vec(), "audio/mpeg".to_string(), false))
            );
            assert_eq!(seen.completed.as_deref(), Some("audio/mpeg"));
            assert_eq!(seen.base64, None);
        }

        // ローカル保存の CMS (501) と、upload-url の無い古い CMS (404) は Base64 に戻る
        for status in [StatusCode::NOT_IMPLEMENTED, StatusCode::NOT_FOUND] {
            let (cms, seen) = serve(status).await;
            let url = cms
                .upload_file("episodes", "e1", "audio", b"ID3", "audio/mpeg")
                .await
                .unwrap();
            assert_eq!(url, "/records/c_ep/e1/images/audio");
            {
                let seen = seen.lock().unwrap();
                assert_eq!(seen.base64.as_deref(), Some(BASE64.encode(b"ID3").as_str()));
                assert!(seen.put.is_none() && seen.completed.is_none());
            }
        }
    }

    /// `CMS_URL` / `CMS_TENANT` / `API_KEY` の CMS に、worker が使う操作を一通り送る。
    /// `CMS_TEST_OWNER` (テナントの人間のユーザー `user:xxxx`) があれば `X-On-Behalf-Of` も確かめる
    #[tokio::test]
    #[ignore = "requires a running botcast-cms"]
    async fn operations_against_cms() {
        let cms = CmsClient::from_env();
        crate::usecase::collections::seed(&cms).await.unwrap();

        let owner = std::env::var("CMS_TEST_OWNER").ok();
        let title = format!("t-{}", uuid::Uuid::new_v4());
        let podcast = cms
            .create_record_as(
                "podcasts",
                json!({ "title": title, "icon": "i" }),
                owner.as_deref(),
            )
            .await
            .unwrap();
        if let Some(owner) = &owner {
            assert_eq!(
                cms.get_record("podcasts", &podcast).await.unwrap()["owner_id"],
                *owner
            );
        }
        let episode = cms
            .create_record_as(
                "episodes",
                json!({ "title": "e", "podcast_id": podcast }),
                None,
            )
            .await
            .unwrap();

        let found = cms
            .list_records(
                "episodes",
                &ListQuery {
                    filter: Some(format!("podcast_id:eq:{podcast}")),
                    sort: Some("created_at".to_string()),
                    order_desc: true,
                    limit: Some(1),
                },
            )
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["id"], episode);

        let url = cms
            .upload_file("episodes", &episode, "srt", b"1\n", "text/plain")
            .await
            .unwrap();
        let file = cms
            .get_file("episodes", &episode, "srt", 1024)
            .await
            .unwrap();
        assert_eq!(
            (file.bytes.as_slice(), file.content_type.as_str()),
            (&b"1\n"[..], "text/plain")
        );
        let mut data = cms.get_record_data("episodes", &episode).await.unwrap();
        data["srt_url"] = json!(url);
        cms.update_record_data("episodes", &episode, data)
            .await
            .unwrap();
        assert_eq!(
            cms.get_record_data("episodes", &episode).await.unwrap()["srt_url"],
            url
        );

        let err = cms.get_record("episodes", "missing").await.unwrap_err();
        assert!(err.to_string().contains("404"), "{err}");
    }
}
