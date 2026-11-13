use std::fmt;
use std::fmt::Write;
use std::process::{Command, Stdio};
#[cfg(test)]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::bangumi::api::{ApiError, BangumiClient};
use crate::bangumi::model::User;

const KEYRING_SERVICE: &str = "io.ani.AniQt";
const KEYRING_USER: &str = "bangumi.oauth";
const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);
const EXPIRY_SKEW_SECS: i64 = 300;

#[derive(Debug, Clone)]
pub struct AuthError {
    pub message: String,
    pub oauth_url: Option<String>,
}

impl AuthError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            oauth_url: None,
        }
    }

    pub fn with_url(message: impl Into<String>, url: String) -> Self {
        Self {
            message: message.into(),
            oauth_url: Some(url),
        }
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for AuthError {}

impl From<ApiError> for AuthError {
    fn from(error: ApiError) -> Self {
        Self::new(error.message)
    }
}

impl From<String> for AuthError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSession {
    pub version: u32,
    pub kind: String,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub avatar: String,
}

impl StoredSession {
    fn is_expiring(&self) -> bool {
        self.expires_at
            .map(|expires_at| expires_at - EXPIRY_SKEW_SECS <= now_secs())
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone)]
pub struct SessionView {
    pub username: String,
    pub nickname: String,
    pub avatar: String,
}

pub trait SecretStore: Send {
    fn load(&self) -> Result<Option<String>, String>;
    fn save(&self, secret: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

pub struct KeyringStore {
    service: String,
    username: String,
}

impl KeyringStore {
    pub fn new() -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            username: KEYRING_USER.to_owned(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, &self.username)
            .map_err(|error| format!("系统钥匙串不可用：{error}"))
    }
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringStore {
    fn load(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("读取系统钥匙串失败：{error}")),
        }
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        self.entry()?
            .set_password(secret)
            .map_err(|error| format!("写入系统钥匙串失败：{error}"))
    }

    fn clear(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("清理系统钥匙串失败：{error}")),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Default)]
pub struct MemoryStore {
    value: Arc<Mutex<Option<String>>>,
}

#[cfg(test)]
impl MemoryStore {
    pub fn with_secret(secret: &str) -> Self {
        Self {
            value: Arc::new(Mutex::new(Some(secret.to_owned()))),
        }
    }

    pub fn value(&self) -> Option<String> {
        self.value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn load(&self) -> Result<Option<String>, String> {
        Ok(self.value())
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        *self
            .value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(secret.to_owned());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        *self
            .value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        Ok(())
    }
}

pub struct SessionManager {
    store: Box<dyn SecretStore>,
    session: Option<StoredSession>,
}

impl SessionManager {
    pub fn with_keyring() -> Self {
        Self {
            store: Box::new(KeyringStore::new()),
            session: None,
        }
    }

    #[cfg(test)]
    pub fn with_store(store: Box<dyn SecretStore>) -> Self {
        Self {
            store,
            session: None,
        }
    }

    pub fn restore(&mut self, api: &BangumiClient) -> Result<Option<SessionView>, AuthError> {
        let Some(secret) = self.store.load()? else {
            self.session = None;
            return Ok(None);
        };
        let Ok(mut session) = serde_json::from_str::<StoredSession>(&secret) else {
            return Err(AuthError::new("已保存的登录信息无法解析，请重新登录"));
        };
        if session.version != 1 {
            return Err(AuthError::new("登录信息版本过旧，请重新登录"));
        }

        if session.is_expiring() {
            session = self.refresh_locked(api, session)?;
        }

        let user = match api.me(&session.access_token) {
            Ok(user) => user,
            Err(error) if error.is_unauthorized() && session.refresh_token.is_some() => {
                let refreshed = self.refresh_locked(api, session)?;
                let user = api.me(&refreshed.access_token)?;
                session = refreshed;
                user
            }
            Err(error) => return Err(error.into()),
        };
        self.finish_login(session, user).map(Some)
    }

    pub fn login_token(
        &mut self,
        api: &BangumiClient,
        token: &str,
    ) -> Result<SessionView, AuthError> {
        let token = token.trim();
        if token.is_empty() {
            return Err(AuthError::new("请填写 Access Token"));
        }
        let user = api.me(token)?;
        let session = StoredSession {
            version: 1,
            kind: "token".to_owned(),
            access_token: token.to_owned(),
            refresh_token: None,
            expires_at: None,
            user_id: Some(i64::from(user.id)),
            username: user.username.clone(),
            nickname: user.nickname.clone(),
            avatar: user.avatar.medium.clone(),
        };
        self.finish_login(session, user)
    }

    pub fn login_oauth(&mut self, api: &BangumiClient) -> Result<SessionView, AuthError> {
        if !api.oauth_available() {
            return Err(AuthError::new(
                "未配置 OAuth 凭据；请设置 ANI_BANGUMI_CLIENT_ID 和 ANI_BANGUMI_CLIENT_SECRET，或使用 Access Token 登录",
            ));
        }

        let server = tiny_http::Server::http("127.0.0.1:0")
            .map_err(|error| AuthError::new(format!("无法启动本地回调服务：{error}")))?;
        let port = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| AuthError::new("本地回调服务没有 IP 地址"))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let state = random_state()?;
        let url = api.authorize_url(&redirect_uri, &state)?;

