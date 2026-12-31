# 界面测试

本文规定 Mocchi 的 Wayland 界面自动化测试做法，尤其是需要点击、键盘输入、
截图或验证真实合成器行为的场景。以后新增这类测试默认按本文执行。所有构建、
安装、启动和测试命令都在项目对应的 Toolbox 中运行。

## 默认方案

需要真实 Wayland 输入链路的界面测试，统一使用项目 Toolbox 中的
[`agent-kwin`](https://github.com/isac322/agent-kwin) 隔离虚拟 KWin 会话：

- `agent-kwin session start` 在容器内启动独立的 `kwin_wayland --virtual`，
  同时创建私有 D-Bus、AT-SPI2 访问通道、输入注入通道和可选的声音隔离环境，
  不需要手工启动 KWin 或自行实现输入驱动。
- 输入通过 KWin EIS 注入到虚拟会话，测试窗口和输入都不会进入宿主当前桌面，
  不占用当前鼠标、键盘和焦点。
- 测试驱动通过 `agent-kwin` 的 CLI、REPL 或 MCP 使用窗口查询、AT-SPI2 控件树、
  鼠标、键盘、触摸、剪贴板和截图能力。
- 自动化回归只使用 `session start` 的虚拟会话。`session connect` 会连接真实
  桌面，只用于人工协作或系统集成验收，不作为自动测试默认入口。

`agent-kwin` 必须和被测程序运行在同一个项目 Toolbox 中。它在宿主机上执行时
会启动宿主环境的 KWin，无法复用容器里的 Qt、libmpv 和调试构建，也违反仓库的
Toolbox 开发约定。

当前 `ani-qt-qt611` 容器已安装：

- `agent-kwin 1.1.0`：`/usr/local/bin/agent-kwin`
- KWin 6.8.4 与 EIS 插件
- `qt6-qtwayland`、`dbus-daemon`、`at-spi2-core`

如果重建容器，需要重新在 Toolbox 中安装这些依赖和 `agent-kwin`。Fedora
Toolbox 的包可通过宿主机进入容器安装：

```sh
podman exec -u root <容器名> dnf install -y \
  kwin qt6-qtwayland dbus-daemon at-spi2-core
```

`agent-kwin` 安装或升级也必须在 Toolbox 内完成，使用官方发布包并在安装前核对
`SHA256SUMS`，或在容器内使用 `uv tool install agent-kwin`。不要在宿主机单独
安装一份用于项目测试的副本。

## 测试层级

| 测试目标 | 默认方式 | 能验证什么 |
| --- | --- | --- |
| 业务逻辑、解析、缓存、协议状态机 | `cargo test`、mock、临时目录 | 不依赖显示服务器，可验证真实业务代码 |
| QML 语法、组件加载、绑定错误 | `QT_QPA_PLATFORM=offscreen` | 只验证加载和基础属性，不能验证点击、焦点、布局或 Wayland surface |
| 点击、输入、窗口布局、截图、Wayland subsurface / libmpv | `agent-kwin` 虚拟 KWin 会话 | 经过真实 KWin 和 Wayland 输入链路的端到端行为 |
| portal 对话框、钥匙串、通知、音频、物理显示器、HDR / VRR、真实账号或网络 | 宿主机当前 KDE 会话人工验收 | 虚拟会话和 mock 无法覆盖的系统集成边界 |

`offscreen` 通过不代表界面按钮可点击，也不代表内嵌播放或 KWin 装饰正常。

## 隔离与测试数据

每次自动化测试使用独立的 `agent-kwin` 会话名，例如 `mocchi-ui`，并遵循以下
约束：

- `session start` 使用 `--home isolated`，让被测程序使用临时 HOME 和隔离的
  XDG 目录，避免读写真实配置、历史、弹幕缓存和下载状态。该选项不是文件系统
  安全沙箱，测试数据仍应使用本地 fixture。
- 设置 `--idle-timeout 30m`，并在脚本退出时显式调用 `session stop`，避免遗留
  KWin、应用进程、日志和临时目录。
- 启动被测程序时设置 `MOCHI_BANGUMI_DISABLE_AUTH=1` 和
  `MOCHI_PIKPAK_DISABLE_AUTH=1`，并使用 `--env` 指定临时数据文件或本地 mock
  基地址；不访问真实账号、磁力、tracker 或外网。
- 需要保留失败现场时使用 `--retention artifacts=true`；`session stop` 会报告
  保留的截图和应用日志目录。正常回归默认让临时文件随会话清理。
- 测试需要验证 libmpv 的 GPU dmabuf 路径时，确认 Toolbox 能访问
  `/dev/dri/renderD*` 或 `/dev/udmabuf`。没有可用渲染设备时，`agent-kwin` 会
  使用软件渲染，界面点击和截图仍可运行，但不能代表硬件 dmabuf 路径。
- Fedora 上如果私有会话启动 AT-SPI2 被 SELinux 拦截，可在运行
  `agent-kwin` 的环境设置 `AGENT_KWIN_ATSPI_DIRECT_START=1`。

## 标准流程

以下命令在项目 Toolbox 中执行；从宿主机调用时，在每条命令前加
`toolbox run -c ani-qt-qt611 --`。自动化脚本应把整段流程放在同一个 Toolbox
进程内运行。

### 1. 启动隔离会话

从仓库根目录启动，会话守护进程会继承当前工作目录：

```sh
export session="mocchi-ui"
agent-kwin --session "$session" session start \
  --screen-width 1280 --screen-height 720 \
  --home isolated --retention artifacts=true --idle-timeout 30m
```

### 2. 启动被测程序

```sh
agent-kwin --session "$session" app launch \
  --env QT_QPA_PLATFORM=wayland \
  --env MOCHI_BANGUMI_DISABLE_AUTH=1 \
  --env MOCHI_PIKPAK_DISABLE_AUTH=1 \
  "./target/debug/mocchi"
```

会话用完后必须在脚本清理逻辑中停止：

```sh
cleanup() {
  agent-kwin --session "$session" session stop >/dev/null 2>&1 || true
}
trap cleanup EXIT INT TERM
```

如果会话异常残留，可用 `agent-kwin session list` 查看，并用
`agent-kwin --session "$session" session stop` 或
`agent-kwin session stop --all` 清理。

### 3. 查询与操作

先确认窗口和控件树：

```sh
agent-kwin --session "$session" window list
agent-kwin --session "$session" element query \
  --locator role=button,query=搜索 --wait timeout_ms=15000
```

优先通过控件语义执行动作，使用上一步返回的 `ref`（示例 `e1.12`）：

```sh
agent-kwin --session "$session" element act e1.12 Press
```

没有可用动作时再按控件 `ref` 或全局逻辑坐标点击：

```sh
agent-kwin --session "$session" pointer click e1.12
agent-kwin --session "$session" pointer click 640,360
```

需要截图、读取应用日志或断言结果时使用：

```sh
agent-kwin --session "$session" screen capture --json
agent-kwin --session "$session" app log --pid <PID>
```

以上只是最小流程模板。测试结束前必须等待界面状态稳定、检查应用日志没有崩溃
或错误，再执行 `session stop`。

## 定位与断言

- 优先使用 `element query` + `element act`，其次使用元素 `ref`，最后才使用
  全局逻辑坐标。坐标点击必须来自 `window list` 的窗口矩形或
  `screen capture` 的坐标映射，不能假设窗口位于 `(0, 0)` 或占满输出。
- QML 控件应提供清晰、稳定的 `Accessible.name`；需要精确选择或避免重复的
  控件应增加稳定的 `objectName` 或测试探针标识。不要依赖随翻译或状态变化的
  显示文本。
- Qt 原生 `QMenu` 等弹出菜单可能不在 AT-SPI2 树中；这类场景用
  `window list` 找到弹出窗口，或截图后按坐标操作。
- 所有坐标都是 KWin 的全局逻辑像素。截图结果中的 `Coordinate space` 给出
  图片像素到逻辑坐标的映射；多输出或缩放场景不要直接拿图片像素当全局坐标。
- `element query --wait` 超时仍可能以退出码 0 返回，但 JSON 中的
  `satisfied` 为 `false`；脚本必须检查 JSON 字段，不能只看退出码。
- 每个动作后等待可观察状态（控件出现、应用日志、测试探针或截图变化），
  不要用长 `sleep` 掩盖竞态。
- 测试失败时保存 `kwin` 会话日志、应用日志、测试驱动输出和失败前后截图。
  日志、截图和临时 HOME 默认放在会话临时目录，不提交到仓库，也不包含真实
  账号或用户路径。

## 输入工具

`agent-kwin` 已覆盖常见界面操作：

- 指针：`pointer click`、`pointer drag`、`pointer scroll`、`pointer hold`
- 键盘：`keyboard press`、`keyboard type`、`keyboard hold`
- 触摸：`touch tap`、`touch swipe`、`touch pinch`
- 窗口：`window list`、`window focus`、`window place`
- 剪贴板：`clipboard read` / `clipboard write`，虚拟会话需在
  `session start` 时加 `--enable-clipboard`

直接调用 QML 按钮的 `clicked` 处理函数不是端到端输入测试，只适用于组件级
单测。不要用 `xdotool` 代替原生 Wayland 输入，也不要自行启动另一套 KWin
测试会话。

## 必须留在人工验收的项目

以下行为不能因为 `agent-kwin` 自动测试通过就视为验收完成，仍按
[`verification.md`](verification.md) 在宿主机当前 KDE 会话或真机上人工确认：

- 系统文件选择器和其他 xdg-desktop-portal 授权对话框。
- 系统钥匙串、真实 OAuth 登录、真实账号收藏与网络接口。
- 通知、托盘、任务栏、全局快捷键、KRunner 与其他桌面窗口的交互。
- PulseAudio 播放、Flatpak 权限边界和桌面门户集成。
- 硬件解码、HDR / 10-bit 色彩、物理显示器模式、VRR 与真实 4K 高刷输出。

## 提交前检查

新增或修改界面自动化测试时，确认：

- 命令全部在项目 Toolbox 中运行，`agent-kwin` 和被测程序使用同一个容器。
- 使用 `session start` 的隔离虚拟会话，没有使用 `session connect` 操作宿主
  当前桌面。
- 使用独立的 `--session` 名称、`--home isolated`、认证禁用和本地 fixture /
  mock，不读写真实用户数据。
- 通过 `element query` / `element act` 或真实 Wayland 输入操作，而不是直接
  调用 QML 处理函数。
- 脚本在退出、异常和超时路径都能回收 `agent-kwin` 会话，没有遗留 KWin、
  项目进程或临时目录。
- 失败时能输出日志和截图；受系统集成限制的部分明确列为人工验收项。
