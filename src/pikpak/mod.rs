//! PikPak 账号会话：设备 id、令牌持久化、登录与恢复。
//!
//! 只负责账号层；磁力秒传与取链仍由 `ani-pikpak` crate 完成。

pub mod session;
pub mod worker;
