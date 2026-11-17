//! PikPak 账号会话。
//!
//! - 设备 id 生成一次后写入 `$XDG_STATE_HOME/ani-qt/pikpak/device-id`，权限 0600；
//! - 令牌与用户名只写入系统钥匙串，不落明文文件；
//! - access token 临近过期时用 refresh token 刷新；刷新被拒才清除本地会话。

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::secret::{KeyringStore, SecretStore};

use ani_pikpak::{Config, Error, PikPakClient, TokenPair};

const SESSION_VERSION: u32 = 1;
const CREDENTIALS_VERSION: u32 = 1;
const KEYRING_USER: &str = "pikpak.session";
const CREDENTIALS_KEYRING_USER: &str = "pikpak.credentials";
const REFRESH_MARGIN_SECS: i64 = 300;
const DEVICE_ID_ENV: &str = "ANI_PIKPAK_DEVICE_ID";
const DEVICE_FILE_ENV: &str = "ANI_PIKPAK_DEVICE_FILE";

#[derive(Debug, Clone)]
pub struct SessionError {
    pub message: String,
    /// 官方要求用户先完成人机验证时的页面地址。
    pub captcha_url: Option<String>,
    /// refresh token 被拒，本地会话已经清除。
    pub expired: bool,
}

impl SessionError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            captcha_url: None,
            expired: false,
        }
    }

    fn expired(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            captcha_url: None,
            expired: true,
        }
    }

    fn captcha(message: impl Into<String>, url: Option<String>) -> Self {
        Self {
            message: message.into(),
            captcha_url: url,
            expired: false,
        }
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SessionError {}

impl From<String> for SessionError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSession {
    pub version: u32,
    pub user_id: String,
    /// 登录时填写的账号；PikPak 登录响应本身不返回用户名。
    pub username: String,
    /// 登录时的设备 id；恢复时沿用，避免重新触发人机验证。
    pub device_id: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix 秒；0 表示未知。
    pub expires_at: i64,
}

/// 用户显式选择「记住密码」后才写入钥匙串；从不落明文文件。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCredentials {
    pub version: u32,
    pub username: String,
    pub password: String,
}

impl fmt::Debug for StoredCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredCredentials")
            .field("version", &self.version)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl StoredSession {
    fn tokens(&self) -> TokenPair {
        TokenPair {
            access_token: self.access_token.clone(),
            refresh_token: self.refresh_token.clone(),
            expires_at: self.expires_at,
        }
    }

    fn apply_tokens(&mut self, tokens: TokenPair) {
        self.access_token = tokens.access_token;
        self.refresh_token = tokens.refresh_token;
        self.expires_at = tokens.expires_at;
    }

    fn is_expiring(&self) -> bool {
        self.expires_at > 0 && now_secs() + REFRESH_MARGIN_SECS >= self.expires_at
    }
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredSession")
            .field("version", &self.version)
            .field("user_id", &self.user_id)
            .field("username", &self.username)
            .field("device_id", &"<redacted>")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct SessionView {
    pub username: String,
    pub user_id: String,
}

#[derive(Debug, Clone)]
pub struct RestoreOutcome {
    pub view: Option<SessionView>,
    /// 会话可用但有非致命问题，例如离线导致暂时无法刷新令牌。
    pub notice: Option<String>,
}

/// 设备 id 的落盘位置；生成后保持稳定。
pub struct DeviceIdStore {
    path: PathBuf,
    cached: Option<String>,
}

impl DeviceIdStore {
    pub fn new() -> Self {
        Self::at(default_device_path())
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cached: None,
        }
    }

    pub fn get_or_create(&mut self) -> Result<String, String> {
        if let Some(id) = env_nonempty(DEVICE_ID_ENV) {
            return Ok(id);
        }
        if let Some(id) = &self.cached {
            return Ok(id.clone());
        }
        if let Some(id) = read_device_id(&self.path) {
            self.cached = Some(id.clone());
            return Ok(id);
        }

        let id = ani_pikpak::generate_device_id();
        write_device_id(&self.path, &id)?;
        self.cached = Some(id.clone());
        Ok(id)
    }
}

