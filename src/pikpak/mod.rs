//! PikPak 账号会话与播放取链编排：设备 id、令牌、登录与恢复。
//!
//! 底层登录、磁力解析、秒传与文件详情由 `mocchi-pikpak` crate 完成。

pub mod playback;
pub mod session;
pub mod stream;
pub mod worker;
