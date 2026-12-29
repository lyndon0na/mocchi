//! PikPak 的窄封装：认证、磁力解析、秒传、文件详情与播放取链。
//!
//! 边界：
//! - 不提供网盘浏览、离线任务、下载管理、分享或上传；
//! - 不持久化令牌，也不碰钥匙串；设备 id 与令牌由调用方保存；
//! - 测试只使用 mock，不访问真实账号。

mod captcha;
pub mod config;
mod drive;
pub mod error;
mod http;

pub mod auth;
pub mod media;
pub mod resource;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde_json::Value;

use captcha::CaptchaSource;
use http::HttpClient;

pub use captcha::generate_device_id;
pub use config::Config;
pub use error::{Error, Result};

pub use auth::{LoginOutcome, TokenPair};
pub use media::{FileInfo, MediaStream, NoLinkReason, PlayOption, PlayReason};
pub use resource::{
    normalize_magnet, sanitize_drive_name, InstantSave, MagnetFile, MagnetListing,
    MAX_MAGNET_FILES, MAX_NAME_BYTES,
};

/// 已登录的 PikPak 客户端。
///
/// 业务请求会自动携带 captcha；captcha 被拒时重取一次，access token 过期
/// （或被 401 拒绝）时用 refresh token 刷新一次。
pub struct PikPakClient {
    config: Config,
    device_id: String,
    user_id: String,
    http: HttpClient,
    captcha: CaptchaSource,
    tokens: Mutex<TokenPair>,
    folders: Mutex<HashMap<String, CachedFolder>>,
}

const FOLDER_TTL: Duration = Duration::from_secs(30 * 60);

struct CachedFolder {
    id: String,
    at: Instant,
}

impl PikPakClient {
    /// 用户名 + 密码登录，返回可直接发业务请求的客户端。
    pub fn sign_in(
        config: Config,
        device_id: &str,
        username: &str,
        password: &str,
        manual_captcha: Option<&str>,
    ) -> Result<Self> {
        let outcome = auth::sign_in(&config, device_id, username, password, manual_captcha)?;
        Self::from_tokens(config, device_id, &outcome.user_id, outcome.tokens)
    }

