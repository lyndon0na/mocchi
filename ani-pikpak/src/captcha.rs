//! 人机验证（captcha）令牌：申请、签名、缓存。
//!
//! 算法与元数据字段照 rclone `backend/pikpak/helper.go`（MIT）的实测行为：
//! 每个业务请求都带 `x-captcha-token`；登录 action 是
//! `POST:/v1/auth/signin`，其 meta 只带用户名，其他 action 带设备签名。

use std::collections::HashMap;
use std::sync::Mutex;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use crate::http::{HttpClient, HttpMethod};
use crate::{now_millis, now_secs, Config, Error, Result};

pub(crate) const ACTION_SIGNIN: &str = "POST:/v1/auth/signin";
pub(crate) const ACTION_TOKEN: &str = "POST:/v1/auth/token";

const DEVICE_ID_TEMPLATE: &str = "xxxxxxxxxxxx4xxxyxxxxxxxxxxxxxxx";

const MD5_SALTS: [&str; 15] = [
    "C9qPpZLN8ucRTaTiUMWYS9cQvWOE",
    "+r6CQVxjzJV6LCV",
    "F",
    "pFJRC",
    "9WXYIDGrwTCz2OiVlgZa90qpECPD6olt",
    "/750aCr4lm/Sly/c",
    "RB+DT/gZCrbV",
    "",
    "CyLsf7hdkIRxRm215hl",
    "7xHvLi2tOYP0Y92b",
    "ZGTXXxu8E/MIWaEDB+Sm/",
    "1UI3",
    "E7fP5Pfijd+7K+t6Tg/NhuLq0eEUVChpJSkrKxpO",
    "ihtqpG6FMt65+Xk+tWUH2",
    "NhXXU9rg4XXdzo7u5o",
];

/// 生成 32 位十六进制设备 id（与官方 Web 客户端同构）。
///
/// 设备 id 不是密钥，但应当在多次启动间保持不变；调用方负责持久化。
pub fn generate_device_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // 极端情况下系统随机源不可用：用时间与进程号兜底，仍保证形状合法。
        let seed = (now_millis() as u128) ^ ((std::process::id() as u128) << 64);
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = seed.rotate_left((index * 7) as u32) as u8 ^ (index as u8).wrapping_mul(37);
        }
    }
    let mut nibbles = bytes.iter().flat_map(|byte| [byte >> 4, byte & 0x0f]);
    let mut id = String::with_capacity(32);
    for template in DEVICE_ID_TEMPLATE.chars() {
        let nibble = nibbles.next().unwrap_or(0);
        id.push(match template {
            'x' => hex_digit(nibble),
            'y' => hex_digit((nibble & 3) | 8),
            other => other,
        });
    }
    id
}

fn hex_digit(value: u8) -> char {
    char::from_digit(u32::from(value), 16).unwrap_or('0')
}

/// 计算 captcha 签名：`1.` + 15 轮加盐 md5。
pub(crate) fn captcha_sign(config: &Config, device_id: &str, timestamp_ms: u64) -> String {
    let mut text = format!(
        "{}{}{}{}{}",
        config.client_id, config.client_version, config.package_name, device_id, timestamp_ms
    );
    for salt in MD5_SALTS {
        text = md5_hex(&format!("{text}{salt}"));
    }
    format!("1.{text}")
}

fn md5_hex(text: &str) -> String {
    let digest = Md5::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone)]
pub(crate) struct CaptchaToken {
    pub(crate) token: String,
    pub(crate) url: Option<String>,
    pub(crate) expires_at: Option<i64>,
}

impl CaptchaToken {
    fn is_usable(&self) -> bool {
        if self.token.trim().is_empty() {
            return false;
        }
        self.expires_at
            .map(|expiry| expiry > now_secs() + 10)
            .unwrap_or(true)
    }
}

#[derive(Serialize)]
struct InitRequest<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    captcha_token: Option<&'a str>,
    client_id: &'a str,
    device_id: &'a str,
    meta: InitMeta<'a>,
}

#[derive(Serialize)]
struct InitMeta<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    captcha_sign: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    package_name: Option<&'a str>,
}

