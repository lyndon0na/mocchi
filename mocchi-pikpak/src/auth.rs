//! 登录与令牌刷新。
//!
//! 流程与 rclone `backend/pikpak`（MIT）的实测行为一致：
//! 1. 申请登录用 captcha token（meta 只带用户名）；
//! 2. `POST /v1/auth/signin` 拿 access + refresh；
//! 3. 被 `captcha_invalid` 拒绝时作废令牌重取一次；
//! 4. 刷新走 `/v1/auth/token` 的 oauth2 表单流程。

use std::fmt;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::captcha::{CaptchaSource, CaptchaToken, ACTION_SIGNIN, ACTION_TOKEN};
use crate::http::{HttpClient, HttpMethod};
use crate::{now_secs, Config, Error, Result};

/// `access_token` 的默认有效期（官方通常给 3600 秒）。
const DEFAULT_EXPIRES_IN: i64 = 3600;
/// 过期前 5 分钟主动刷新。
const REFRESH_MARGIN_SECS: i64 = 300;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix 秒；0 表示未知，不主动刷新。
    pub expires_at: i64,
}

impl TokenPair {
    pub fn is_expired(&self) -> bool {
        self.expires_at > 0 && now_secs() >= self.expires_at
    }

    pub fn needs_refresh(&self, margin_secs: i64) -> bool {
        self.expires_at > 0 && now_secs() + margin_secs >= self.expires_at
    }

    pub(crate) fn should_refresh(&self) -> bool {
        self.needs_refresh(REFRESH_MARGIN_SECS)
    }
}

impl fmt::Debug for TokenPair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenPair")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct LoginOutcome {
    pub tokens: TokenPair,
    pub user_id: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: i64,
    #[serde(default)]
    sub: String,
}

/// 用户名 + 密码登录。
///
/// `manual_captcha` 是用户在官方验证页面完成后粘贴回来的 token；给出时
/// 不再申请新的 captcha。返回 [`Error::Captcha`] 表示需要用户完成验证。
pub fn sign_in(
    config: &Config,
    device_id: &str,
    username: &str,
    password: &str,
    manual_captcha: Option<&str>,
) -> Result<LoginOutcome> {
    let device_id = require_device_id(device_id)?;
    let http = HttpClient::new(config.clone(), device_id);
    let captcha = CaptchaSource::new(config.clone(), http.clone());
    sign_in_with(config, &http, &captcha, username, password, manual_captcha)
}

pub(crate) fn sign_in_with(
    config: &Config,
    http: &HttpClient,
    captcha: &CaptchaSource,
    username: &str,
    password: &str,
    manual_captcha: Option<&str>,
) -> Result<LoginOutcome> {
    if username.trim().is_empty() || password.is_empty() {
        return Err(Error::InvalidInput("用户名或密码为空".to_owned()));
    }

    let mut token = match manual_captcha
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(manual) => CaptchaToken {
            token: manual.to_owned(),
            url: None,
            expires_at: None,
        },
        None => captcha.acquire(ACTION_SIGNIN, Some(username.trim()), None)?,
    };
    if token.token.trim().is_empty() {
        return Err(Error::Captcha {
            url: token.url,
            token: None,
        });
    }

    let payload = serde_json::json!({
        "username": username.trim(),
        "password": password,
        "client_id": config.client_id,
    });
    let send = |token: &str| {
        http.call_json::<TokenResponse>(
            HttpMethod::Post,
            &config.signin_url(),
            Some(&payload),
            None,
            Some(token),
        )
    };

    let response = match send(&token.token) {
        Ok(response) => response,
        Err(error) if error.is_captcha() => {
            captcha.invalidate();
            token = captcha.acquire(ACTION_SIGNIN, Some(username.trim()), None)?;
            if token.token.trim().is_empty() {
                return Err(Error::Captcha {
                    url: token.url,
                    token: None,
                });
            }
            send(&token.token)?
        }
        Err(error) => return Err(error),
    };

    if response.access_token.trim().is_empty() || response.refresh_token.trim().is_empty() {
        return Err(Error::ApiChanged("登录响应缺少令牌字段".to_owned()));
    }
    let user_id = if response.sub.trim().is_empty() {
        user_id_from_jwt(&response.access_token).unwrap_or_default()
    } else {
        response.sub
    };
    Ok(LoginOutcome {
        tokens: token_pair(
            response.access_token,
            response.refresh_token,
            response.expires_in,
        ),
        user_id,
    })
}

