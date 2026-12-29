//! HTTP 传输层：统一官方请求头、超时、错误负载解析。
//!
//! 这里只做「发请求 / 收 JSON」的机械工作；登录、秒传、取链的业务语义
//! 分别由 `auth`、`resource`、`media` 解释。

use std::time::Duration;
use std::time::Instant;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use crate::{Config, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HttpMethod {
    Get,
    Post,
}

impl HttpMethod {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

/// 带 PikPak 身份头的同步 HTTP 客户端。
#[derive(Clone)]
pub(crate) struct HttpClient {
    agent: ureq::Agent,
    config: Config,
    device_id: String,
}

impl HttpClient {
    pub(crate) fn new(config: Config, device_id: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(agent),
            config,
            device_id: device_id.to_owned(),
        }
    }

    pub(crate) fn device_id(&self) -> &str {
        &self.device_id
    }

    pub(crate) fn call_json<T: DeserializeOwned>(
        &self,
        method: HttpMethod,
        url: &str,
        body: Option<&Value>,
        access: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<T> {
        let started = Instant::now();
        let action = action_for(method.as_str(), url);
        eprintln!("[mocchi-pikpak] {action}");
        let response = match method {
            HttpMethod::Get => self.authorized(self.agent.get(url), access, captcha).call(),
            HttpMethod::Post => {
                let body = body
                    .ok_or_else(|| Error::InvalidInput("POST 请求缺少 JSON 请求体".to_owned()))?;
                self.authorized(self.agent.post(url), access, captcha)
                    .send_json(body)
            }
        };
        let result = decode_json(response);
        eprintln!(
            "[mocchi-pikpak] {action} → {}（{} ms）",
            match &result {
                Ok(_) => "ok".to_owned(),
                Err(error) => error.to_string(),
            },
            started.elapsed().as_millis()
        );
        result
    }

    pub(crate) fn call_form<T: DeserializeOwned>(
        &self,
        url: &str,
        fields: &[(&str, &str)],
        captcha: Option<&str>,
    ) -> Result<T> {
        let started = Instant::now();
        let action = action_for("POST", url);
        eprintln!("[mocchi-pikpak] {action}");
        let body = form_encode(fields);
        let response = self
            .authorized(self.agent.post(url), None, captcha)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body.as_bytes());
        let result = decode_json(response);
        eprintln!(
            "[mocchi-pikpak] {action} → {}（{} ms）",
            match &result {
                Ok(_) => "ok".to_owned(),
                Err(error) => error.to_string(),
            },
            started.elapsed().as_millis()
        );
        result
    }

    /// 发出请求但忽略成功响应体（部分写接口成功时返回空体）。
    pub(crate) fn call_no_response(
        &self,
        method: HttpMethod,
        url: &str,
        body: Option<&Value>,
        access: Option<&str>,
        captcha: Option<&str>,
    ) -> Result<()> {
        let started = Instant::now();
        let action = action_for(method.as_str(), url);
        eprintln!("[mocchi-pikpak] {action}");
        let response = match method {
            HttpMethod::Get => self.authorized(self.agent.get(url), access, captcha).call(),
            HttpMethod::Post => {
                let body = body
                    .ok_or_else(|| Error::InvalidInput("POST 请求缺少 JSON 请求体".to_owned()))?;
                self.authorized(self.agent.post(url), access, captcha)
                    .send_json(body)
            }
        };
        let mut response = match response {
            Ok(response) => response,
            Err(cause) => {
                let error = Error::Network(network_error_message(&cause));
                eprintln!(
                    "[mocchi-pikpak] {action} → {error}（{} ms）",
                    started.elapsed().as_millis()
                );
                return Err(error);
            }
        };
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            eprintln!(
                "[mocchi-pikpak] {action} → {status}（{} ms）",
                started.elapsed().as_millis()
            );
            return Ok(());
        }
        let text = response.body_mut().read_to_string().unwrap_or_default();
        let error = api_error(status, &text);
        eprintln!(
            "[mocchi-pikpak] {action} → {error}（{} ms）",
            started.elapsed().as_millis()
        );
        Err(error)
    }

    fn authorized<B>(
        &self,
        request: ureq::RequestBuilder<B>,
        access: Option<&str>,
        captcha: Option<&str>,
    ) -> ureq::RequestBuilder<B> {
        let mut request = request
            .header("User-Agent", self.config.user_agent.as_str())
            .header("Accept", "application/json")
            .header("Referer", "https://mypikpak.com/")
            .header("x-client-id", self.config.client_id.as_str())
            .header("x-client-version", self.config.client_version.as_str())
            .header("x-device-id", self.device_id.as_str());
        if let Some(token) = access.filter(|token| !token.trim().is_empty()) {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if let Some(token) = captcha.filter(|token| !token.trim().is_empty()) {
            request = request.header("x-captcha-token", token);
        }
        request
    }
}

/// 官方 action 形状：`METHOD:/path`，不含主机与查询串。
pub(crate) fn action_for(method: &str, url: &str) -> String {
    let path = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.find('/').map(|index| &rest[index..]))
        .unwrap_or(url);
    let path = path.split('?').next().unwrap_or(path);
    format!("{method}:{path}")
}

