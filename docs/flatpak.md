# Flatpak 本地打包

仓库提供 Flatpak 清单与本地打包脚本，用于在 Linux 桌面直接安装和分发
`.flatpak` 文件。本项目**不提交、不上架、不发布到 Flathub**，也不包含 Flathub
商店发布配置。

打包使用的 KDE runtime、SDK 和 Rust SDK 扩展目前从 Flathub 仓库下载。这只涉及
运行时依赖，不代表发布应用本身。

## 构建前提

所有构建命令都必须在项目对应的 Toolbox 容器内执行。容器需要提供
`flatpak`、`flatpak-builder`，并能访问 Flathub 远程仓库。容器缺少工具时，在
宿主机以 root 进入项目容器安装，例如：

```sh
podman exec -u root <项目容器名> dnf install -y flatpak flatpak-builder
```

然后在容器中确认 Flathub 远程仓库已配置：

```sh
toolbox run -c <项目容器名> -- flatpak remote-add \
    --user --if-not-exists flathub \
    https://flathub.org/repo/flathub.flatpakrepo
```

## 构建与安装

在仓库根目录执行：

```sh
toolbox run -c <项目容器名> -- ./packaging/flatpak/build.sh
```

首次构建会下载 KDE Platform/SDK、Rust SDK 扩展、清单锁定的 crates.io 源码包，
以及 `libunibreak`、`libass`、`uchardet`、`libplacebo`、`mpv` 的固定版本源码，
耗时较长。应用模块在无网络的构建阶段只使用
`packaging/flatpak/cargo-sources.json` 解包出的离线 crate，不执行 `cargo fetch`。
清单使用 `cargo build --release --locked --offline --workspace` 同时构建主程序与
按需嗅探 helper，并把 `target/release/mocchi`、`target/release/mocchi-sniff` 安装到
`/app/bin/`。主程序优先在自身同目录查找 `mocchi-sniff`，因此 Flatpak 内无需额外
配置路径。

产物位于：

```text
packaging/flatpak/output/mocchi-0.1.0.flatpak
```

安装并运行：

```sh
flatpak install --user ./packaging/flatpak/output/mocchi-0.1.0.flatpak
flatpak run io.github.lyndon0na.Mocchi
```

`mocchi-sniff` 只在首次需要通用页面嗅探时由主程序启动，空闲启动不会创建 helper
或 `QtWebEngineProcess`；调试时可用 `MOCHI_SNIFF_BIN` 覆盖 helper 路径。

卸载：

```sh
flatpak uninstall --user io.github.lyndon0na.Mocchi
```

`FLATPAK_OUTPUT_DIR` 可以覆盖产物目录，`FLATPAK_REMOTE` 可以覆盖构建时使用的
Flatpak 远程仓库名。`FLATPAK_RUNTIME_REPO` 可以覆盖写入 bundle 的 runtime
仓库地址。

## GitHub Actions

推送到 `main`、提交 Pull Request 或手动触发 `.github/workflows/flatpak.yml`
时，GitHub Actions 会在 Ubuntu runner 中安装 KDE runtime/SDK、构建 Flatpak
bundle，并作为 workflow artifact 上传。推送 `v*` tag 时还会自动创建 GitHub
Release，附加 `.flatpak` 产物和 `SHA256SUMS.txt`。该流程只发布 GitHub Release
安装包，不会向 Flathub 提交或发布应用。

## 权限与数据

清单只申请应用实际需要的最小权限：

- `--share=network`：访问 Bangumi、PikPak 与资源站，建立 BT/DHT 连接，并启动
  本地回环串流和 OAuth 回调服务。
- `--socket=wayland`：显示 Qt 窗口，并通过 Wayland subsurface、dmabuf 和
  viewporter 呈现内嵌 libmpv 画面。
- `--socket=pulseaudio`：通过 PulseAudio（包括 PipeWire-Pulse）输出声音。
- `--device=dri`：使用 Vulkan/OpenGL 与 VAAPI 硬件解码。
- `--talk-name=org.freedesktop.secrets`：通过系统 Secret Service 保存登录令牌。
- `--talk-name=org.freedesktop.ScreenSaver`：播放期间抑制屏幕休眠。
- `--filesystem=xdg-config/kdeglobals:ro`：读取宿主 KDE 的窗口配色信息。
- `--filesystem=xdg-run/io.github.lyndon0na.Mocchi/titlebar:create`：在会话级 runtime 目录中
  共享临时标题栏配色文件。KWin 的 `org_kde_kwin_server_decoration_palette`
  协议只接受宿主可读的文件路径，而 Flatpak 默认的 `/run/user/<uid>` 是应用私有
  tmpfs，因此需要这个窄范围共享目录；应用退出时会删除自己的文件。

清单没有 `home`、`host` 或下载目录的文件系统权限。打开本地视频与字幕只通过
应用内文件选择器；Flatpak 会通过文档门户转发所选文件。Mocchi 不声明视频 MIME
类型，不注册为系统视频播放器，因此不会出现在文件管理器的「打开方式」和系统
「默认播放器」列表里，本地视频只在应用内部播放。应用状态
保存在 `~/.var/app/io.github.lyndon0na.Mocchi`，下载与缓存也限制在该应用数据目录内。

完整播放功能仍要求 Wayland；清单不提供 X11 回退。

## 更新离线 Rust 依赖

`Cargo.lock` 变化后，使用 `flatpak-builder-tools` 中的
[`flatpak-cargo-generator.py`](https://github.com/flatpak/flatpak-builder-tools/blob/master/cargo/flatpak-cargo-generator.py)
重新生成：

```sh
toolbox run -c <项目容器名> -- python3 /path/to/flatpak-cargo-generator.py \
    Cargo.lock -o packaging/flatpak/cargo-sources.json
```

生成器需要 `aiohttp` 与 `tomlkit`。提交前同时检查清单中的 `libplacebo` 与
`mpv` 版本是否仍满足 mpv 的 Meson 最低版本要求。

## 手工验收范围

构建成功只说明源码与离线依赖可以打包。安装后仍需在目标 KDE Wayland 会话中
手动验证：

- 应用启动、桌面文件、图标和窗口标题栏；
- 文件门户打开带空格与中文名的视频、外挂字幕；
- PulseAudio 音频、Vulkan/OpenGL 切换、硬解与 Anime4K；
- Bangumi/PikPak 登录令牌写入系统钥匙串；
- 网络访问、BT 播放/下载、后台下载和播放时屏幕抑制；
- 首次流媒体嗅探时 `/app/bin/mocchi` 能启动同目录 `/app/bin/mocchi-sniff`，
  helper 日志只出现在 stderr，且 `readelf -d` 检查主程序不含 WebEngine 依赖；
- 用户数据确实位于 `~/.var/app/io.github.lyndon0na.Mocchi`，且应用无法读取未授权宿主文件。
