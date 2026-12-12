use super::auth::{bearer_token, CallerResolver};
use super::AppState;
use crate::{
    error::Error,
    trace_context,
    usecase::{
        job_queue::{new_job, JobInbox, JobInfo},
        voice_preview::{PreviewError, PreviewRequest, VoicePreviewer},
    },
};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::sync::Arc;
use tracing::instrument;

/// 呼び出し元のジョブを新しい順に返す（`GET /jobs`）。CMS の `jobs` を呼び出し元として読む
#[instrument(skip(state, headers))]
async fn list_jobs(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    handle_list_jobs(&state.verifier, state.provider.cms.as_ref(), &headers).await
}

/// web から引数（`Args`・`previewVoice`）を受け取り、呼び出し元のジョブを CMS の `jobs` に作る（`POST /jobs`）。
///
/// botcast-cms の JWT（`Authorization: Bearer`）で CMS の `GET /users/me` を引いて呼び出し元を調べ、
/// その人の持ち物としてジョブを作る。実行は [`crate::usecase::job_queue::JobRunner`] が CMS から取って行い、
/// 対象の持ち主がジョブの持ち主と同じかはそこで確かめる
#[instrument(skip(state, headers, body))]
async fn create_job(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle_create_job(
        &state.verifier,
        state.provider.cms.as_ref(),
        &headers,
        &body,
    )
    .await
}

/// トークンから呼び出し元を調べる。だめならそのまま返すレスポンス
async fn caller_of(callers: &dyn CallerResolver, headers: &HeaderMap) -> Result<String, Response> {
    let Some(token) = bearer_token(headers) else {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    };
    match callers.current_user(token).await {
        Ok(Some(caller)) => Ok(caller),
        Ok(None) => Err(StatusCode::UNAUTHORIZED.into_response()),
        Err(e) => Err((StatusCode::BAD_GATEWAY, format!("{e:#}")).into_response()),
    }
}

/// [`create_job`] の本体（テストでフェイクを差し込めるようにする）
pub(crate) async fn handle_create_job(
    callers: &dyn CallerResolver,
    inbox: &dyn JobInbox,
    headers: &HeaderMap,
    body: &[u8],
) -> Response {
    let caller = match caller_of(callers, headers).await {
        Ok(caller) => caller,
        Err(res) => return res,
    };
    let args: serde_json::Value = match serde_json::from_slice(body) {
        Ok(args) => args,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    let traceparent = trace_context::traceparent(&tracing::Span::current());
    let data = match new_job(&args, traceparent) {
        Ok(data) => data,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    tracing::Span::current().record("job.kind", data.kind());
    match inbox.enqueue(&caller, &data).await {
        Ok(id) => Json(json!({ "status": "enqueued", "id": id })).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, format!("{e:#}")).into_response(),
    }
}

/// [`list_jobs`] の本体
pub(crate) async fn handle_list_jobs(
    callers: &dyn CallerResolver,
    inbox: &dyn JobInbox,
    headers: &HeaderMap,
) -> Response {
    let caller = match caller_of(callers, headers).await {
        Ok(caller) => caller,
        Err(res) => return res,
    };
    match inbox.jobs_of(&caller).await {
        Ok(jobs) => Json(jobs.iter().map(JobInfo::from).collect::<Vec<_>>()).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, format!("{e:#}")).into_response(),
    }
}