#[derive(Deserialize)]
struct InitResponse {
    #[serde(default)]
    captcha_token: Option<String>,
    #[serde(default)]
    expires_in: i64,
    #[serde(default)]
    url: Option<String>,
}

/// 按 action 缓存 captcha 令牌；过期或失效后重新申请。
pub(crate) struct CaptchaSource {
    http: HttpClient,
    config: Config,
    cached: Mutex<HashMap<String, CaptchaToken>>,
    init_lock: Mutex<()>,
}

impl CaptchaSource {
    pub(crate) fn new(config: Config, http: HttpClient) -> Self {
        Self {
            http,
            config,
            cached: Mutex::new(HashMap::new()),
            init_lock: Mutex::new(()),
        }
    }

    pub(crate) fn acquire(
        &self,
        action: &str,
        username: Option<&str>,
        user_id: Option<&str>,
    ) -> Result<CaptchaToken> {
        let previous = {
            let mut cache = self
                .cached
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let previous = cache.remove(action);
            cache.retain(|_, token| token.is_usable());
            if let Some(token) = previous.as_ref().filter(|token| token.is_usable()) {
                cache.insert(action.to_owned(), token.clone());
                return Ok(token.clone());
            }
            previous.filter(|token| !token.token.trim().is_empty())
        };

        // 同一 action 首次并发请求只申请一次；后来的线程等它写入缓存后直接复用。
        let _init = self
            .init_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        {
            let cache = self
                .cached
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(token) = cache.get(action).filter(|token| token.is_usable()) {
                return Ok(token.clone());
            }
        }
        let token = self.init(action, username, user_id, previous.as_ref())?;
        let mut cache = self
            .cached
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.insert(action.to_owned(), token.clone());
        Ok(token)
    }

    pub(crate) fn invalidate(&self) {
        let mut cache = self
            .cached
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        cache.clear();
    }

    fn init(
        &self,
        action: &str,
        username: Option<&str>,
        user_id: Option<&str>,
        previous: Option<&CaptchaToken>,
    ) -> Result<CaptchaToken> {
        let timestamp_ms = now_millis();
        let timestamp = timestamp_ms.to_string();
        let device_id = self.http.device_id().to_owned();
        let sign =
            (action != ACTION_SIGNIN).then(|| captcha_sign(&self.config, &device_id, timestamp_ms));

        let meta = if action == ACTION_SIGNIN {
            InitMeta {
                username,
                user_id: None,
                captcha_sign: None,
                timestamp: None,
                client_version: None,
                package_name: None,
            }
        } else {
            InitMeta {
                username: None,
                user_id,
                captcha_sign: sign.as_deref(),
                timestamp: Some(&timestamp),
                client_version: Some(&self.config.client_version),
                package_name: Some(&self.config.package_name),
            }
        };

        let request = InitRequest {
            action,
            captcha_token: previous
                .map(|token| token.token.as_str())
                .filter(|token| !token.trim().is_empty()),
            client_id: &self.config.client_id,
            device_id: &device_id,
            meta,
        };
        let body = serde_json::to_value(&request)
            .map_err(|error| Error::ApiChanged(format!("无法编码验证请求：{error}")))?;
        let response: InitResponse = self.http.call_json(
            HttpMethod::Post,
            &self.config.captcha_init_url(),
            Some(&body),
            None,
            None,
        )?;

        let expires_at = (response.expires_in > 0).then(|| now_secs() + response.expires_in);
        Ok(CaptchaToken {
            token: response.captcha_token.unwrap_or_default(),
            url: response.url.filter(|url| !url.trim().is_empty()),
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_id_has_expected_shape() {
        let id = generate_device_id();
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(&id[12..13], "4");
        let y = u32::from_str_radix(&id[16..17], 16).unwrap_or(0);
        assert!((8..=15).contains(&y), "y 位最高位必须为 1");
    }

    #[test]
    fn sign_is_deterministic_and_matches_the_port() {
        let config = Config::default();
        let device = "0123456789abcdef0123456789abcdef";
        let first = captcha_sign(&config, device, 1_700_000_000_000);
        let second = captcha_sign(&config, device, 1_700_000_000_000);
        assert_eq!(first, second);
        assert_eq!(first, "1.81abef7a2a707b5e3bcb06b976d800c3");
    }
}