impl Default for DeviceIdStore {
    fn default() -> Self {
        Self::new()
    }
}

pub struct PikPakSessionManager {
    store: Box<dyn SecretStore>,
    credentials_store: Box<dyn SecretStore>,
    device: DeviceIdStore,
    session: Option<StoredSession>,
    client: Option<PikPakClient>,
    remembered: Option<StoredCredentials>,
    auto_login_attempted: bool,
    recovery_attempted: bool,
}

impl PikPakSessionManager {
    pub fn with_keyring() -> Self {
        Self {
            store: Box::new(KeyringStore::new(KEYRING_USER)),
            credentials_store: Box::new(KeyringStore::new(CREDENTIALS_KEYRING_USER)),
            device: DeviceIdStore::new(),
            session: None,
            client: None,
            remembered: None,
            auto_login_attempted: false,
            recovery_attempted: false,
        }
    }

    #[cfg(test)]
    pub fn with_store(store: Box<dyn SecretStore>, device: DeviceIdStore) -> Self {
        Self::with_stores(
            store,
            Box::new(crate::secret::MemoryStore::default()),
            device,
        )
    }

    #[cfg(test)]
    pub fn with_stores(
        store: Box<dyn SecretStore>,
        credentials_store: Box<dyn SecretStore>,
        device: DeviceIdStore,
    ) -> Self {
        Self {
            store,
            credentials_store,
            device,
            session: None,
            client: None,
            remembered: None,
            auto_login_attempted: false,
            recovery_attempted: false,
        }
    }

    pub fn restore(&mut self, config: &Config) -> Result<RestoreOutcome, SessionError> {
        if self.remembered.is_none() {
            match self.load_credentials() {
                Ok(credentials) => self.remembered = credentials,
                Err(_) => {
                    let _ = self.credentials_store.clear();
                    self.remembered = None;
                }
            }
        }
        let Some(secret) = self.store.load()? else {
            self.clear_local();
            return self.restore_with_credentials(config);
        };
        let mut session = serde_json::from_str::<StoredSession>(&secret)
            .map_err(|_| SessionError::new("已保存的 PikPak 登录信息无法解析，请重新登录"))?;
        if session.version != SESSION_VERSION {
            return Err(SessionError::new("PikPak 登录信息版本过旧，请重新登录"));
        }

        let mut notice = None;
        let client = PikPakClient::from_tokens(
            config.clone(),
            &session.device_id,
            &session.user_id,
            session.tokens(),
        )
        .map_err(|error| SessionError::new(error.to_string()))?;

        if session.is_expiring() {
            match client.refresh_tokens() {
                Ok(tokens) => {
                    session.apply_tokens(tokens);
                    self.persist(&session)?;
                    self.client = Some(client);
                }
                Err(Error::Auth { .. }) => {
                    let _ = self.store.clear();
                    self.clear_local();
                    return self.auto_login(config, "PikPak 登录已过期，已自动重新登录");
                }
                Err(error) => {
                    notice = Some(if error.is_captcha() {
                        "已恢复登录；播放时需要完成人机验证".to_owned()
                    } else {
                        "已恢复登录；联网后会自动刷新令牌".to_owned()
                    });
                    self.client = Some(client);
                }
            }
        } else {
            self.client = Some(client);
        }

        let view = SessionView {
            username: session.username.clone(),
            user_id: session.user_id.clone(),
        };
        self.session = Some(session);
        Ok(RestoreOutcome {
            view: Some(view),
            notice,
        })
    }

    /// 没有有效会话时，如果用户保存过账号密码，就尝试一次自动登录。
    fn restore_with_credentials(
        &mut self,
        config: &Config,
    ) -> Result<RestoreOutcome, SessionError> {
        if self.remembered.is_none() {
            self.remembered = self.load_credentials()?;
        }
        if self.remembered.is_none() {
            return Ok(RestoreOutcome {
                view: None,
                notice: None,
            });
        }
        self.auto_login(config, "已自动登录 PikPak")
    }