/// 声の試聴を作る（`POST /voices/{voice_id}/previews`）。
///
/// `POST /jobs` と同じく botcast-cms の JWT（`Authorization: Bearer`）を CMS に問い合わせて検証し、
/// 呼べるのは声の持ち主だけ。音声は Base64 で返し、保存しない。
#[instrument(skip(state, headers, body))]
async fn create_voice_previews(
    State(state): State<Arc<AppState>>,
    Path(voice_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let provider = &state.provider;
    let previewer = VoicePreviewer {
        store: provider.cms.as_ref(),
        tts: &provider.tts,
        engines: &provider.engines,
        namespace: &provider.tenant,
        ref_audios: &state.ref_audios,
    };
    handle_voice_previews(&state.verifier, &previewer, &headers, &voice_id, &body).await
}

/// [`create_voice_previews`] の本体（テストでフェイクを差し込めるようにする）
pub(crate) async fn handle_voice_previews(
    callers: &dyn CallerResolver,
    previewer: &VoicePreviewer<'_>,
    headers: &HeaderMap,
    voice_id: &str,
    body: &[u8],
) -> Response {
    let Some(token) = bearer_token(headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let caller = match callers.current_user(token).await {
        Ok(Some(caller)) => caller,
        Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
        Err(e) => return (StatusCode::BAD_GATEWAY, format!("{e:#}")).into_response(),
    };
    // body は省略できる（既定の本文・テイク数）
    let req: PreviewRequest = if body.iter().all(u8::is_ascii_whitespace) {
        PreviewRequest::default()
    } else {
        match serde_json::from_slice(body) {
            Ok(req) => req,
            Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
        }
    };
    match previewer.generate(&caller, voice_id, &req).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => {
            let status = match &e {
                PreviewError::BadRequest(_) => StatusCode::BAD_REQUEST,
                PreviewError::NotFound => StatusCode::NOT_FOUND,
                PreviewError::Forbidden => StatusCode::FORBIDDEN,
                PreviewError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
                PreviewError::Timeout => StatusCode::GATEWAY_TIMEOUT,
                PreviewError::Other(_) => StatusCode::BAD_GATEWAY,
            };
            let message = match &e {
                PreviewError::Other(e) => format!("{e:#}"),
                e => e.to_string(),
            };
            (status, Json(json!({ "error": message }))).into_response()
        }
    }
}

async fn version() -> Result<impl IntoResponse, Error> {
    let worker_version = env!("CARGO_PKG_VERSION");
    Ok(Json(json!({
        "worker": worker_version,
    })))
}

pub(crate) fn routers() -> Router<Arc<AppState>> {
    Router::new()
        .route("/version", get(version))
        .route("/jobs", get(list_jobs).post(create_job))
        .route("/voices/:voice_id/previews", post(create_voice_previews))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usecase::voice_preview::{test_support::*, DEFAULT_PREVIEW_TAKES};
    use axum::http::{header::AUTHORIZATION, HeaderValue};

    /// トークン `good` は [`OWNER`]、`other` は別のユーザー、それ以外は無効
    struct FakeCallers;

    #[async_trait::async_trait]
    impl CallerResolver for FakeCallers {
        async fn current_user(&self, token: &str) -> anyhow::Result<Option<String>> {
            Ok(match token {
                "good" => Some(OWNER.to_string()),
                "other" => Some("user:other".to_string()),
                _ => None,
            })
        }
    }

    fn headers(token: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(token) = token {
            h.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
            );
        }
        h
    }

    async fn call(
        token: Option<&str>,
        voice_id: &str,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        let fixture = Fixture::new();
        let res = handle_voice_previews(
            &FakeCallers,
            &fixture.previewer(),
            &headers(token),
            voice_id,
            body.as_bytes(),
        )
        .await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    #[tokio::test]
    async fn previews_require_a_valid_token() {
        assert_eq!(call(None, "v1", "").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            call(Some("bad"), "v1", "").await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn previews_are_only_for_the_owner() {
        // 他人の声は CMS が見せない
        assert_eq!(call(Some("other"), "v1", "").await.0, StatusCode::NOT_FOUND);
        let (status, body) = call(Some("good"), "v1", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["takes"].as_array().unwrap().len(),
            DEFAULT_PREVIEW_TAKES as usize
        );
        assert!(body["takes"][0]["seed"].is_i64());
        assert_eq!(body["takes"][0]["contentType"], "audio/wav");
        assert!(body["takes"][0]["audioBase64"].is_string());
    }

    #[tokio::test]
    async fn previews_validate_the_body() {
        assert_eq!(
            call(Some("good"), "v1", r#"{"count": 0}"#).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(Some("good"), "v1", r#"{"count": 5}"#).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(Some("good"), "v1", r#"{"unknown": 1}"#).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(Some("good"), "v1", "not json").await.0,
            StatusCode::BAD_REQUEST
        );
        let (status, body) = call(Some("good"), "v1", r#"{"text": "やあ。", "count": 2}"#).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["text"], "やあ。");
        assert_eq!(body["takes"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn previews_report_unconfigured_engine() {
        let (status, body) = call(Some("good"), "v3", "").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("not configured"));
    }

    use crate::usecase::job_queue::JobData;

    /// 作ったジョブを覚えておき、`jobs_of` で持ち主のものだけを返す
    #[derive(Default)]
    struct FakeInbox {
        jobs: std::sync::Mutex<Vec<(String, JobData)>>,
    }

    #[async_trait::async_trait]
    impl JobInbox for FakeInbox {
        async fn enqueue(&self, owner: &str, data: &JobData) -> anyhow::Result<String> {
            let mut jobs = self.jobs.lock().unwrap();
            jobs.push((owner.to_string(), data.clone()));
            Ok(format!("job{}", jobs.len()))
        }
        async fn jobs_of(
            &self,
            owner: &str,
        ) -> anyhow::Result<Vec<crate::usecase::job_queue::JobRecord>> {
            Ok(self
                .jobs
                .lock()
                .unwrap()
                .iter()
                .enumerate()
                .filter(|(_, (o, _))| o == owner)
                .map(|(i, (o, data))| crate::usecase::job_queue::JobRecord {
                    id: format!("job{}", i + 1),
                    owner_id: Some(o.clone()),
                    version: 1,
                    created_at: None,
                    data: data.clone(),
                })
                .collect())
        }
    }

    async fn json_of(res: Response) -> (StatusCode, serde_json::Value) {
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    #[tokio::test]
    async fn jobs_require_a_valid_token() {
        let inbox = FakeInbox::default();
        let body = br#"{"type":"generateAudio","episodeId":"e1"}"#;
        for token in [None, Some("bad")] {
            let res = handle_create_job(&FakeCallers, &inbox, &headers(token), body).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            let res = handle_list_jobs(&FakeCallers, &inbox, &headers(token)).await;
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }
        assert!(inbox.jobs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn create_job_enqueues_as_the_caller() {
        let inbox = FakeInbox::default();
        let (status, body) = json_of(
            handle_create_job(
                &FakeCallers,
                &inbox,
                &headers(Some("good")),
                br#"{"type":"generateScript","episodeId":"e1","prompt":"p"}"#,
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "enqueued");
        assert_eq!(body["id"], "job1");
        let jobs = inbox.jobs.lock().unwrap();
        assert_eq!(jobs[0].0, OWNER);
        assert_eq!(jobs[0].1.args["type"], "generateScript");
        assert_eq!(
            jobs[0].1.status,
            crate::usecase::job_queue::JobStatus::Queued
        );
    }

    #[tokio::test]
    async fn create_job_rejects_unknown_args() {
        let inbox = FakeInbox::default();
        let res = handle_create_job(
            &FakeCallers,
            &inbox,
            &headers(Some("good")),
            br#"{"type":"dropTables"}"#,
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(inbox.jobs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn create_job_puts_previews_on_the_interactive_queue() {
        let inbox = FakeInbox::default();
        let res = handle_create_job(
            &FakeCallers,
            &inbox,
            &headers(Some("good")),
            br#"{"type":"previewVoice","voiceId":"v1","count":2}"#,
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let jobs = inbox.jobs.lock().unwrap();
        assert_eq!(
            jobs[0].1.queue,
            crate::usecase::job_queue::INTERACTIVE_QUEUE
        );
    }

    #[tokio::test]
    async fn list_jobs_returns_only_the_callers_jobs() {
        let inbox = FakeInbox::default();
        let body = br#"{"type":"generateAudio","episodeId":"e1"}"#;
        handle_create_job(&FakeCallers, &inbox, &headers(Some("good")), body).await;
        handle_create_job(&FakeCallers, &inbox, &headers(Some("other")), body).await;

        let (status, jobs) =
            json_of(handle_list_jobs(&FakeCallers, &inbox, &headers(Some("other"))).await).await;
        assert_eq!(status, StatusCode::OK);
        let jobs = jobs.as_array().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0]["id"], "job2");
        assert_eq!(jobs[0]["name"], "generateAudio");
        assert_eq!(jobs[0]["status"], "queued");
    }
}
