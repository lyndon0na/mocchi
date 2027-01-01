# 构建与运行

本文说明构建依赖、Toolbx、编解码器、运行、测试与环境变量。缓存和 state 目录的
完整说明见 [`architecture.md`](architecture.md#6-持久化与安全边界)。

## Fedora 依赖

```sh
sudo dnf install rust cargo gcc gcc-c++ cmake mold mpv-devel wayland-devel \
    pkgconf-pkg-config qt6-qtbase-devel qt6-qtdeclarative-devel \
    qt6-qtwebengine-devel kf6-qqc2-desktop-style
cargo build --workspace
```

`mocchi-sniff` 是独立 workspace crate / 可执行文件，只在首次需要 WebView 嗅探时由
主程序按需启动；根目标 `mocchi` 不链接 QtWebEngine。开发构建请使用
`cargo build --workspace`，让 `target/debug/mocchi` 与 `target/debug/mocchi-sniff`
同时生成。

`mold`（或 `lld`）是链接 Qt / cxx-qt 程序所必需的。缺少时 `qt-build-utils` 会退回
GNU `ld.bfd`，链接阶段会因 `--as-needed` 丢弃 `libwayland-client` 而报
`undefined reference to symbol 'wl_event_queue_destroy'` 与
`DSO missing from command line`。

Fedora 45 起 QQC2 Desktop Style 的包名是 `kf6-qqc2-desktop-style`（旧名
`qqc2-desktop-style` 是 Qt5 版，装了会在运行时报
`module "org.kde.desktop" is not installed`）。

## Toolbx

在 Toolbx 容器里构建时，依赖只需装一次；如果容器内 `sudo` 要求密码，可以从主机
以容器 root 安装：

```sh
podman exec -u root fedora-toolbox-45 dnf install ...
```

然后用 `toolbox run -c fedora-toolbox-45 -- cargo build --workspace` 构建 / 运行。

## 完整编解码器

播放器还需要完整编解码器。Fedora 官方的 `ffmpeg-free` 在构建时禁用了
`h264,hevc,vc1,vvc` 解码器，直接播放这些格式会黑屏并报
`Failed to initialize a decoder for codec 'hevc'`。启用 RPM Fusion 并安装完整
`ffmpeg-libs`（会替换掉 `ffmpeg-free*`，`mpv-libs` 不受影响）：

```sh
sudo dnf install https://download1.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm \
                 https://download1.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-$(rpm -E %fedora).noarch.rpm
sudo dnf install --allowerasing ffmpeg-libs
```

Toolbx 里同样可用 `podman exec -u root <容器名> dnf install ...` 完成，不需要
密码。

## 运行

```sh
./target/debug/mocchi [视频路径] [外挂字幕路径]
```

也可以直接传磁力：

```sh
./target/debug/mocchi 'magnet:?xt=urn:btih:...'
```

## 测试

```sh
# 全量测试
cargo test --workspace
cargo test -p mocchi-sniff

# 只跑底层库的单测（不访问真实账号）
cargo test -p mocchi-pikpak
cargo test -p mocchi-source
cargo test -p mocchi-bt
```

测试覆盖与真机验证边界见 [`verification.md`](verification.md)。需要点击、键盘
输入或真实 Wayland 合成器行为的界面测试使用项目 Toolbox 中的 `agent-kwin`，
按 [`ui-testing.md`](ui-testing.md) 执行。

## 环境变量

应用遵循 XDG Base Directory 规范：`XDG_CONFIG_HOME`、`XDG_CACHE_HOME` 与
`XDG_STATE_HOME` 为空或不是绝对路径时按未设置处理，分别回退到 `$HOME/.config`、
`$HOME/.cache` 与 `$HOME/.local/state`。`XDG_RUNTIME_DIR` 仅在目录属于当前用户
且权限为 `0700` 时使用，否则标题栏调色板回退到临时目录下的私有目录。下文的
`$XDG_*` 路径均指解析后的目录。

Qt Quick 相关默认值：程序未显式设置 `QSG_RHI_BACKEND` 时默认使用 `vulkan`，
无 Vulkan 环境可设为 `opengl` 回退；未显式设置 `QSG_DISTANCEFIELD_MAX_TEXTURE_SIZE`
时默认 `4096`，限制字形图集单张纹理尺寸，避免 OpenGL 回退时占用过高内存。

glibc 堆默认值：程序启动时若未设置 `MALLOC_MMAP_THRESHOLD_`，或
`GLIBC_TUNABLES` 中没有 `glibc.malloc.mmap_threshold`，会把 mmap 阈值固定为
1 MiB，让视频帧等大缓冲释放时直接归还内核，避免播放后残留在大块空闲的
per-thread arena 中。需要恢复 glibc 动态阈值时可显式设置该变量。

调试用环境变量：

- `MOCHI_HWDEC`：覆盖 mpv 的 `hwdec`（默认 `auto-safe`；本机硬解不可用时用
  `MOCHI_HWDEC=no`）
- `MOCHI_EMBED_GPU`：`vulkan` 或 `opengl`，覆盖内嵌 mpv 的 `gpu-context` /
  `gpu-api`
- `MOCHI_SHADER_CACHE_DIR`：覆盖内置 Anime4K 着色器的落盘目录（默认
  `$XDG_CACHE_HOME/mocchi/shaders/anime4k-v4.0.1`）
- `MOCHI_BANGUMI_PRIVATE_API`：覆盖 Bangumi Private API 基地址（默认
  `https://next.bgm.tv`，搜索、日历、条目、剧集、收藏与章节吐槽均走 `/p1/*`；
  测试时可指向本地 mock）
- `MOCHI_BANGUMI_PUBLIC_API`：覆盖 Bangumi 公开 API 基地址（默认
  `https://api.bgm.tv`；仅当 `/p1/me` 服务端故障时，会话校验退回 `/v0/me`）
- `MOCHI_BANGUMI_OAUTH`：覆盖 OAuth 地址（测试时指向本地 mock）
- `MOCHI_BANGUMI_UA`：覆盖请求 User-Agent
- `MOCHI_BANGUMI_DEBUG=1`：把每次 Bangumi 请求的地址、状态码与耗时打印到 stderr，
  非 2xx 时附带截断的响应体，用于区分限流、超时和服务端错误
- `MOCHI_ANILIST_API`：覆盖 AniList GraphQL 地址（默认
  `https://graphql.anilist.co`，测试时指向本地 mock）
- `MOCHI_BANGUMI_EXTLINKER_URL`：覆盖 BangumiExtLinker 映射表地址（默认
  `https://rhilip.github.io/BangumiExtLinker/data/anime_map.json`）
- `MOCHI_BANGUMI_DISABLE_AUTH=1`：跳过 keyring 会话恢复，用于 offscreen / 截图检查
- `MOCHI_BANGUMI_KEYRING_USER`：覆盖 Bangumi 会话在钥匙串里的用户名（默认
  `bangumi.oauth`），用于本地 mock 接口联调，避免覆盖真实账号会话
- `MOCHI_PIKPAK_DISABLE_AUTH=1`：跳过 PikPak 会话恢复，用于 offscreen / 截图检查
- `MOCHI_PIKPAK_DEVICE_ID`：覆盖 PikPak 设备 id（调试用，不写文件）
- `MOCHI_PIKPAK_DEVICE_FILE`：覆盖设备 id 文件路径（默认
  `$XDG_STATE_HOME/mocchi/pikpak/device-id`）
- `MOCHI_PIKPAK_FILE_IDS_FILE`：覆盖临时文件 id 缓存路径（默认
  `$XDG_CACHE_HOME/mocchi/pikpak/file-ids.json`）
- `MOCHI_PIKPAK_STREAM=0`：关闭本地多连接代理，直接把 PikPak 直链交给 mpv
- `MOCHI_PIKPAK_*`：覆盖 PikPak 端点与客户端身份，见
  [`crates/mocchi-pikpak/README.md`](../crates/mocchi-pikpak/README.md)
- `MOCHI_CACHE_DIR`：覆盖 Bangumi API / 会话快照 / AniList 缓存根目录（默认
  `$XDG_CACHE_HOME/mocchi/bangumi/v1`）
- `MOCHI_DANMAKU_CACHE_DIR`：覆盖弹幕缓存目录（默认
  `$XDG_CACHE_HOME/mocchi/danmaku`）
- `MOCHI_DANMAKU_PREFS_FILE`：覆盖弹幕偏好、手动匹配与手动标题选择文件（默认
  `$XDG_CONFIG_HOME/mocchi/danmaku.json`）
- `MOCHI_DANMAKU_BILIBILI_BASE` / `MOCHI_DANMAKU_BAHAMUT_BASE`：覆盖弹幕服务基地址（测试 / 调试）
- `MOCHI_DANMAKU_BANGUMI_DATA_URL`：覆盖 `bangumi-data` 站点映射数据源地址（默认使用社区增强版 `@wan0ge/bangumi-data`，7 天刷新）
- `MOCHI_BT_CACHE_DIR`：BT 与字幕缓存根目录（默认 `$XDG_CACHE_HOME/mocchi`）
- `MOCHI_BT_DOWNLOAD_DIR`：BT 下载内容落盘目录（默认 `<cache>/bt`）
- `MOCHI_SUB_LANG`：外挂字幕语言偏好，逗号分隔（默认中文优先；设置页的语言偏好
  优先，自动档认不出系统语言时回退到这里）
- `MOCHI_SOURCE_ANIBT_BASE`：覆盖 AniBT 地址（测试时指向本地 mock）
- `MOCHI_SOURCE_ANIMEGARDEN_BASE`：覆盖 AnimeGarden 聚合站地址
- `MOCHI_SOURCE_BANGUMI_DATA_URL`：覆盖 bangumi-data 映射表地址（mikan ID 映射）
- `MOCHI_SOURCE_DMHY_BASE`：覆盖动漫花园地址
- `MOCHI_SOURCE_MIKAN_BASE`：覆盖 Mikan 地址
- `MOCHI_SOURCE_NYAA_BASE`：覆盖 Nyaa 地址
- `MOCHI_SOURCE_PREFS_FILE`：覆盖搜源开关文件（默认
  `$XDG_CONFIG_HOME/mocchi/source-prefs.json`）
- `MOCHI_STREAM_SCORES_FILE`：覆盖按番剧和流媒体线路记录的码率与失败样本文件（默认
  `$XDG_CONFIG_HOME/mocchi/stream-scores.json`）
- `MOCHI_SOURCE_KAZUMI_PLUGINS_FILE`：覆盖 Kazumi 规则与订阅文件（默认
  `$XDG_CONFIG_HOME/mocchi/source-kazumi-plugins.json`）
- `MOCHI_SOURCE_SUBSCRIPTIONS_FILE`：覆盖 Animeko 订阅缓存与源开关文件（默认
  `$XDG_CONFIG_HOME/mocchi/source-subscriptions.json`）
- `MOCHI_HISTORY_FILE`：覆盖观看历史文件（默认
  `$XDG_STATE_HOME/mocchi/playback.json`）
- `MOCHI_DOWNLOADS_FILE`：覆盖后台下载任务文件（默认
  `$XDG_STATE_HOME/mocchi/downloads.json`）
- `MOCHI_PLAYER_PREFS_FILE`：覆盖播放器偏好文件（默认
  `$XDG_CONFIG_HOME/mocchi/player.json`）
- `MOCHI_SEARCH_HISTORY_FILE`：覆盖搜索历史文件（默认
  `$XDG_STATE_HOME/mocchi/search-history.json`）
- `MOCHI_SNIFF_BIN`：覆盖 `mocchi-sniff` helper 路径（默认先找 `mocchi` 同目录，
  再回退到 `PATH`；Flatpak 中为 `/app/bin/mocchi-sniff`）

## 安装桌面文件

程序优先按图标主题名 `io.github.lyndon0na.Mocchi` 取图标，未安装时回退到可执行文件内置的
SVG。KWin 6.8.4 在 `xdg_toplevel_icon_v1` 上会错误处理半透明像素
（[KDE Bug 530518](https://bugs.kde.org/show_bug.cgi?id=530518)），导致标题栏
图标边缘出现黑/彩色杂点；安装下面的桌面文件和图标后 KWin 会走主题图标，
既避开该问题，也消除启动时 `App info not found for 'io.github.lyndon0na.Mocchi'` 的 portal 警告：

```sh
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 packaging/io.github.lyndon0na.Mocchi.desktop "$data_home/applications/io.github.lyndon0na.Mocchi.desktop"
install -Dm644 assets/icon.svg "$data_home/icons/hicolor/scalable/apps/io.github.lyndon0na.Mocchi.svg"
kbuildsycoca6 --noincremental
gtk-update-icon-cache -f -t "$data_home/icons/hicolor"
```

新装桌面文件后如果不刷新缓存，Plasma 任务栏可能暂时找不到图标而显示空块。

该桌面文件只用于应用入口和图标，不声明 `MimeType`，不注册成系统视频播放器，
也不会出现在文件管理器的「打开方式」或默认播放器列表里。本地视频从应用内打开。

Flatpak 包会自动导出桌面文件、AppStream 元数据和主题图标，安装后不需要执行上述
手动步骤。本地打包方式见 [`flatpak.md`](flatpak.md)。
