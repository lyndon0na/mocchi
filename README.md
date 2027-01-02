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
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/continue-dark.webp">
    <img src="docs/screenshots/continue-light.webp" alt="Mocchi 继续观看页；浅色与深色主题随系统切换" width="100%">
  </picture>
</p>

## 概览

Mocchi 是一款仅面向 Linux + Wayland 的 Bangumi 追番客户端。界面使用 Qt Quick，业务层使用 Rust，播放由进程内 libmpv 承担；视频经 Wayland subsurface 直接合成。

- **Bangumi**：探索、搜索、收藏、详情、剧集进度、评分与短评回写；新番更新表汇总每周全部在播动画；放送日历与观看历史共同生成待看列表。
- **多源与播放**：聚合 AniBT、AnimeGarden、Mikan、动漫花园、Nyaa，并支持 Kazumi 规则与 Animeko 订阅；磁力优先 PikPak 秒传，失败回退 BT；流媒体线路按实测码率与失败记录动态评分，播放使用内嵌 libmpv 与 Anime4K。
- **弹幕**：直连 Bilibili 与巴哈姆特動畫瘋，按 Bangumi 条目与集数自动匹配（优先 `bangumi-data` 站点映射）；两个来源可独立开关，同时开启时并行请求、汇总显示并去重；支持按集手动匹配、搜索并手动选择作品标题（按条目记忆）、时间偏移、样式、屏蔽词与本地缓存，不依赖弹弹play开放平台 AppId。详见 [`docs/danmaku.md`](docs/danmaku.md)。
- **下载与缓存**：BT 按需下载当前集，退出播放器后继续后台下载、续传和做种；支持带宽限制与 peer 黑名单。
- **桌面体验**：KDE Wayland 标题栏跟随封面或视频氛围色，系统浅色 / 深色即时切换，登录凭据保存在系统钥匙串。

完整功能见 [`docs/features.md`](docs/features.md)。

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

从源码运行需要 Rust 2021、Qt 6、libmpv、Wayland 开发库和 `mold`（或 `lld`）；依赖与编解码器配置见 [`docs/configuration.md`](docs/configuration.md)。在项目 Toolbox 中：

```sh
toolbox run -c <项目容器名> -- cargo build --workspace
toolbox run -c <项目容器名> -- ./target/debug/mocchi
```

## 文档

- 使用：[功能清单](docs/features.md) · [播放与超分](docs/playback.md) · [弹幕](docs/danmaku.md) · [资源搜索](docs/resources.md) · [BT](docs/bt.md) · [PikPak](docs/pikpak.md) · [Bangumi](docs/bangumi.md)
- 开发：[构建与运行](docs/configuration.md) · [架构](docs/architecture.md) · [验证](docs/verification.md) · [界面测试](docs/ui-testing.md) · [Flatpak](docs/flatpak.md) · [路线图](docs/roadmap.md)

## 项目结构

```text
src/、qml/    Rust 业务层与 QML 界面
cpp/          Wayland subsurface、libmpv 嵌入与平台集成
crates/       mocchi-{bt,danmaku,pikpak,source,xdg,sniff}
third_party/  librqbit 9.1.0 + PeerFilter 补丁
```

`mocchi-bt`、`mocchi-pikpak`、`mocchi-source` 和 `mocchi-xdg` 为独立业务库，不依赖 QML；`mocchi-sniff` 是按需启动的 WebEngine helper。`librqbit` 通过根 `Cargo.toml` 的 `[patch.crates-io]` 接入，补丁说明见 [`third_party/librqbit/MOCHI_PATCH.md`](third_party/librqbit/MOCHI_PATCH.md)。

## 验证

```sh
toolbox run -c <项目容器名> -- cargo test --workspace
```

测试使用 mock 与临时目录，不访问真实账号、磁力或 tracker。需要点击、键盘输入或真实 Wayland 合成器行为的界面测试按 [`docs/ui-testing.md`](docs/ui-testing.md) 使用 `agent-kwin` 的隔离虚拟 KWin 会话执行。真实账号和 KDE Wayland 内嵌播放仍需手动验收，边界见 [`docs/verification.md`](docs/verification.md)。

## 已知限制

- 仅支持 Linux + Wayland，当前在 KDE Plasma Wayland（KWin）验证；X11 未实现。
- 内嵌视频依赖 `linux-dmabuf` / `viewporter`，缺失时回退到 shm。
- PikPak 需要用户自己的账号；Kazumi 规则与 Animeko 订阅由用户提供，需要人工验证码的页面可能无法播放。
- 弹幕直接连接 Bilibili / 巴哈姆特動畫瘋的非官方公开接口，可能受风控、地区网络或字段变化影响；特别篇与部分台译标题需要手动匹配或手动选择标题，巴哈接口在大陆网络可能无法直连。

## 许可

本项目以 [GPL-3.0-or-later](LICENSE) 发布，第三方许可见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)。

## 致谢

感谢以下开源项目与服务：

- **数据与内容**：[Bangumi](https://bgm.tv/) 及 [bangumi-data](https://github.com/bangumi-data/bangumi-data)、[@wan0ge/bangumi-data](https://github.com/wan0ge/bangumi-data)；弹幕数据来自 Bilibili 与巴哈姆特動畫瘋的公开接口；规则与订阅格式来自 [Kazumi](https://github.com/Predidit/Kazumi) 与 [Animeko](https://github.com/open-ani/animeko)。
- **资源索引与流媒体**：AniBT、AnimeGarden、[Mikan Project](https://mikanani.me/)、[動漫花園](https://share.dmhy.org/)、[Nyaa](https://nyaa.si/)。
- **播放与渲染**：[mpv](https://mpv.io/) / libmpv、[FFmpeg](https://ffmpeg.org/)、[libass](https://github.com/libass/libass)、[libplacebo](https://github.com/haasn/libplacebo)、[Anime4K](https://github.com/bloc97/Anime4K)。
- **BT 下载**：[rqbit](https://github.com/ikatson/rqbit)（内嵌 `librqbit` 与 PeerFilter 补丁）。
- **界面与语言绑定**：[Qt 6](https://www.qt.io/)、[KDE](https://kde.org/)、[cxx-qt](https://github.com/KDAB/cxx-qt)。
- **PikPak 与接口参考**：[rclone](https://github.com/rclone/rclone)、pikpaktui、pikpak-kotlin。
- **其他组件**：wl-proxy、[wayland-protocols](https://gitlab.freedesktop.org/wayland/wayland-protocols)、[Tabler Icons](https://github.com/tabler/tabler-icons)、Bangumi [frontend](https://github.com/bangumi/frontend)。
- 内嵌播放的 Wayland 截帧思路参考了 Mutsumi。

## 免责声明

Mocchi 不提供或托管视频内容，也不隶属于 Bangumi、PikPak 或各资源索引站；请遵守当地法律法规及内容源站条款。
