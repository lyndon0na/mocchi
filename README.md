<img src="assets/icon.svg" width="64" height="64" alt="">

# ani-qt

Linux 原生番剧客户端：Bangumi 管理番剧，BT 与 PikPak 秒传提供资源。
技术栈与 kichi 一致：Rust + cxx-qt/QML + 进程内 libmpv + Wayland 原生 subsurface。

当前已完成播放器骨架（M0/M2）、Bangumi 番剧管理（M1）、PikPak 底层 crate
（M3）、BT 按需串流（M4）、设置页 / PikPak 账号会话（M5-1）与 PikPak 秒传
取链接入播放（M5-2）；下一步是 M6 打包。

## 快速开始

Fedora 依赖：

```sh
sudo dnf install rust cargo gcc gcc-c++ cmake mpv-devel wayland-devel \
    pkgconf-pkg-config qt6-qtbase-devel qt6-qtdeclarative-devel \
    kf6-qqc2-desktop-style
cargo build
./target/debug/ani-qt [视频路径] [外挂字幕路径]
```

Fedora 自带的 `ffmpeg-free` 不含 H.264 / HEVC 等解码器；完整编解码器、Toolbx
构建、单测与调试变量见 [`docs/configuration.md`](docs/configuration.md)。

## 文档

| 文档 | 内容 |
| --- | --- |
| [`docs/features.md`](docs/features.md) | 完整功能清单与 Anime4K |
| [`docs/bangumi.md`](docs/bangumi.md) | Bangumi 登录、放送时刻、已看、收藏与评分 |
| [`docs/playback.md`](docs/playback.md) | 内嵌播放器、字幕、进度续播、连播与快捷键 |
| [`docs/resources.md`](docs/resources.md) | 选集搜源与自动选源 |
| [`docs/pikpak.md`](docs/pikpak.md) | PikPak 账号、秒传优先与 BT 回退 |
| [`docs/bt.md`](docs/bt.md) | BT 播放、后台下载与缓存 |
| [`docs/configuration.md`](docs/configuration.md) | 构建、运行、测试、环境变量与桌面文件 |
| [`docs/architecture.md`](docs/architecture.md) | 分层、线程模型、数据流与持久化 |
| [`docs/verification.md`](docs/verification.md) | 测试与真机验证边界 |
| [`docs/roadmap.md`](docs/roadmap.md) | 里程碑与后续计划 |

独立 crate：

- [`ani-pikpak/README.md`](ani-pikpak/README.md)：磁力解析、秒传与播放直链
- [`ani-bt/README.md`](ani-bt/README.md)：librqbit 按需串流与本地 Range 服务
- [`ani-source/README.md`](ani-source/README.md)：多站 RSS 聚合与排序

## 功能亮点

- 同一窗口内播放本地视频，支持外挂字幕、音轨 / 字幕轨切换、字幕样式、章节与
  全屏
- Bangumi 探索 / 搜索 / 收藏 / 详情 / 剧集，支持已看、收藏分类、评分与短评写回
- 点某一集自动聚合 AniBT、动漫花园、Mikan、Nyaa 搜源并开播
- 磁力优先 PikPak 秒传取链，未登录、无缓存或失败时自动回退 BT
- BT 合集按当前集选片，退出播放器自动转后台下载，支持续传、补齐与缓存管理
- 播放进度、音量、静音、倍速与字幕样式会记住；支持 90% 自动已看与 5 秒连播
- 内置 Anime4K v4.0.1 三档超分，无需另装 mpv 着色器
- 首页按窗口宽度自适应，聚合同一季度的待看、等更新与继续观看
- 界面跟随系统浅色 / 深色模式，KDE Plasma Wayland 真机验证

完整清单见 [`docs/features.md`](docs/features.md)。

## 平台

当前只支持 Wayland；X11 未实现。内嵌播放需要合成器支持 `linux-dmabuf` /
`viewporter`，缺失时回退 shm。

## 路线

M0–M5 与后续的下载、PikPak 串流、首页改版等迭代已完成，M6 打包待做。完整
里程碑见 [`docs/roadmap.md`](docs/roadmap.md)。

## 验证

单元测试使用 mock / 临时目录，不访问真实 Bangumi、PikPak 账号或外网 tracker。
真实账号、真实磁力与 KDE Wayland 真机验证仍需手动完成，详见
[`docs/verification.md`](docs/verification.md)。