    /// 每次进程启动最多自动登录一次，避免密码错误或验证码时反复请求。
    fn auto_login(
        &mut self,
        config: &Config,
        notice: &str,
    ) -> Result<RestoreOutcome, SessionError> {
        if self.auto_login_attempted {
            return Err(SessionError::expired("PikPak 登录已过期，请重新登录"));
        }
        self.auto_login_attempted = true;
        let view = self.login_with_remembered(config)?;
        Ok(RestoreOutcome {
            view: Some(view),
            notice: Some(notice.to_owned()),
        })
    }

    /// 播放取链时令牌被拒：再试一次保存的密码；成功后调用方可以重试取链。
    pub fn recover(&mut self, config: &Config) -> Result<SessionView, SessionError> {
        if self.recovery_attempted {
            return Err(SessionError::expired("PikPak 登录已过期，请重新登录"));
        }
        self.recovery_attempted = true;
        self.login_with_remembered(config)
    }

    fn login_with_remembered(&mut self, config: &Config) -> Result<SessionView, SessionError> {
        if self.remembered.is_none() {
            self.remembered = self.load_credentials()?;
        }
        let Some(credentials) = self.remembered.clone() else {
            return Err(SessionError::expired("PikPak 登录已过期，请重新登录"));
        };
        if credentials.version != CREDENTIALS_VERSION {
            let _ = self.credentials_store.clear();
            self.remembered = None;
            return Err(SessionError::new(
                "已保存的 PikPak 账号密码版本过旧，请重新登录",
            ));
        }

        let device_id = self.device.get_or_create()?;
        let client = PikPakClient::sign_in(
            config.clone(),
            &device_id,
            &credentials.username,
            &credentials.password,
            None,
        )
        .map_err(|error| match error {
            Error::Captcha { url, .. } => {
                SessionError::captcha("PikPak 自动登录需要先完成人机验证", url)
            }
            other => SessionError::new(format!("PikPak 自动重新登录失败：{other}")),
        })?;

        let tokens = client.tokens();
        let session = StoredSession {
            version: SESSION_VERSION,
            user_id: client.user_id().to_owned(),
            username: credentials.username.clone(),
            device_id,
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            expires_at: tokens.expires_at,
        };
        self.persist(&session)?;
        let view = SessionView {
            username: session.username.clone(),
            user_id: session.user_id.clone(),
        };
        self.session = Some(session);
        self.client = Some(client);
        Ok(view)
    }

