//! 公开 RSS / 种子下载共用的 HTTP 状态处理。

use crate::SourceError;

pub(crate) fn get_text(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
) -> Result<String, SourceError> {
    let mut response = request
        .call()
        .map_err(|error| SourceError::Network(error.to_string()))?;
    check_status(&mut response)?;
    response
        .body_mut()
        .read_to_string()
        .map_err(|error| SourceError::Network(error.to_string()))
}

pub(crate) fn get_bytes(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
) -> Result<Vec<u8>, SourceError> {
    let mut response = request
        .call()
        .map_err(|error| SourceError::Network(error.to_string()))?;
    check_status(&mut response)?;
    response
        .body_mut()
        .read_to_vec()
        .map_err(|error| SourceError::Network(error.to_string()))
}

fn check_status(response: &mut ureq::http::Response<ureq::Body>) -> Result<(), SourceError> {
    let status = response.status().as_u16();
    if status == 429 {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok());
        return Err(SourceError::RateLimited { retry_after });
    }
    if !(200..300).contains(&status) {
        return Err(SourceError::Http { status });
    }
    Ok(())
}
