//! PikPak 端点与客户端身份常量。
//!
//! 默认值照 rclone 的 PikPak 后端（MIT，`backend/pikpak`）的实际行为；
//! 端点可用 `MOCHI_PIKPAK_*` 环境变量覆盖，便于 mock 与接口变动时排查。

use std::env;

pub const DEFAULT_CLIENT_ID: &str = "YUMx5nI8ZU8Ap8pm";
pub const DEFAULT_CLIENT_VERSION: &str = "2.0.0";
pub const DEFAULT_PACKAGE_NAME: &str = "mypikpak.com";
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:129.0) Gecko/20100101 Firefox/129.0";

pub const DEFAULT_AUTH_BASE: &str = "https://user.mypikpak.com";
pub const DEFAULT_DRIVE_BASE: &str = "https://api-drive.mypikpak.com";

const PATH_SIGNIN: &str = "/v1/auth/signin";
const PATH_TOKEN: &str = "/v1/auth/token";
const PATH_CAPTCHA_INIT: &str = "/v1/shield/captcha/init";
const PATH_FILES: &str = "/drive/v1/files";
const PATH_RESOURCE_LIST: &str = "/drive/v1/resource/list";

/// 运行时配置：端点与客户端身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub auth_base: String,
    pub drive_base: String,
    pub client_id: String,
    pub client_version: String,
    /// 参与 captcha 签名的包名。
    pub package_name: String,
    pub user_agent: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auth_base: DEFAULT_AUTH_BASE.to_owned(),
            drive_base: DEFAULT_DRIVE_BASE.to_owned(),
            client_id: DEFAULT_CLIENT_ID.to_owned(),
            client_version: DEFAULT_CLIENT_VERSION.to_owned(),
            package_name: DEFAULT_PACKAGE_NAME.to_owned(),
            user_agent: DEFAULT_USER_AGENT.to_owned(),
        }
    }
}

impl Config {
    /// 从 `MOCHI_PIKPAK_*` 环境变量构造；未设置的字段保持默认值。
    pub fn from_env() -> Self {
        let mut config = Self::default();
        if let Some(value) = read_env("MOCHI_PIKPAK_AUTH_BASE") {
            config.auth_base = value;
        }
        if let Some(value) = read_env("MOCHI_PIKPAK_DRIVE_BASE") {
            config.drive_base = value;
        }
        if let Some(value) = read_env("MOCHI_PIKPAK_CLIENT_ID") {
            config.client_id = value;
        }
        if let Some(value) = read_env("MOCHI_PIKPAK_CLIENT_VERSION") {
            config.client_version = value;
        }
        if let Some(value) = read_env("MOCHI_PIKPAK_PACKAGE_NAME") {
            config.package_name = value;
        }
        if let Some(value) = read_env("MOCHI_PIKPAK_USER_AGENT") {
            config.user_agent = value;
        }
        config.auth_base = trim_base(&config.auth_base);
        config.drive_base = trim_base(&config.drive_base);
        config
    }

    pub fn signin_url(&self) -> String {
        join(&self.auth_base, PATH_SIGNIN)
    }

    pub fn token_url(&self) -> String {
        join(&self.auth_base, PATH_TOKEN)
    }

    pub fn captcha_init_url(&self) -> String {
        join(&self.auth_base, PATH_CAPTCHA_INIT)
    }

    pub fn files_url(&self) -> String {
        join(&self.drive_base, PATH_FILES)
    }

    pub fn file_url(&self, id: &str) -> String {
        format!("{}/{}", self.files_url(), id.trim())
    }

    pub fn file_action_url(&self, action: &str) -> String {
        format!("{}:{action}", self.files_url())
    }

    pub fn resource_list_url(&self) -> String {
        join(&self.drive_base, PATH_RESOURCE_LIST)
    }
}

fn read_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn trim_base(value: &str) -> String {
    value.trim().trim_end_matches('/').to_owned()
}

fn join(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_follow_the_official_layout() {
        let config = Config::default();
        assert_eq!(
            config.signin_url(),
            "https://user.mypikpak.com/v1/auth/signin"
        );
        assert_eq!(
            config.token_url(),
            "https://user.mypikpak.com/v1/auth/token"
        );
        assert_eq!(
            config.captcha_init_url(),
            "https://user.mypikpak.com/v1/shield/captcha/init"
        );
        assert_eq!(
            config.resource_list_url(),
            "https://api-drive.mypikpak.com/drive/v1/resource/list"
        );
        assert_eq!(
            config.file_url("f1"),
            "https://api-drive.mypikpak.com/drive/v1/files/f1"
        );
        assert_eq!(
            config.file_action_url("batchTrash"),
            "https://api-drive.mypikpak.com/drive/v1/files:batchTrash"
        );
    }

    #[test]
    fn trailing_slashes_are_trimmed() {
        let config = Config {
            auth_base: "http://127.0.0.1:1/".to_owned(),
            drive_base: "http://127.0.0.1:2//".to_owned(),
            ..Config::default()
        };
        assert_eq!(config.signin_url(), "http://127.0.0.1:1/v1/auth/signin");
        assert_eq!(config.files_url(), "http://127.0.0.1:2/drive/v1/files");
    }
}