    /// 用户名 + 密码登录。`manual_captcha` 是用户在官方验证页完成后粘贴的令牌。
    pub fn login(
        &mut self,
        config: &Config,
        username: &str,
        password: &str,
        manual_captcha: Option<&str>,
        remember: bool,
    ) -> Result<SessionView, SessionError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(SessionError::new("请填写 PikPak 账号"));
        }
        if password.is_empty() {
            return Err(SessionError::new("请填写 PikPak 密码"));
        }

        let device_id = self.device.get_or_create()?;
        let client = PikPakClient::sign_in(
            config.clone(),
            &device_id,
            username,
            password,
            manual_captcha,
        )
        .map_err(|error| match error {
            Error::Captcha { url, .. } => SessionError::captcha("PikPak 要求先完成人机验证", url),
            other => SessionError::new(other.to_string()),
        })?;

        let tokens = client.tokens();
        let session = StoredSession {
            version: SESSION_VERSION,
            user_id: client.user_id().to_owned(),
            username: username.to_owned(),
            device_id,
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            expires_at: tokens.expires_at,
        };
        if remember {
            let credentials = StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: username.to_owned(),
                password: password.to_owned(),
            };
            self.persist_credentials(&credentials)?;
            self.remembered = Some(credentials);
        } else {
            self.clear_credentials()?;
            self.remembered = None;
        }
        self.persist(&session)?;
        self.auto_login_attempted = false;
        self.recovery_attempted = false;
        let view = SessionView {
            username: session.username.clone(),
            user_id: session.user_id.clone(),
        };
        self.session = Some(session);
        self.client = Some(client);
        Ok(view)
    }

    pub fn logout(&mut self) -> Result<(), SessionError> {
        let result = self.store.clear().map_err(SessionError::new);
        let credentials = self.clear_credentials();
        self.clear_local();
        self.remembered = None;
        self.auto_login_attempted = false;
        result?;
        credentials
    }

    /// 自动登录遇到人机验证后，用保存的密码 + 新验证令牌重试。
    pub fn login_with_saved_captcha(
        &mut self,
        config: &Config,
        captcha: &str,
    ) -> Result<SessionView, SessionError> {
        let Some(credentials) = self.remembered.clone() else {
            return Err(SessionError::new(
                "没有保存的 PikPak 密码，请重新输入账号和密码",
            ));
        };
        self.login(
            config,
            &credentials.username,
            &credentials.password,
            Some(captcha),
            true,
        )
    }

    /// 设置页「用已保存的密码登录」：账号回填、密码留空时走这里。
    pub fn login_with_saved(&mut self, config: &Config) -> Result<SessionView, SessionError> {
        let view = self.login_with_remembered(config)?;
        self.auto_login_attempted = false;
        self.recovery_attempted = false;
        Ok(view)
    }

    /// 只把账号密码写入钥匙串，不发起登录请求；连接校验由设置页「测试」触发。
    pub fn save_credentials(&mut self, username: &str, password: &str) -> Result<(), SessionError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(SessionError::new("请填写 PikPak 账号"));
        }
        if password.is_empty() {
            return Err(SessionError::new("请填写 PikPak 密码"));
        }
        let account_changed = self
            .remembered
            .as_ref()
            .map(|credentials| credentials.username != username)
            .unwrap_or(false)
            || self
                .session
                .as_ref()
                .map(|session| session.username != username)
                .unwrap_or(false);
        let credentials = StoredCredentials {
            version: CREDENTIALS_VERSION,
            username: username.to_owned(),
            password: password.to_owned(),
        };
        self.persist_credentials(&credentials)?;
        self.remembered = Some(credentials);
        if account_changed {
            let _ = self.store.clear();
            self.clear_local();
            self.auto_login_attempted = false;
            self.recovery_attempted = false;
        }
        Ok(())
    }

    /// 只从钥匙串读取已保存账号，不发起网络请求。
    pub fn load_remembered_credentials(&mut self) -> Result<(), SessionError> {
        if self.remembered.is_none() {
            self.remembered = self.load_credentials()?;
        }
        Ok(())
    }

    /// 用户显式选择「记住密码」后才有值；密码本身不暴露给界面。
    pub fn remembered_username(&self) -> Option<String> {
        self.remembered
            .as_ref()
            .map(|credentials| credentials.username.clone())
    }

    pub fn has_credentials(&self) -> bool {
        self.remembered.is_some()
    }

    pub fn forget_credentials(&mut self) -> Result<(), SessionError> {
        self.clear_credentials()?;
        self.remembered = None;
        Ok(())
    }

    pub fn view(&self) -> Option<SessionView> {
        self.session.as_ref().map(|session| SessionView {
            username: session.username.clone(),
            user_id: session.user_id.clone(),
        })
    }

    /// 已登录客户端，供磁力秒传 / 取链接入使用。
    pub fn client(&self) -> Option<&PikPakClient> {
        self.client.as_ref()
    }

    /// 把客户端内部刷新后的令牌同步回本地会话与钥匙串。
    ///
    /// 播放请求也会触发 access token 刷新；如果只更新客户端内存，重启后会
    /// 继续使用旧 refresh token，官方一旦轮换就会把会话判成失效。
    pub fn sync_tokens(&mut self) -> Result<bool, SessionError> {
        let tokens = match &self.client {
            Some(client) => client.tokens(),
            None => return Ok(false),
        };
        let changed = match self.session.as_mut() {
            Some(session) => {
                if session.access_token == tokens.access_token
                    && session.refresh_token == tokens.refresh_token
                    && session.expires_at == tokens.expires_at
                {
                    false
                } else {
                    session.apply_tokens(tokens);
                    true
                }
            }
            None => false,
        };
        if changed {
            if let Some(session) = &self.session {
                self.persist(session)?;
            }
        }
        Ok(changed)
    }

    /// 清除会话但保留「记住密码」；播放请求确认令牌失效后调用。
    pub fn expire(&mut self) -> Result<(), SessionError> {
        let result = self.store.clear().map_err(SessionError::new);
        self.clear_local();
        result
    }

    fn persist(&self, session: &StoredSession) -> Result<(), SessionError> {
        let secret = serde_json::to_string(session)
            .map_err(|error| SessionError::new(format!("保存 PikPak 登录信息失败：{error}")))?;
        self.store.save(&secret).map_err(SessionError::new)
    }

    fn persist_credentials(&self, credentials: &StoredCredentials) -> Result<(), SessionError> {
        let secret = serde_json::to_string(credentials)
            .map_err(|error| SessionError::new(format!("保存 PikPak 账号密码失败：{error}")))?;
        self.credentials_store
            .save(&secret)
            .map_err(SessionError::new)
    }

    fn load_credentials(&self) -> Result<Option<StoredCredentials>, SessionError> {
        let Some(secret) = self.credentials_store.load()? else {
            return Ok(None);
        };
        let credentials = serde_json::from_str::<StoredCredentials>(&secret)
            .map_err(|_| SessionError::new("已保存的 PikPak 账号密码无法解析，请重新登录"))?;
        if credentials.version != CREDENTIALS_VERSION {
            return Err(SessionError::new(
                "已保存的 PikPak 账号密码版本过旧，请重新登录",
            ));
        }
        Ok(Some(credentials))
    }

    fn clear_credentials(&self) -> Result<(), SessionError> {
        self.credentials_store.clear().map_err(SessionError::new)
    }

    fn clear_local(&mut self) {
        self.session = None;
        self.client = None;
    }
}

