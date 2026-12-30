use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DanmakuError {
    /// 服务端限流；`retry_after` 来自 `Retry-After`，单位秒。
    RateLimited { retry_after: Option<u64> },
    /// 非 2xx 响应。
    Http { status: u16 },
    /// 连接失败、超时或读响应失败。
    Network(String),
    /// 响应内容无法解析。
    Parse(String),
    /// 没有找到合适的匹配。
    NotFound(String),
    /// 当前不支持的内容（如特别篇）。
    Unsupported(String),
    /// 匹配到了，但没有可显示的弹幕。
    Empty(String),
    /// 跨来源合并操作（如候选标题搜索）中两个来源都失败。
    AllFailed { bilibili: String, bahamut: String },
}

impl DanmakuError {
    pub fn message(&self) -> String {
        match self {
            Self::RateLimited {
                retry_after: Some(seconds),
            } => format!("弹幕服务请求过快，请 {seconds} 秒后重试"),
            Self::RateLimited { retry_after: None } => "弹幕服务请求过快，请稍后重试".to_owned(),
            Self::Http { status: 412 } => "弹幕服务触发风控（HTTP 412），请稍后再试".to_owned(),
            Self::Http { status: 403 } => "弹幕服务拒绝访问（HTTP 403）".to_owned(),
            Self::Http { status } => format!("弹幕服务返回 HTTP {status}"),
            Self::Network(reason) => format!("弹幕服务连接失败：{reason}"),
            Self::Parse(reason) => format!("弹幕数据解析失败：{reason}"),
            Self::NotFound(reason) | Self::Unsupported(reason) | Self::Empty(reason) => {
                reason.clone()
            }
            Self::AllFailed { bilibili, bahamut } => {
                format!("Bilibili：{bilibili}；巴哈姆特：{bahamut}")
            }
        }
    }
}

impl fmt::Display for DanmakuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for DanmakuError {}
