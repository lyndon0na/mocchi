<p align="center">
  <img src="assets/icon.svg" width="84" height="84" alt="Mocchi">
</p>

<h1 align="center">Mocchi</h1>

<p align="center">
  <strong>为 Linux / Wayland 打造的原生追番桌面。</strong><br>
  从 Bangumi 发现作品，到找源、播放、缓存和进度回写，都在同一个窗口里完成。
</p>

<p align="center">
  <a href="https://github.com/lyndon0na/mocchi/releases/tag/v0.1.0"><img alt="Version 0.1.0" src="https://img.shields.io/badge/version-0.1.0-yellow"></a>
  <img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue">
  <img alt="Linux / Wayland" src="https://img.shields.io/badge/platform-Linux%20%2F%20Wayland-lightgrey">
  <img alt="Rust 2021 + Qt 6" src="https://img.shields.io/badge/Rust-2021%20%2B%20Qt%206-orange">
  <img alt="Vibe coding" src="https://img.shields.io/badge/vibe-coding-ff69b4">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/continue-dark.webp">
    <img src="docs/screenshots/continue-light.webp" alt="Mocchi 继续观看页；浅色与深色主题随系统切换" width="100%">
  </picture>
</p>

## 概览

Mocchi 是一款为 Linux 和 Wayland 打造的原生追番客户端：用 Bangumi 管理追番进度，聚合多个资源站找番，内置播放器直接观看，还能下载缓存、写回评分与短评。界面清爽、响应迅速，和桌面环境融为一体。

> **Mocchi 是一个 vibe coding 项目。** 代码、界面与文档都在 AI 的辅助下快速迭代，功能优先、持续打磨；欢迎通过 Issue 和 PR 一起把它变得更好。

### 你能用它做什么

- **追番管理**：在应用内完成探索、搜索、收藏、详情查看、剧集进度、评分与短评回写；新番更新表汇总每周在播动画，放送日历与观看历史自动生成待看列表。
- **多源聚合与智能选源**：支持 AniBT、AnimeGarden、Mikan、动漫花园、Nyaa，并兼容 Kazumi 规则与 Animeko 订阅；磁力优先尝试 PikPak 秒传，失败自动回退 BT；流媒体线路按实测码率与失败记录动态评分，优先选择更稳的线路。
- **内置弹幕**：直连 Bilibili 与巴哈姆特動畫瘋，按番剧与集数自动匹配；支持按集手动匹配、搜索并选择作品标题、时间偏移、样式、屏蔽词与本地缓存，观看氛围拉满。
- **下载与缓存**：BT 按需下载当前集，退出播放器后继续后台下载、续传和做种；支持带宽限制与 peer 黑名单。
- **原生桌面体验**：KDE Wayland 标题栏跟随封面或视频氛围色，系统浅色 / 深色主题即时切换，登录凭据保存在系统钥匙串。
- **Anime4K 超分**：内置 Anime4K 画质增强，无需额外安装 mpv 着色器。

更多功能见 [`docs/features.md`](docs/features.md)。

## 界面

| 探索 · 浅色 | 探索 · 深色 |
| :---: | :---: |
| [![探索页（浅色）](docs/screenshots/explore-light.webp)](docs/screenshots/explore-light.webp) | [![探索页（深色）](docs/screenshots/explore-dark.webp)](docs/screenshots/explore-dark.webp) |
| **作品详情 · 浅色** | **作品详情 · 深色** |
| [![作品详情（浅色）](docs/screenshots/subject-light.webp)](docs/screenshots/subject-light.webp) | [![作品详情（深色）](docs/screenshots/subject-dark.webp)](docs/screenshots/subject-dark.webp) |

### 播放器

<p align="center">
  <a href="docs/screenshots/player.webp"><img src="docs/screenshots/player.webp" alt="Mocchi 内嵌播放器" width="100%"></a>
</p>

## 安装与运行

当前版本 `0.1.0`。从 [GitHub Release](https://github.com/lyndon0na/mocchi/releases/tag/v0.1.0) 下载 `.flatpak` 安装包后：

```sh
flatpak install --user ./mocchi-0.1.0.flatpak
flatpak run io.github.lyndon0na.Mocchi
```

Flatpak 本地构建与权限说明见 [`docs/flatpak.md`](docs/flatpak.md)。

从源码运行需要 Rust 2021、Qt 6、libmpv、Wayland 开发库和 `mold`（或 `lld`），完整依赖与编解码器配置见 [`docs/configuration.md`](docs/configuration.md)：

```sh
cargo build --workspace
./target/debug/mocchi
```

## 文档

- 使用：[功能清单](docs/features.md) · [播放与超分](docs/playback.md) · [弹幕](docs/danmaku.md) · [资源搜索](docs/resources.md) · [BT](docs/bt.md) · [PikPak](docs/pikpak.md) · [Bangumi](docs/bangumi.md)
- 开发：[构建与运行](docs/configuration.md) · [架构](docs/architecture.md) · [验证](docs/verification.md) · [界面测试](docs/ui-testing.md) · [Flatpak](docs/flatpak.md) · [路线图](docs/roadmap.md)

## 已知限制

- 仅支持 Linux + Wayland，当前在 KDE Plasma Wayland（KWin）上验证；X11 尚未支持。
- PikPak 需要用户自己的账号；Kazumi 规则与 Animeko 订阅由用户提供，需要人工验证码的页面可能无法播放。
- 弹幕来自 Bilibili 与巴哈姆特動畫瘋的公开接口，可能受风控、地区网络或字段变化影响；特别篇与部分台译标题需要手动匹配或手动选择标题。

## 许可

本项目以 [GPL-3.0-or-later](LICENSE) 发布，第三方许可见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)。

## 致谢

感谢以下开源项目与服务：

- **数据与内容**：[Bangumi](https://bgm.tv/) 及 [bangumi-data](https://github.com/bangumi-data/bangumi-data)、[@wan0ge/bangumi-data](https://github.com/wan0ge/bangumi-data)；弹幕数据来自 Bilibili 与巴哈姆特動畫瘋的公开接口；规则与订阅格式来自 [Kazumi](https://github.com/Predidit/Kazumi) 与 [Animeko](https://github.com/open-ani/animeko)。
- **资源索引与流媒体**：AniBT、AnimeGarden、[Mikan Project](https://mikanani.me/)、[動漫花園](https://share.dmhy.org/)、[Nyaa](https://nyaa.si/)。
- **播放与渲染**：[mpv](https://mpv.io/) / libmpv、[FFmpeg](https://ffmpeg.org/)、[libass](https://github.com/libass/libass)、[libplacebo](https://github.com/haasn/libplacebo)、[Anime4K](https://github.com/bloc97/Anime4K)。
- **BT 下载**：[rqbit](https://github.com/ikatson/rqbit)。
- **界面与语言绑定**：[Qt 6](https://www.qt.io/)、[KDE](https://kde.org/)、[cxx-qt](https://github.com/KDAB/cxx-qt)。
- **PikPak 与接口参考**：[rclone](https://github.com/rclone/rclone)、pikpaktui、pikpak-kotlin。
- **其他组件**：wl-proxy、[wayland-protocols](https://gitlab.freedesktop.org/wayland/wayland-protocols)、[Tabler Icons](https://github.com/tabler/tabler-icons)、Bangumi [frontend](https://github.com/bangumi/frontend)。

## 免责声明

Mocchi 不提供或托管视频内容，也不隶属于 Bangumi、PikPak 或各资源索引站；请遵守当地法律法规及内容源站条款。