fn default_device_path() -> PathBuf {
    if let Some(path) = env_nonempty(DEVICE_FILE_ENV) {
        return PathBuf::from(path);
    }
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("state"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    root.join("ani-qt").join("pikpak").join("device-id")
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn valid_device_id(text: &str) -> bool {
    let text = text.trim();
    text.len() == 32 && text.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn read_device_id(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    valid_device_id(&text).then(|| text.trim().to_owned())
}

fn write_device_id(path: &Path, id: &str) -> Result<(), String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| format!("无法创建设备 id 目录：{error}"))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| format!("无法写设备 id：{error}"))?;
    let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    writeln!(file, "{id}").map_err(|error| format!("无法写设备 id：{error}"))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::MemoryStore;
    use httpmock::prelude::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn config(server: &MockServer) -> Config {
        Config {
            auth_base: server.base_url(),
            drive_base: server.base_url(),
            ..Config::default()
        }
    }

    fn expired_session(device: &str) -> StoredSession {
        StoredSession {
            version: SESSION_VERSION,
            user_id: "user-1".to_owned(),
            username: "user@example.com".to_owned(),
            device_id: device.to_owned(),
            access_token: "old-access".to_owned(),
            refresh_token: "old-refresh".to_owned(),
            expires_at: now_secs() - 10,
        }
    }

    fn manager(store: MemoryStore, path: PathBuf) -> PikPakSessionManager {
        PikPakSessionManager::with_store(Box::new(store), DeviceIdStore::at(path))
    }

    fn manager_with_credentials(
        store: MemoryStore,
        credentials: MemoryStore,
        path: PathBuf,
    ) -> PikPakSessionManager {
        PikPakSessionManager::with_stores(
            Box::new(store),
            Box::new(credentials),
            DeviceIdStore::at(path),
        )
    }

    fn signin_mock(server: &MockServer) {
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/signin");
            then.status(200).json_body(json!({
                "access_token": "fresh-access",
                "refresh_token": "fresh-refresh",
                "expires_in": 3600,
                "sub": "user-1"
            }));
        });
    }

    #[test]
    fn device_id_is_persisted_with_owner_only_permissions() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("pikpak").join("device-id");
        let mut store = DeviceIdStore::at(&path);

        let first = store.get_or_create().expect("create");
        assert!(valid_device_id(&first));
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let mut reopened = DeviceIdStore::at(&path);
        assert_eq!(reopened.get_or_create().expect("reuse"), first);
    }

    #[test]
    fn corrupt_device_file_is_replaced() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("device-id");
        fs::write(&path, "not-a-device-id").expect("write");

        let mut store = DeviceIdStore::at(&path);
        let id = store.get_or_create().expect("regenerate");
        assert!(valid_device_id(&id));
        assert_eq!(read_device_id(&path).as_deref(), Some(id.as_str()));
    }

    #[test]
    fn login_saves_session_and_returns_a_view() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/signin");
            then.status(200).json_body(json!({
                "access_token": "token-1",
                "refresh_token": "refresh-1",
                "expires_in": 3600,
                "sub": "user-1"
            }));
        });

        let dir = TempDir::new().expect("tempdir");
        let store = MemoryStore::default();
        let mut sessions = manager(store.clone(), dir.path().join("device-id"));
        let view = sessions
            .login(&config(&server), " user@example.com ", "pass", None, false)
            .expect("login");

        assert_eq!(view.username, "user@example.com");
        assert_eq!(view.user_id, "user-1");
        assert!(sessions.client().is_some());
        let saved: StoredSession =
            serde_json::from_str(store.value().as_deref().expect("saved")).expect("json");
        assert_eq!(saved.access_token, "token-1");
        assert_eq!(saved.refresh_token, "refresh-1");
        assert!(valid_device_id(&saved.device_id));
        assert_eq!(saved.username, "user@example.com");
    }

    #[test]
    fn captcha_flow_keeps_the_verification_url() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200).json_body(json!({
                "captcha_token": "",
                "expires_in": 3600,
                "url": "https://mypikpak.com/verify"
            }));
        });

        let dir = TempDir::new().expect("tempdir");
        let mut sessions = manager(MemoryStore::default(), dir.path().join("device-id"));
        let error = sessions
            .login(&config(&server), "user@example.com", "pass", None, false)
            .expect_err("captcha");
        assert_eq!(
            error.captcha_url.as_deref(),
            Some("https://mypikpak.com/verify")
        );
        assert!(!error.expired);
    }

    #[test]
    fn restored_valid_session_does_not_hit_the_network() {
        let server = MockServer::start();
        let session = StoredSession {
            expires_at: now_secs() + 3600,
            ..expired_session("0123456789abcdef0123456789abcdef")
        };
        let store = MemoryStore::with_secret(&serde_json::to_string(&session).expect("json"));
        let dir = TempDir::new().expect("tempdir");
        let mut sessions = manager(store, dir.path().join("device-id"));

        let outcome = sessions.restore(&config(&server)).expect("restore");
        let view = outcome.view.expect("view");
        assert_eq!(view.username, "user@example.com");
        assert!(outcome.notice.is_none());
        assert!(sessions.client().is_some());
    }

    #[test]
    fn expiring_session_refreshes_and_saves_new_tokens() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/token");
            then.status(200).json_body(json!({
                "access_token": "new-access",
                "refresh_token": "new-refresh",
                "expires_in": 7200
            }));
        });
        let store = MemoryStore::with_secret(
            &serde_json::to_string(&expired_session("0123456789abcdef0123456789abcdef"))
                .expect("json"),
        );
        let dir = TempDir::new().expect("tempdir");
        let mut sessions = manager(store.clone(), dir.path().join("device-id"));

        let outcome = sessions.restore(&config(&server)).expect("restore");
        assert!(outcome.view.is_some());
        let saved: StoredSession =
            serde_json::from_str(store.value().as_deref().expect("saved")).expect("json");
        assert_eq!(saved.access_token, "new-access");
        assert_eq!(saved.refresh_token, "new-refresh");
    }

    #[test]
    fn rejected_refresh_clears_the_session() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/token");
            then.status(400).json_body(json!({
                "error": "invalid_grant",
                "error_code": 4001,
                "error_description": "expired"
            }));
        });
        let store = MemoryStore::with_secret(
            &serde_json::to_string(&expired_session("0123456789abcdef0123456789abcdef"))
                .expect("json"),
        );
        let dir = TempDir::new().expect("tempdir");
        let mut sessions = manager(store.clone(), dir.path().join("device-id"));

        let error = sessions.restore(&config(&server)).expect_err("expired");
        assert!(error.expired);
        assert!(store.value().is_none(), "失效会话应从钥匙串清除");
        assert!(sessions.view().is_none());
    }

    #[test]
    fn offline_refresh_keeps_the_local_session() {
        let config = Config {
            auth_base: "http://127.0.0.1:1".to_owned(),
            drive_base: "http://127.0.0.1:1".to_owned(),
            ..Config::default()
        };
        let store = MemoryStore::with_secret(
            &serde_json::to_string(&expired_session("0123456789abcdef0123456789abcdef"))
                .expect("json"),
        );
        let dir = TempDir::new().expect("tempdir");
        let mut sessions = manager(store.clone(), dir.path().join("device-id"));

        let outcome = sessions.restore(&config).expect("restore");
        assert!(outcome.view.is_some());
        assert!(outcome.notice.is_some());
        assert!(store.value().is_some());
    }

    #[test]
    fn logout_clears_the_stored_secret() {
        let dir = TempDir::new().expect("tempdir");
        let store = MemoryStore::with_secret(
            &serde_json::to_string(&expired_session("0123456789abcdef0123456789abcdef"))
                .expect("json"),
        );
        let mut sessions = manager(store.clone(), dir.path().join("device-id"));

        sessions.logout().expect("logout");
        assert!(store.value().is_none());
        assert!(sessions.view().is_none());
    }

    #[test]
    fn remember_password_saves_credentials_in_the_separate_store() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let session_store = MemoryStore::default();
        let credentials = MemoryStore::default();
        let mut sessions = manager_with_credentials(
            session_store.clone(),
            credentials.clone(),
            dir.path().join("device-id"),
        );

        sessions
            .login(&config(&server), "user@example.com", "pass-1", None, true)
            .expect("login");
        let saved: StoredCredentials =
            serde_json::from_str(credentials.value().as_deref().expect("credentials"))
                .expect("json");
        assert_eq!(saved.username, "user@example.com");
        assert_eq!(saved.password, "pass-1");
        assert!(sessions.has_credentials());
        assert_eq!(
            sessions.remembered_username().as_deref(),
            Some("user@example.com")
        );
    }

    #[test]
    fn login_without_remember_clears_old_credentials() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let session_store = MemoryStore::default();
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "old@example.com".to_owned(),
                password: "old-pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            session_store,
            credentials.clone(),
            dir.path().join("device-id"),
        );

        sessions
            .login(&config(&server), "user@example.com", "pass-2", None, false)
            .expect("login");
        assert!(credentials.value().is_none());
        assert!(!sessions.has_credentials());
    }

    #[test]
    fn expired_session_auto_relogins_with_saved_credentials() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/token");
            then.status(400).json_body(json!({
                "error": "invalid_grant",
                "error_code": 4001,
                "error_description": "expired"
            }));
        });
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let session_store = MemoryStore::with_secret(
            &serde_json::to_string(&expired_session("0123456789abcdef0123456789abcdef"))
                .expect("json"),
        );
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "user@example.com".to_owned(),
                password: "pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            session_store.clone(),
            credentials.clone(),
            dir.path().join("device-id"),
        );

        let outcome = sessions.restore(&config(&server)).expect("auto relogin");
        assert!(outcome.view.is_some());
        assert!(outcome
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("自动")));
        let saved: StoredSession =
            serde_json::from_str(session_store.value().as_deref().expect("session")).expect("json");
        assert_eq!(saved.access_token, "fresh-access");
        assert!(credentials.value().is_some(), "自动重登不应清除密码");
    }

    #[test]
    fn startup_without_session_auto_relogins_when_credentials_are_saved() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "user@example.com".to_owned(),
                password: "pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            MemoryStore::default(),
            credentials,
            dir.path().join("device-id"),
        );

        let outcome = sessions.restore(&config(&server)).expect("auto login");
        let view = outcome.view.expect("view");
        assert_eq!(view.username, "user@example.com");
        assert!(sessions.client().is_some());
    }

    #[test]
    fn auto_relogin_captcha_stops_and_keeps_credentials() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200).json_body(json!({
                "captcha_token": "",
                "expires_in": 3600,
                "url": "https://mypikpak.com/verify"
            }));
        });
        let dir = TempDir::new().expect("tempdir");
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "user@example.com".to_owned(),
                password: "pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            MemoryStore::default(),
            credentials.clone(),
            dir.path().join("device-id"),
        );

        let error = sessions.restore(&config(&server)).expect_err("captcha");
        assert_eq!(
            error.captcha_url.as_deref(),
            Some("https://mypikpak.com/verify")
        );
        assert!(credentials.value().is_some());
    }

    #[test]
    fn playback_recovery_relogins_once_and_keeps_credentials() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "user@example.com".to_owned(),
                password: "pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            MemoryStore::default(),
            credentials.clone(),
            dir.path().join("device-id"),
        );

        let view = sessions.recover(&config(&server)).expect("recover");
        assert_eq!(view.username, "user@example.com");
        assert!(credentials.value().is_some());
        let second = sessions.recover(&config(&server)).expect_err("only once");
        assert!(second.expired);
    }

    #[test]
    fn saved_credentials_can_finish_a_captcha_without_retyping_the_password() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/auth/signin");
            then.status(200).json_body(json!({
                "access_token": "fresh-access",
                "refresh_token": "fresh-refresh",
                "expires_in": 3600,
                "sub": "user-1"
            }));
        });
        let dir = TempDir::new().expect("tempdir");
        let credentials = MemoryStore::with_secret(
            &serde_json::to_string(&StoredCredentials {
                version: CREDENTIALS_VERSION,
                username: "user@example.com".to_owned(),
                password: "pass".to_owned(),
            })
            .expect("json"),
        );
        let mut sessions = manager_with_credentials(
            MemoryStore::default(),
            credentials,
            dir.path().join("device-id"),
        );
        sessions.remembered = Some(StoredCredentials {
            version: CREDENTIALS_VERSION,
            username: "user@example.com".to_owned(),
            password: "pass".to_owned(),
        });
        let view = sessions
            .login_with_saved_captcha(&config(&server), "manual-token")
            .expect("retry");
        assert_eq!(view.username, "user@example.com");
    }

    #[test]
    fn expiring_the_session_keeps_the_saved_password() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let session_store = MemoryStore::default();
        let credentials = MemoryStore::default();
        let mut sessions = manager_with_credentials(
            session_store.clone(),
            credentials.clone(),
            dir.path().join("device-id"),
        );
        sessions
            .login(&config(&server), "user@example.com", "pass", None, true)
            .expect("login");

        sessions.expire().expect("expire");
        assert!(session_store.value().is_none());
        assert!(credentials.value().is_some());
        assert_eq!(
            sessions.remembered_username().as_deref(),
            Some("user@example.com")
        );
    }

    #[test]
    fn logout_also_clears_remembered_credentials() {
        let server = MockServer::start();
        signin_mock(&server);
        let dir = TempDir::new().expect("tempdir");
        let credentials = MemoryStore::default();
        let mut sessions = manager_with_credentials(
            MemoryStore::default(),
            credentials.clone(),
            dir.path().join("device-id"),
        );
        sessions
            .login(&config(&server), "user@example.com", "pass", None, true)
            .expect("login");

        sessions.logout().expect("logout");
        assert!(credentials.value().is_none());
        assert!(!sessions.has_credentials());
    }

    #[test]
    fn debug_never_prints_tokens_or_device_id() {
        let session = expired_session("0123456789abcdef0123456789abcdef");
        let text = format!("{session:?}");
        assert!(!text.contains("old-access"));
        assert!(!text.contains("old-refresh"));
        assert!(!text.contains("0123456789abcdef"));
    }

    #[test]
    fn debug_never_prints_the_saved_password() {
        let credentials = StoredCredentials {
            version: CREDENTIALS_VERSION,
            username: "user@example.com".to_owned(),
            password: "super-secret".to_owned(),
        };
        let text = format!("{credentials:?}");
        assert!(!text.contains("super-secret"));
        assert!(text.contains("user@example.com"));
    }
}