/// 用 refresh token 换取新的令牌对。
pub fn refresh(config: &Config, device_id: &str, refresh_token: &str) -> Result<TokenPair> {
    let device_id = require_device_id(device_id)?;
    let http = HttpClient::new(config.clone(), device_id);
    let captcha = CaptchaSource::new(config.clone(), http.clone());
    refresh_with(config, &http, &captcha, refresh_token)
}

pub(crate) fn refresh_with(
    config: &Config,
    http: &HttpClient,
    captcha: &CaptchaSource,
    refresh_token: &str,
) -> Result<TokenPair> {
    if refresh_token.trim().is_empty() {
        return Err(Error::Auth {
            reason: "没有刷新令牌".to_owned(),
        });
    }

    // 刷新接口在部分账号上可以不带 captcha 成功；申请失败不阻断刷新。
    let captcha_token = captcha
        .acquire(ACTION_TOKEN, None, None)
        .ok()
        .map(|token| token.token)
        .filter(|token| !token.trim().is_empty());
    let fields = [
        ("client_id", config.client_id.as_str()),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ];
    let response: TokenResponse =
        http.call_form(&config.token_url(), &fields, captcha_token.as_deref())?;

    if response.access_token.trim().is_empty() {
        return Err(Error::ApiChanged("刷新响应缺少 access_token".to_owned()));
    }
    let refresh_token = if response.refresh_token.trim().is_empty() {
        refresh_token.to_owned()
    } else {
        response.refresh_token
    };
    Ok(token_pair(
        response.access_token,
        refresh_token,
        response.expires_in,
    ))
}

fn token_pair(access_token: String, refresh_token: String, expires_in: i64) -> TokenPair {
    let expires_in = if expires_in > 0 {
        expires_in
    } else {
        DEFAULT_EXPIRES_IN
    };
    TokenPair {
        access_token,
        refresh_token,
        expires_at: now_secs() + expires_in.max(60),
    }
}

fn require_device_id(device_id: &str) -> Result<&str> {
    let device_id = device_id.trim();
    if device_id.is_empty() {
        return Err(Error::InvalidInput(
            "设备 id 不能为空；先用 generate_device_id() 生成并持久化".to_owned(),
        ));
    }
    Ok(device_id)
}