        if let Err(error) = open_browser(&url) {
            return Err(AuthError::with_url(
                format!("无法自动打开浏览器：{error}。请手动打开授权链接"),
                url,
            ));
        }

        let code = wait_for_callback(&server, &state)?;
        let token = api.exchange_code(&code, &redirect_uri)?;
        let session = session_from_token(token, "oauth")?;
        let user = api.me(&session.access_token)?;
        let view = self.finish_login(session, user)?;
        Ok(view)
    }

    pub fn logout(&mut self) -> Result<(), AuthError> {
        self.session = None;
        self.store.clear().map_err(AuthError::new)
    }

    pub fn view(&self) -> Option<SessionView> {
        let session = self.session.as_ref()?;
        Some(SessionView {
            username: session.username.clone(),
            nickname: session.nickname.clone(),
            avatar: session.avatar.clone(),
        })
    }

    pub fn access_token(&mut self, api: &BangumiClient) -> Result<Option<String>, AuthError> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        if session.is_expiring() {
            let refreshed = self.refresh_locked(api, session)?;
            return Ok(Some(refreshed.access_token));
        }
        Ok(Some(session.access_token))
    }

    pub fn refresh_now(&mut self, api: &BangumiClient) -> Result<SessionView, AuthError> {
        let session = self
            .session
            .clone()
            .ok_or_else(|| AuthError::new("请先登录 Bangumi"))?;
        let refreshed = self.refresh_locked(api, session)?;
        let user = api.me(&refreshed.access_token)?;
        self.finish_login(refreshed, user)
    }

    fn refresh_locked(
        &mut self,
        api: &BangumiClient,
        session: StoredSession,
    ) -> Result<StoredSession, AuthError> {
        let refresh_token = session
            .refresh_token
            .as_deref()
            .ok_or_else(|| AuthError::new("登录已过期，请重新登录"))?;
        let token = api.refresh_token(refresh_token)?;
        let mut refreshed = session_from_token(token, "oauth")?;
        if refreshed.username.is_empty() {
            refreshed.username = session.username;
        }
        if refreshed.nickname.is_empty() {
            refreshed.nickname = session.nickname;
        }
        if refreshed.avatar.is_empty() {
            refreshed.avatar = session.avatar;
        }
        self.store
            .save(
                &serde_json::to_string(&refreshed)
                    .map_err(|error| AuthError::new(format!("保存登录信息失败：{error}")))?,
            )
            .map_err(AuthError::new)?;
        self.session = Some(refreshed.clone());
        Ok(refreshed)
    }

    fn finish_login(
        &mut self,
        mut session: StoredSession,
        user: User,
    ) -> Result<SessionView, AuthError> {
        session.user_id = Some(i64::from(user.id));
        session.username = user.username.clone();
        session.nickname = user.nickname.clone();
        session.avatar = user.avatar.medium.clone();
        self.store
            .save(
                &serde_json::to_string(&session)
                    .map_err(|error| AuthError::new(format!("保存登录信息失败：{error}")))?,
            )
            .map_err(AuthError::new)?;
        self.session = Some(session.clone());
        Ok(SessionView {
            username: user.username,
            nickname: user.nickname,
            avatar: user.avatar.medium,
        })
    }
}

fn session_from_token(
    token: crate::bangumi::api::TokenResponse,
    kind: &str,
) -> Result<StoredSession, AuthError> {
    if token.access_token.trim().is_empty() {
        return Err(AuthError::new("Bangumi 没有返回 Access Token"));
    }
    Ok(StoredSession {
        version: 1,
        kind: kind.to_owned(),
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at: (token.expires_in > 0).then(|| now_secs() + token.expires_in),
        user_id: token.user_id,
        username: String::new(),
        nickname: String::new(),
        avatar: String::new(),
    })
}

fn wait_for_callback(
    server: &tiny_http::Server,
    expected_state: &str,
) -> Result<String, AuthError> {
    let deadline = Instant::now() + OAUTH_TIMEOUT;
    while Instant::now() < deadline {
        let request = match server.recv_timeout(Duration::from_millis(200)) {
            Ok(Some(request)) => request,
            Ok(None) => continue,
            Err(error) => return Err(AuthError::new(format!("本地回调服务失败：{error}"))),
        };
        let target = request.url().to_owned();
        match parse_callback(&target, expected_state) {
            Ok(code) => {
                respond(
                    request,
                    "授权完成",
                    "ani-qt 已收到 Bangumi 授权，可以关闭此页面回到应用。",
                );
                return Ok(code);
            }
            Err(error) => {
                respond(request, "授权失败", &error.message);
                if error.fatal {
                    return Err(error.message.into());
                }
            }
        }
    }
    Err(AuthError::new("等待 Bangumi 授权超时，请重试"))
}

#[derive(Debug)]
struct CallbackError {
    message: String,
    fatal: bool,
}

