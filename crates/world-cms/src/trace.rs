use cms_client::apis::Error as CmsError;
use tracing::Instrument;

/// CMS の呼び出し 1 回を span（`cms.request`）で包む。span にはメソッド・パスのテンプレート・失敗の状態コードだけを入れる
/// （worker の `traced_cms_call_raw` と同じ形）
pub(crate) async fn traced<T, E>(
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
            span.record("otel.status_code", "ERROR");
        }
    }
    result
}

/// 生成クライアントのエラーを、状態コードと本文が分かる anyhow のエラーにする
pub(crate) fn cms_error<T: std::fmt::Debug>(e: CmsError<T>) -> anyhow::Error {
    match e {
        CmsError::ResponseError(res) => {
            anyhow::anyhow!("CMS returned {}: {}", res.status, res.content)
        }
        other => anyhow::Error::msg(other.to_string()).context("CMS request failed"),
    }
}