    /// 用已有令牌构造客户端，不做网络 I/O。
    pub fn from_tokens(
        config: Config,
        device_id: &str,
        user_id: &str,
        tokens: TokenPair,
    ) -> Result<Self> {
        let device_id = device_id.trim();
        if device_id.is_empty() {
            return Err(Error::InvalidInput(
                "设备 id 不能为空；先用 generate_device_id() 生成并持久化".to_owned(),
            ));
        }
        if tokens.access_token.trim().is_empty() {
            return Err(Error::InvalidInput("access token 为空".to_owned()));
        }
        let user_id = if user_id.trim().is_empty() {
            auth::user_id_from_jwt(&tokens.access_token).unwrap_or_default()
        } else {
            user_id.trim().to_owned()
        };
        let http = HttpClient::new(config.clone(), device_id);
        let captcha = CaptchaSource::new(config.clone(), http.clone());
        Ok(Self {
            config,
            device_id: device_id.to_owned(),
            user_id,
            http,
            captcha,
            tokens: Mutex::new(tokens),
            folders: Mutex::new(HashMap::new()),
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    pub fn tokens(&self) -> TokenPair {
        self.tokens
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// 已确认存在的目录 id；同一进程内连续播放不必反复列根目录。
    pub(crate) fn cached_folder(&self, parent_id: &str, name: &str) -> Option<String> {
        let key = folder_key(parent_id, name);
        let mut folders = self
            .folders
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        folders.retain(|_, folder| folder.at.elapsed() < FOLDER_TTL);
        folders.get(&key).map(|folder| folder.id.clone())
    }

    pub(crate) fn remember_folder(&self, parent_id: &str, name: &str, id: &str) {
        let key = folder_key(parent_id, name);
        let mut folders = self
            .folders
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        folders.insert(
            key,
            CachedFolder {
                id: id.to_owned(),
                at: Instant::now(),
            },
        );
    }

    /// 丢掉某个目录的缓存 id；目录被外部删除或移动后调用。
    pub fn forget_folder(&self, parent_id: &str, name: &str) {
        self.folders
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&folder_key(parent_id, name));
    }

    /// 立即刷新令牌并更新客户端内部状态。
    pub fn refresh_tokens(&self) -> Result<TokenPair> {
        let refresh_token = {
            let tokens = self
                .tokens
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            tokens.refresh_token.clone()
        };
        let refreshed =
            auth::refresh_with(&self.config, &self.http, &self.captcha, &refresh_token)?;
        let mut tokens = self
            .tokens
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *tokens = refreshed.clone();
        Ok(refreshed)
    }

    pub(crate) fn request_json<T: DeserializeOwned>(
        &self,
        method: http::HttpMethod,
        url: &str,
        body: Option<&Value>,
    ) -> Result<T> {
        self.retry(|| {
            let action = http::action_for(method.as_str(), url);
            let captcha = self.captcha.acquire(&action, None, Some(&self.user_id))?;
            let access = self.access_token()?;
            self.http.call_json(
                method,
                url,
                body,
                Some(&access),
                Some(captcha.token.as_str()).filter(|token| !token.trim().is_empty()),
            )
        })
    }

    pub(crate) fn request_no_response(
        &self,
        method: http::HttpMethod,
        url: &str,
        body: Option<&Value>,
    ) -> Result<()> {
        self.retry(|| {
            let action = http::action_for(method.as_str(), url);
            let captcha = self.captcha.acquire(&action, None, Some(&self.user_id))?;
            let access = self.access_token()?;
            self.http.call_no_response(
                method,
                url,
                body,
                Some(&access),
                Some(captcha.token.as_str()).filter(|token| !token.trim().is_empty()),
            )
        })
    }

    fn access_token(&self) -> Result<String> {
        let tokens = self
            .tokens
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if tokens.should_refresh() && !tokens.refresh_token.trim().is_empty() {
            return self.refresh_tokens().map(|tokens| tokens.access_token);
        }
        if tokens.access_token.trim().is_empty() {
            return Err(Error::Auth {
                reason: "access token 为空".to_owned(),
            });
        }
        Ok(tokens.access_token)
    }

    fn retry<T>(&self, mut run: impl FnMut() -> Result<T>) -> Result<T> {
        match run() {
            Err(error) if error.is_captcha() => {
                self.captcha.invalidate();
                run()
            }
            Err(error) if error.is_auth() => {
                self.refresh_tokens()?;
                run()
            }
            other => other,
        }
    }
}

fn folder_key(parent_id: &str, name: &str) -> String {
    format!("{}\u{0}{}", parent_id.trim(), name.trim())
}

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn client() -> PikPakClient {
        PikPakClient::from_tokens(
            Config::default(),
            "0123456789abcdef0123456789abcdef",
            "user-1",
            TokenPair {
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: now_secs() + 3600,
            },
        )
        .expect("构造测试客户端")
    }

    #[test]
    fn retry_reacquires_captcha_once() {
        let client = client();
        let calls = Cell::new(0);
        let value = client
            .retry(|| {
                calls.set(calls.get() + 1);
                if calls.get() == 1 {
                    Err(Error::Captcha {
                        url: None,
                        token: None,
                    })
                } else {
                    Ok(7)
                }
            })
            .expect("第二次应成功");
        assert_eq!(value, 7);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn from_tokens_requires_device_and_access() {
        let tokens = TokenPair {
            access_token: "a".to_owned(),
            refresh_token: "r".to_owned(),
            expires_at: 0,
        };
        assert!(matches!(
            PikPakClient::from_tokens(Config::default(), "", "u", tokens.clone()),
            Err(Error::InvalidInput(_))
        ));
        let empty = TokenPair {
            access_token: " ".to_owned(),
            ..tokens
        };
        assert!(matches!(
            PikPakClient::from_tokens(Config::default(), "device", "u", empty),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn client_can_move_to_a_worker_thread() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PikPakClient>();
    }
}
