use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// 服务端限流；`retry_after` 来自 `Retry-After`，单位秒。
    RateLimited { retry_after: Option<u64> },
    /// 本次搜索的整体时间预算已用完。
    Timeout,
    /// 其他非 2xx 响应。
    Http { status: u16 },
    /// 连接失败、超时、读响应失败。
    Network(String),
    /// RSS / 种子内容无法解析。
    Parse(String),
}

impl SourceError {
    pub fn message(&self) -> String {
        match self {
            Self::RateLimited {
                retry_after: Some(seconds),
            } => format!("资源服务请求过快，请 {seconds} 秒后重试"),
            Self::RateLimited { retry_after: None } => "资源服务请求过快，请稍后重试".to_owned(),
            Self::Timeout => "资源搜索超时".to_owned(),
            Self::Http { status } => format!("资源服务返回 HTTP {status}"),
            Self::Network(reason) => format!("资源服务连接失败：{reason}"),
            Self::Parse(reason) => format!("资源数据解析失败：{reason}"),
        }
    }

    /// 是否是站点要求先完成浏览器 / 验证码挑战的失败。
    pub fn requires_verification(&self) -> bool {
        matches!(self, Self::Parse(reason)
            if reason.contains("验证码") || reason.contains("需要浏览器验证"))
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for SourceError {}
