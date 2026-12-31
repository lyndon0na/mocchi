# 界面测试

本文规定 Mocchi 的 Wayland 界面自动化测试做法，尤其是需要点击、键盘输入、
截图或验证真实合成器行为的场景。以后新增这类测试默认按本文执行。所有构建、
启动和测试命令都在项目对应的 Toolbox 中运行。

## 默认方案

需要真实 Wayland 输入链路的界面测试，统一使用宿主机 KDE 提供的**隔离嵌套
KWin 虚拟输出**：

- 通过 `kwin_wayland --virtual --width ... --height ... --socket ...` 启动独立
  测试会话，不占用当前桌面的鼠标、键盘、焦点和窗口。
- 被测程序连接嵌套会话的 `WAYLAND_DISPLAY`，使用真实的 `xdg-shell`、KWin
  窗口装饰、Qt Quick 渲染和 Wayland subsurface / libmpv 路径。
- 测试驱动连接同一个嵌套会话，通过 KWin 的 `org_kde_kwin_fake_input` 协议注入
  指针移动、按键、拖动、滚轮和键盘输入。
- 截图、窗口状态和断言也必须针对嵌套会话，不能读取或操作宿主当前的 KWin。

自动化测试也不直接注入宿主机当前桌面。RemoteDesktop portal 会弹出授权并抢占
真实输入设备，只用于人工验证 portal 本身，不用于无人值守回归测试。

## 测试层级

| 测试目标 | 默认方式 | 能验证什么 |
| --- | --- | --- |
| 业务逻辑、解析、缓存、协议状态机 | `cargo test`、mock、临时目录 | 不依赖显示服务器，可验证真实业务代码 |
| QML 语法、组件加载、绑定错误 | `QT_QPA_PLATFORM=offscreen` | 只验证加载和基础属性，不能验证点击、焦点、布局或 Wayland surface |
| 点击、输入、窗口布局、截图、Wayland subsurface / libmpv | 嵌套 KWin 虚拟输出 | 经过真实 KWin 和 Wayland 输入链路的端到端行为 |
| portal 对话框、钥匙串、通知、音频、物理显示器、HDR / VRR、真实账号或网络 | 宿主机当前 KDE 会话人工验收 | 嵌套会话和 mock 无法覆盖的系统集成边界 |

`offscreen` 通过不代表界面按钮可点击，也不代表内嵌播放或 KWin 装饰正常。

## 环境与隔离

嵌套 KWin 测试需要：

- 宿主机运行 KDE Plasma Wayland，提供 `kwin_wayland`；当前仓库以 KWin 6.8.4
  验证。
- Toolbox 容器内有 `kwin_wayland`、`wayland-info`、构建出的被测程序和测试驱动，
  并能使用宿主机的图形 / EGL 能力。
- 测试驱动实现 KWin `org_kde_kwin_fake_input` 客户端，并始终连接本次测试的
  `WAYLAND_DISPLAY`，不能连接宿主 KWin 的 D-Bus 或 Wayland socket。

每次运行都必须使用临时目录隔离环境：

- `XDG_RUNTIME_DIR` 使用权限为 `0700` 的临时目录，并设置独立的
  `XDG_CONFIG_HOME`、`XDG_CACHE_HOME` 和 `XDG_STATE_HOME`。
- 用 `dbus-run-session` 启动嵌套 KWin、被测程序和测试驱动，避免访问宿主会话
  的 portal、通知、钥匙串和其他服务。
- 清除 `WAYLAND_SOCKET`，显式设置 `WAYLAND_DISPLAY`，防止客户端误连宿主合成器。
- 设置 `MOCHI_BANGUMI_DISABLE_AUTH=1` 和 `MOCHI_PIKPAK_DISABLE_AUTH=1`；会写
  偏好的测试用对应 `MOCHI_*_FILE` 指到临时目录。
- 使用本地 fixture、mock HTTP 服务或无音轨本地视频，不访问真实账号、磁力、
  tracker 或外网。不要复用或写入真实的播放历史、下载记录和登录状态。

## 启动模板

以下命令在项目 Toolbox 内执行。模板启动一个 1280×720、缩放 1 的嵌套 KWin
会话并等待 Wayland socket 可用；点击测试应在同一个隔离会话里由测试脚本启动
被测程序和输入驱动。

```sh
set -euo pipefail
test_root="$(mktemp -d /tmp/mocchi-ui.XXXXXX)"
chmod 700 "$test_root"
mkdir -p "$test_root"/{config,cache,state}

export XDG_RUNTIME_DIR="$test_root"
export XDG_CONFIG_HOME="$test_root/config"
export XDG_CACHE_HOME="$test_root/cache"
export XDG_STATE_HOME="$test_root/state"
export WAYLAND_DISPLAY=wayland-test
unset WAYLAND_SOCKET

cleanup() {
  rm -rf -- "$test_root"
}
trap cleanup EXIT INT TERM

dbus-run-session -- bash <<'EOF'
set -euo pipefail

kwin_wayland \
  --virtual --width 1280 --height 720 --scale 1 \
  --socket wayland-test \
  --no-lockscreen --no-global-shortcuts --no-kactivities \
  >"$XDG_RUNTIME_DIR/kwin.log" 2>&1 &
kwin_pid=$!

cleanup_kwin() {
  kill "$kwin_pid" 2>/dev/null || true
  wait "$kwin_pid" 2>/dev/null || true
}
trap cleanup_kwin EXIT INT TERM

deadline=$((SECONDS + 15))
until wayland-info >/dev/null 2>&1; do
  if ! kill -0 "$kwin_pid" 2>/dev/null || (( SECONDS >= deadline )); then
    cat "$XDG_RUNTIME_DIR/kwin.log" >&2
    exit 1
  fi
  sleep 0.1
done

export QT_QPA_PLATFORM=wayland
export MOCHI_BANGUMI_DISABLE_AUTH=1
export MOCHI_PIKPAK_DISABLE_AUTH=1
./target/debug/mocchi
EOF
```