fn decode_json<T: DeserializeOwned>(
    result: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T> {
    let mut response = result.map_err(|error| Error::Network(network_error_message(&error)))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| Error::Network(network_error_message(&error)))?;
    if !(200..300).contains(&status) {
        return Err(api_error(status, &text));
    }
    if text.trim().is_empty() {
        return Err(Error::ApiChanged("响应体为空".to_owned()));
    }
    serde_json::from_str(&text)
        .map_err(|error| Error::ApiChanged(format!("响应不是预期的 JSON：{error}")))
}

#[derive(Debug, Deserialize)]
struct ApiErrorPayload {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_code: i64,
    #[serde(default)]
    error_description: Option<String>,
}

fn api_error(status: u16, body: &str) -> Error {
    if let Ok(payload) = serde_json::from_str::<ApiErrorPayload>(body) {
        if !payload.error.trim().is_empty() {
            return Error::from_api(
                payload.error_code,
                payload.error.trim(),
                payload.error_description.as_deref().unwrap_or(""),
            );
        }
    }
    match status {
        // 只有 401 代表令牌不认；403 是「这次请求不被允许」。
        401 => Error::Auth {
            reason: "HTTP 401".to_owned(),
        },
        403 => Error::Other(format!("服务器拒绝了这个请求（HTTP {status}）")),
        429 => Error::RateLimited {
            reason: format!("HTTP {status}"),
        },
        _ => Error::Api {
            code: i64::from(status),
            reason: format!("http_{status}"),
            message: truncate(body, 200),
        },
    }
}

fn network_error_message(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "请求超时".to_owned(),
        ureq::Error::HostNotFound => "无法解析服务器地址".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到 PikPak".to_owned(),
        ureq::Error::StatusCode(status) => format!("HTTP {status}"),
        _ => "网络连接失败".to_owned(),
    }
}

/// 完整百分号转义；refresh token 里可能出现 `+`、`/`、`=`。
pub(crate) fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn form_encode(fields: &[(&str, &str)]) -> String {
    let mut pairs = Vec::with_capacity(fields.len());
    for (key, value) in fields {
        pairs.push(format!("{}={}", percent_encode(key), percent_encode(value)));
    }
    pairs.join("&")
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_uses_path_only() {
        assert_eq!(
            action_for("GET", "https://api-drive.mypikpak.com/drive/v1/about"),
            "GET:/drive/v1/about"
        );
        assert_eq!(
            action_for("POST", "https://user.mypikpak.com/v1/auth/token?x=1"),
            "POST:/v1/auth/token"
        );
        assert_eq!(action_for("GET", "/drive/v1/about"), "GET:/drive/v1/about");
    }

    #[test]
    fn api_payload_maps_to_domain_error() {
        let body = r#"{"error":"invalid_grant","error_code":4126,"error_description":"expired"}"#;
        match api_error(400, body) {
            Error::Auth { reason } => assert!(reason.contains("4126")),
            other => panic!("应归为 Auth，实际 {other:?}"),
        }
    }

    #[test]
    fn non_json_error_keeps_status() {
        match api_error(502, "<html>bad gateway</html>") {
            Error::Api { code, reason, .. } => {
                assert_eq!(code, 502);
                assert_eq!(reason, "http_502");
            }
            other => panic!("应归为 Api，实际 {other:?}"),
        }
    }

    #[test]
    fn only_401_means_the_session_is_gone() {
        assert!(matches!(api_error(401, ""), Error::Auth { .. }));
        match api_error(403, "<html>forbidden</html>") {
            Error::Other(text) => {
                assert!(text.contains("HTTP 403"), "{text}");
                assert!(!text.contains("<html>"), "不要把网关 HTML 塞进界面");
            }
            other => panic!("403 应归为普通失败，实际 {other:?}"),
        }
    }

    #[test]
    fn form_encoding_reserves_token_characters() {
        let expected = format!("refresh_token=a{}2Bb{}2Fc{}3D", '%', '%', '%');
        assert_eq!(form_encode(&[("refresh_token", "a+b/c=")]), expected);
    }
}