fn parse_callback(target: &str, expected_state: &str) -> Result<String, CallbackError> {
    let url = url::Url::parse("http://127.0.0.1")
        .and_then(|base| base.join(target))
        .map_err(|error| CallbackError {
            message: format!("回调地址无效：{error}"),
            fatal: false,
        })?;
    if url.path() != "/callback" {
        return Err(CallbackError {
            message: "收到无关的本地请求".to_owned(),
            fatal: false,
        });
    }

    let params: std::collections::HashMap<String, String> = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    if let Some(error) = params.get("error") {
        return Err(CallbackError {
            message: format!("Bangumi 授权被取消：{error}"),
            fatal: true,
        });
    }
    if params.get("state").map(String::as_str) != Some(expected_state) {
        return Err(CallbackError {
            message: "授权 state 不匹配，请重试".to_owned(),
            fatal: true,
        });
    }
    params
        .get("code")
        .filter(|code| !code.trim().is_empty())
        .cloned()
        .ok_or_else(|| CallbackError {
            message: "Bangumi 没有返回授权码".to_owned(),
            fatal: true,
        })
}

fn respond(request: tiny_http::Request, title: &str, message: &str) {
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{title}</title>\
         <body style=\"font-family:sans-serif;padding:3rem;max-width:38rem;margin:auto\">\
         <h2>{title}</h2><p>{message}</p></body>"
    );
    let response = tiny_http::Response::from_string(html).with_header(
        tiny_http::Header::from_bytes("Content-Type", "text/html; charset=utf-8")
            .expect("static header"),
    );
    let _ = request.respond(response);
}

fn open_browser(url: &str) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn random_state() -> Result<String, AuthError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| AuthError::new(format!("无法生成授权 state：{error}")))?;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut text, "{byte:02x}");
    }
    Ok(text)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    fn api(server: &MockServer) -> BangumiClient {
        BangumiClient::for_test(server.base_url())
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        assert!(store.load().expect("load").is_none());
        store.save("secret").expect("save");
        assert_eq!(store.load().expect("load").as_deref(), Some("secret"));
        store.clear().expect("clear");
        assert!(store.load().expect("load").is_none());
    }

    #[test]
    fn callback_requires_matching_state_and_code() {
        let code = parse_callback("/callback?code=abc&state=ok", "ok").expect("callback");
        assert_eq!(code, "abc");

        let error = parse_callback("/callback?code=abc&state=bad", "ok").expect_err("state");
        assert!(error.fatal);
        assert!(error.message.contains("state"));
    }

    #[test]
    fn callback_reports_cancelled_authorization() {
        let error =
            parse_callback("/callback?error=access_denied&state=ok", "ok").expect_err("cancelled");
        assert!(error.fatal);
        assert!(error.message.contains("access_denied"));
    }

    #[test]
    fn token_login_saves_session_and_uses_keyring_shape() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET)
                .path("/v0/me")
                .header("authorization", "Bearer token-1");
            then.status(200).json_body(serde_json::json!({
                "id": 1,
                "username": "tester",
                "nickname": "Tester",
                "avatar": {"medium": "https://example.invalid/avatar.jpg"},
                "sign": ""
            }));
        });
        let store = MemoryStore::default();
        let mut sessions = SessionManager::with_store(Box::new(store.clone()));
        let view = sessions
            .login_token(&api(&server), "token-1")
            .expect("login");

        assert_eq!(view.username, "tester");
        let saved: StoredSession =
            serde_json::from_str(store.value().as_deref().expect("saved")).expect("json");
        assert_eq!(saved.kind, "token");
        assert_eq!(saved.access_token, "token-1");
        assert!(saved.refresh_token.is_none());
    }

    #[test]
    fn expired_oauth_session_refreshes_before_me() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/oauth/access_token");
            then.status(200).json_body(serde_json::json!({
                "access_token": "new-token",
                "expires_in": 604800,
                "token_type": "Bearer",
                "refresh_token": "new-refresh"
            }));
        });
        server.mock(|when, then| {
            when.method(GET)
                .path("/v0/me")
                .header("authorization", "Bearer new-token");
            then.status(200).json_body(serde_json::json!({
                "id": 1,
                "username": "tester",
                "nickname": "Tester",
                "avatar": {},
                "sign": ""
            }));
        });
        let old = StoredSession {
            version: 1,
            kind: "oauth".to_owned(),
            access_token: "old-token".to_owned(),
            refresh_token: Some("old-refresh".to_owned()),
            expires_at: Some(now_secs() - 10),
            user_id: Some(1),
            username: "tester".to_owned(),
            nickname: "Tester".to_owned(),
            avatar: String::new(),
        };
        let store = MemoryStore::with_secret(&serde_json::to_string(&old).expect("json"));
        let mut sessions = SessionManager::with_store(Box::new(store.clone()));
        let view = sessions
            .restore(&api(&server))
            .expect("restore")
            .expect("session");
        assert_eq!(view.username, "tester");
        let saved: StoredSession =
            serde_json::from_str(store.value().as_deref().expect("saved")).expect("json");
        assert_eq!(saved.access_token, "new-token");
        assert_eq!(saved.refresh_token.as_deref(), Some("new-refresh"));
    }
}