如果测试需要特定刷新率或分辨率，不要在测试中写死输出名 `Virtual-0`。参考
[`benchmarks/danmaku/run.py`](../benchmarks/danmaku/run.py) 中的
`NestedKWinSession`：用 `kscreen-doctor` 查询实际输出和模式，设置后再断言
模式已生效。性能测试还要记录 KWin 版本、输出模式、缩放、GPU / renderer、
测试素材和代码版本。

## 输入注入

测试驱动必须是连接嵌套 `WAYLAND_DISPLAY` 的 Wayland 客户端，通过
`org_kde_kwin_fake_input` 注入输入：

- 单击：先调用 `pointer_motion_absolute` 移动到逻辑坐标，再发送 `button`
  press 和 release。
- 拖动：移动到起点并按下，分多步移动，最后释放；异常退出时也要释放按键。
- 滚轮：使用 `axis`。键盘：使用 `keyboard_key` 或 `keyboard_keysym`，并明确
  当前焦点窗口。
- 坐标是嵌套输出的逻辑坐标。默认测试固定 `--scale 1`；需要 DPR 测试时显式
  设置缩放并在结果中记录。
- 键盘输入前必须先在嵌套会话内激活被测窗口，不能依赖外层桌面的当前焦点。

不要用以下方式代替默认流程：

- `xdotool`：只适用于 X11 / XWayland，不能操作原生 Wayland 窗口。
- `ydotool`：通过内核 uinput 注入，不针对嵌套 KWin，还需要 `/dev/uinput`
  权限，不能作为默认方案。
- 直接调用 QML 按钮的 `clicked` 处理函数：这不是端到端输入测试，只适用于
  组件级单测。

如果某个 KWin 版本要求对 fake-input 客户端认证，测试驱动应在嵌套会话内部完成；
凡是要人工确认权限或授权的操作，都不属于无人值守自动化测试。

## 定位与断言

点击测试优先使用稳定的语义定位，不要把页面像素位置写死在测试里：

- QML 控件应提供清晰、唯一的 `Accessible.name`。需要精确选择的控件还应增加
  稳定的 `objectName` 或测试探针标识；不要依赖会被翻译或随状态变化的显示文本。
- 如果要通过 AT-SPI 读取控件树，嵌套会话需要启动 accessibility bus 并设置
  `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`；否则使用应用测试探针或窗口几何信息。
- 需要坐标点击时，窗口位置和大小必须来自测试探针或 KWin 窗口协议，不能默认
  窗口位于 `(0, 0)` 或占满输出。
- 每个动作后等待可观察状态（探针值、窗口事件、日志或控件状态），不要用长
  `sleep` 掩盖竞态。
- 断言优先检查应用状态、文件、日志或测试探针，截图对比作为视觉补充。截图中
  的时间、加载动画、封面图等动态区域要遮罩或允许容差。
- 测试失败时保存 `kwin.log`、被测程序日志、测试驱动日志和失败前后截图；这些
  文件默认留在临时输出目录，不提交到仓库，也不包含真实账号或用户路径。

## 必须留在人工验收的项目

以下行为不能因为嵌套 KWin 自动测试通过就视为验收完成，仍按
[`verification.md`](verification.md) 在宿主机当前 KDE 会话或真机上人工确认：

- 系统文件选择器和其他 xdg-desktop-portal 授权对话框。
- 系统钥匙串、真实 OAuth 登录、真实账号收藏与网络接口。
- 通知、托盘、任务栏、全局快捷键、KRunner 与其他桌面窗口的交互。
- PulseAudio 播放、Flatpak 权限边界和桌面门户集成。
- 硬件解码、HDR / 10-bit 色彩、物理显示器模式、VRR 与真实 4K 高刷输出。

## 提交前检查

新增或修改界面自动化测试时，确认：

- 命令全部在项目 Toolbox 中运行，使用临时 `XDG_*` 目录和 `dbus-run-session`。
- 使用嵌套 `kwin_wayland --virtual`，没有操作宿主当前桌面，也没有用
  `offscreen` 冒充端到端结果。
- 输入由指向嵌套会话的 KWin fake-input 驱动完成，清理时释放按键并结束 KWin。
- 测试数据使用本地 fixture / mock，不写入真实用户配置，不访问真实账号或外网。
- 失败时能输出日志和截图；受系统集成限制的部分明确列为人工验收项。
