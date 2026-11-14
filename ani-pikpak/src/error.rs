//! 错误分类：调用方按类别决定重新登录、提示完成验证或重试。

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub enum Error {
    /// 登录态失效：access token / refresh token 被拒。
    Auth {
        reason: String,
    },
    /// 需要用户完成人机验证；`url` 为官方验证页面。
    Captcha {
        url: Option<String>,
        token: Option<String>,
    },
    /// 官方限流、配额或空间限制。
    RateLimited {
        reason: String,
    },
    Network(String),
    /// 响应结构与已知协议不符。
    ApiChanged(String),
    InvalidInput(String),
    DuplicateName,
    Api {
        code: i64,
        reason: String,
        message: String,
    },
    Other(String),
}

impl Error {
    pub fn is_captcha(&self) -> bool {
        matches!(self, Self::Captcha { .. })
    }

    pub fn is_auth(&self) -> bool {
        matches!(self, Self::Auth { .. })
    }

    /// 把官方错误负载映射为可处理的类别。
    pub fn from_api(code: i64, reason: &str, message: &str) -> Self {
        let description = if message.trim().is_empty() {
            format!("{reason}（code {code}）")
        } else {
            format!("{reason}（code {code}）：{message}")
        };
        match reason {
            "invalid_grant" | "unauthenticated" => Self::Auth {
                reason: description,
            },
            "captcha_invalid" => Self::Captcha {
                url: None,
                token: None,
            },
            "task_daily_create_limit_vip" | "file_space_not_enough" => Self::RateLimited {
                reason: description,
            },
            "file_duplicated_name" => Self::DuplicateName,
            "file_not_found" => {
                Self::InvalidInput("这个条目已不存在（可能在其它设备上被删除或移动了）".to_owned())
            }
            _ => Self::Api {
                code,
                reason: reason.to_owned(),
                message: message.to_owned(),
            },
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auth { reason } => write!(formatter, "认证失败：{reason}"),
            Self::Captcha { url: Some(url), .. } => {
                write!(formatter, "需要完成人机验证，请打开：{url}")
            }
            Self::Captcha { url: None, .. } => {
                write!(formatter, "需要完成人机验证，请重新登录")
            }
            Self::RateLimited { reason } => write!(formatter, "触发官方限制：{reason}"),
            Self::Network(reason) => write!(formatter, "网络错误：{reason}"),
            Self::ApiChanged(reason) => {
                write!(formatter, "接口响应无法识别（API 可能已变动）：{reason}")
            }
            Self::InvalidInput(reason) => write!(formatter, "参数无效：{reason}"),
            Self::DuplicateName => {
                write!(formatter, "这个名字已被同目录下的其他条目占用，请换一个")
            }
            Self::Api {
                code,
                reason,
                message,
            } => write!(formatter, "接口错误 {code} {reason}：{message}"),
            Self::Other(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_api_errors() {
        assert!(Error::from_api(4126, "invalid_grant", "expired").is_auth());
        assert!(Error::from_api(4002, "captcha_invalid", "").is_captcha());
        assert!(matches!(
            Error::from_api(11, "task_daily_create_limit_vip", "limit"),
            Error::RateLimited { .. }
        ));
        assert!(matches!(
            Error::from_api(3, "file_duplicated_name", ""),
            Error::DuplicateName
        ));
    }

    #[test]
    fn unknown_api_errors_keep_the_raw_payload() {
        match Error::from_api(4, "future_error", "detail") {
            Error::Api {
                code,
                reason,
                message,
            } => {
                assert_eq!(code, 4);
                assert_eq!(reason, "future_error");
                assert_eq!(message, "detail");
            }
            other => panic!("应归为 Api，实际是 {other:?}"),
        }
    }
}