/// 从 JWT payload 解出 `sub`；解析失败返回 `None`。
pub fn user_id_from_jwt(access_token: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Claims {
        #[serde(default)]
        sub: String,
    }

    let payload = access_token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| STANDARD.decode(payload))
        .ok()?;
    let claims: Claims = serde_json::from_slice(&bytes).ok()?;
    (!claims.sub.trim().is_empty()).then_some(claims.sub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;
    use serde_json::json;

    fn config(server: &MockServer) -> Config {
        Config {
            auth_base: server.base_url(),
            drive_base: server.base_url(),
            client_id: "client".to_owned(),
            client_version: "2.0.0".to_owned(),
            package_name: "mypikpak.com".to_owned(),
            user_agent: "mocchi-pikpak-test".to_owned(),
        }
    }

    fn captcha_mock<'a>(server: &'a MockServer, action: &'a str) -> httpmock::Mock<'a> {
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/shield/captcha/init")
                .json_body(json!({
                    "action": action,
                    "client_id": "client",
                    "device_id": "device",
                    "meta": {"username": "user"}
                }));
            then.status(200).json_body(json!({
                "captcha_token": "cap-1",
                "expires_in": 3600
            }));
        })
    }

    #[test]
    fn sign_in_uses_captcha_and_returns_tokens() {
        let server = MockServer::start();
        let captcha = captcha_mock(&server, ACTION_SIGNIN);
        let signin = server.mock(|when, then| {
            when.method(POST)
                .path("/v1/auth/signin")
                .header("x-captcha-token", "cap-1")
                .header("x-client-id", "client")
                .header("x-device-id", "device")
                .json_body(json!({
                    "username": "user",
                    "password": "pass",
                    "client_id": "client"
                }));
            then.status(200).json_body(json!({
                "access_token": "access",
                "refresh_token": "refresh",
                "expires_in": 3600,
                "sub": "user-1"
            }));
        });

        let outcome =
            sign_in(&config(&server), "device", "user", "pass", None).expect("登录应成功");
        captcha.assert();
        signin.assert();
        assert_eq!(outcome.user_id, "user-1");
        assert_eq!(outcome.tokens.access_token, "access");
        assert_eq!(outcome.tokens.refresh_token, "refresh");
        assert!(!outcome.tokens.is_expired());
    }

    #[test]
    fn manual_captcha_skips_the_init_request() {
        let server = MockServer::start();
        let init = server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(500);
        });
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/auth/signin")
                .header("x-captcha-token", "manual-cap")
                .json_body(json!({
                    "username": "user",
                    "password": "pass",
                    "client_id": "client"
                }));
            then.status(200).json_body(json!({
                "access_token": "access",
                "refresh_token": "refresh",
                "expires_in": 3600
            }));
        });

        let outcome = sign_in(
            &config(&server),
            "device",
            "user",
            "pass",
            Some("manual-cap"),
        )
        .expect("手动 captcha 应可登录");
        init.assert_calls(0);
        assert_eq!(outcome.user_id, "", "响应没给 sub 时用户 id 允许为空");
    }

    #[test]
    fn empty_captcha_with_url_asks_the_user_to_verify() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/shield/captcha/init")
                .json_body(json!({
                    "action": ACTION_SIGNIN,
                    "client_id": "client",
                    "device_id": "device",
                    "meta": {"username": "user"}
                }));
            then.status(200).json_body(json!({
                "captcha_token": "",
                "expires_in": 3600,
                "url": "https://mypikpak.com/verify"
            }));
        });

        match sign_in(&config(&server), "device", "user", "pass", None) {
            Err(Error::Captcha { url, .. }) => {
                assert_eq!(url.as_deref(), Some("https://mypikpak.com/verify"));
            }
            other => panic!("应要求人机验证，实际 {other:?}"),
        }
    }

    #[test]
    fn refresh_posts_the_oauth_form() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/shield/captcha/init")
                .json_body_includes(json!({"action": ACTION_TOKEN}).to_string());
            then.status(200).json_body(json!({
                "captcha_token": "cap-refresh",
                "expires_in": 3600
            }));
        });
        let encoded_token = format!("a{}2Bb{}2Fc{}3D", '%', '%', '%');
        let expected_body =
            format!("client_id=client&grant_type=refresh_token&refresh_token={encoded_token}");
        let refresh_mock = server.mock(move |when, then| {
            when.method(POST)
                .path("/v1/auth/token")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-captcha-token", "cap-refresh")
                .body(expected_body);
            then.status(200).json_body(json!({
                "access_token": "new-access",
                "expires_in": 7200
            }));
        });

        let tokens = refresh(&config(&server), "device", "a+b/c=").expect("刷新应成功");
        refresh_mock.assert();
        assert_eq!(tokens.access_token, "new-access");
        assert_eq!(
            tokens.refresh_token, "a+b/c=",
            "没下发新 refresh 时沿用旧的"
        );
    }

    #[test]
    fn maps_captcha_rejection() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/signin");
            then.status(400).json_body(json!({
                "error": "captcha_invalid",
                "error_code": 4002,
                "error_description": "invalid"
            }));
        });
        // 第一次被拒后重取 captcha，第二次仍被拒就返回 Captcha，不无限重试。
        match sign_in(&config(&server), "device", "user", "pass", None) {
            Err(Error::Captcha { .. }) => {}
            other => panic!("应归为 Captcha，实际 {other:?}"),
        }
    }

    #[test]
    fn extracts_user_id_from_jwt_payload() {
        let claims = json!({"sub": "u-123", "exp": 1});
        let encoded = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
        assert_eq!(
            user_id_from_jwt(&format!("header.{encoded}.signature")).as_deref(),
            Some("u-123")
        );
        assert_eq!(user_id_from_jwt(""), None);
        assert_eq!(user_id_from_jwt("no-dots"), None);
    }

    #[test]
    fn debug_never_prints_tokens() {
        let pair = TokenPair {
            access_token: "access-secret".to_owned(),
            refresh_token: "refresh-secret".to_owned(),
            expires_at: 1,
        };
        let text = format!("{pair:?}");
        assert!(!text.contains("access-secret"));
        assert!(!text.contains("refresh-secret"));
    }
}
