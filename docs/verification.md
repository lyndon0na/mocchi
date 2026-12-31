# 验证边界

本文说明哪些行为有自动化测试、哪些必须手动验收。构建与测试命令见
[`configuration.md`](configuration.md#测试)。

需要点击、键盘输入、截图或真实 Wayland 合成器行为的界面测试，按
[`ui-testing.md`](ui-testing.md) 使用 `agent-kwin` 的隔离虚拟 KWin 会话执行。

- `cargo test --workspace` 中的 Bangumi 测试只使用 mock / 录制响应，不使用真实账号或 token。
- `cargo test -p mocchi-pikpak` 只使用 `httpmock`，不访问 PikPak；真实登录、秒传与
  取链仍需本人账号手动验证。
- PikPak 会话测试只使用 `httpmock` 与临时目录，不访问真实账号；真实登录、自动
  重登、人机验证和钥匙串读写仍需本人账号手动验收。
- PikPak 播放取链测试用 `httpmock` 覆盖 `tmp` 目录、磁力解析、秒传与文件详情；
  真实缓存命中、签名直链和回退 BT 仍需本人账号 / 网络手动验收。
- 自动选源的候选过滤 / 去重与 PikPak 探测缓存有单测；真实死种启动超时后的
  连续自动换源和换源体验仍需本人网络环境手动验收。
- Kazumi 规则导入（JSON / 数组 / `kazumi://` / 单条地址 / 仓库订阅）、订阅
  总开关与规则开关、刷新同步、规则校验、XPath / JSONPath 解析及持久化使用
  合成 fixture、`httpmock` 与临时目录单测；播放页
  静态媒体解析使用合成页面 + `httpmock` 单测。真实规则站点、重定向、反爬与
  带 Referer / User-Agent 的 mpv 播放仍需本人网络环境手动验收。静态解析找不到
  媒体地址时会按需启动独立 `mocchi-sniff` helper 做无头 QtWebEngine 通用嗅探；
  协议状态机单测覆盖请求关联、重复请求、取消、超时与关闭，客户端单测用 mock
  helper 覆盖按需启动、复用、超时取消、stdout 污染、崩溃 / 非零退出与重启。
  `live_helper_covers_success_timeout_and_failure_paths` 是 ignored 回归，构建
  `mocchi-sniff` 后在 Toolbox 中启动真实 helper 与本地 HTTP 页面验证成功、超时、
  加载失败三条路径；真实站点上需要人工交互的验证码规则仍需手动验收，后者会
  返回明确错误。
- Animeko 订阅解析、`rss` / `json-api` / `web-selector` 的请求、过滤与播放前
  解析使用合成 fixture + `httpmock` 单测，订阅快照、URL 校验与持久化使用临时
  目录单测；真实订阅站点、签名直链过期与 mpv 带 Referer / Cookie 的播放仍需
  本人网络与 KDE Wayland 真机手动验收。`web-selector` 静态解析失败时与 Kazumi
  共用按需启动的 `mocchi-sniff` 无头 QtWebEngine 嗅探，`json-api` 不使用 WebView；
  需要人工验证码的站点不在支持范围内。
- `cargo test -p mocchi-bt` 覆盖选片、集数 / 字幕排序、Range 解析、元数据缓存，
  以及本地回环种子串流；不访问 tracker、DHT 或外网，真实磁力播放仍需本人网络
  环境手动验收。
- 内嵌播放的 ignored 回归测试需要 Wayland 会话与 ffmpeg，覆盖多轮本地文件切集
  的线程 / RSS 平台期、快速切集旧事件过滤、坏链接后复用、HTTP 直链请求头切换和
  退出播放器后重新进入；BT / PikPak 到内嵌 mpv 的真实联动仍建议在本人环境手动
  验收。
- QML 可以用 `QT_QPA_PLATFORM=offscreen` 加 `MOCHI_BANGUMI_DISABLE_AUTH=1` 做加载
  检查；需要点击、焦点、布局或 Wayland surface 验证时改用
  [`ui-testing.md`](ui-testing.md) 的 `agent-kwin` 会话，不能用 `offscreen` 结果代替。
- 弹幕的标题相似度、季数 / 年份判断、B 站 protobuf 分片、巴哈 JSON、缓存与
  偏好序列化、`bangumi-data` 站点映射解析与缓存、候选标题搜索 / 别名合并 /
  手动标题覆盖、巴哈宽泛结果过滤 / 繁体别名优先级使用合成 fixture 单测，
  不访问真实接口；巴哈短噪声列表不会仅凭搜索排名或季数标记入选，跨语言查询、
  简繁 / 日文写法差异、单字误重合、提前停止与裸数字续作也有回归单测；
  `mocchi-danmaku` 共 65 项测试通过。主程序桥接单测覆盖来源开关
  映射、跨来源合并去重（同来源内重复保留）、手动匹配失效范围、手动标题按
  `subjectId:source` 隔离、状态 / 错误过滤（自动未命中不显示、手动错误和真实失败
  保留）、来源数量角标以及旧来源 `source` 偏好迁移。
  真实 Bilibili / 巴哈匹配与分段拉取可用
  `MOCHI_DANMAKU_CACHE_DIR=/tmp/mocchi-danmaku-probe cargo run -p mocchi-danmaku --example probe -- <标题> <原名> <集> <年份> [手动匹配] [Bangumi subject id]`
  手动冒烟（会联网，缓存写到指定临时目录；省略手动匹配时传 `""`，subject id 用于验证
  `bangumi-data` 映射命中；命令参数不变，内部改为分别请求两个来源并打印各自结果）。
  候选标题搜索可用
  `MOCHI_DANMAKU_CACHE_DIR=/tmp/mocchi-danmaku-probe cargo run -p mocchi-danmaku --example probe -- --search <关键词> [auto|bilibili|bahamut] [标题1|标题2|…]`
  手动冒烟（最后一个参数模拟当前条目的标题 / 别名，用于验证巴哈别名补充；`auto`
  合并两个来源的候选）。
  映射缓存首次在后台下载，下载完成后的请求才会走映射；Rust 布局快照与
  C++ 渲染项的自检可用
  `./target/release/mocchi --danmaku-selftest --danmaku-renderer 0|1` 运行，
  覆盖播放推进、暂停、seek、倍速、偏移、屏蔽词、切集、视口缩放合并与清空（两种渲染路径
  各 20 项检查）；合成弹幕性能基线用
  `python3 benchmarks/danmaku/run.py` 运行，方法、虚拟 4K120 限制与原始结果
  见 [`danmaku-benchmark.md`](danmaku-benchmark.md)。字形清晰度可用
  `--bench-screenshot` 在 16/34px 与 1×/2× DPR 下与 `--bench-mode text`
  的原生 `QSGTextNode` 截图对照。
  `MOCHI_DANMAKU_BANGUMI_DATA_URL` 可指向本地 fixture。真实接口、面板内的来源开关
  与标题弹窗交互、播放器内叠加层的时间同步、seek / 暂停 / 倍速、手动匹配 /
  手动选择标题与巴哈在大陆网络的可达性仍需在 KDE Wayland 真机手动验收。
- `cargo build --workspace` 后，`readelf -d target/debug/mocchi | grep -i
  webengine` 应为空；`mocchi-sniff` 只在首次实际嗅探时启动，空闲主程序不映射
  WebEngine 动态库，也不启动 helper / `QtWebEngineProcess`。
- 观看历史测试只使用临时目录，不读写真实用户历史；真实续播仍需在 KDE Wayland
  下用本地文件 / BT 资源手动验收。
- `mocchi-xdg` 单测覆盖自定义 XDG 目录与空值 / 相对路径回退，`store` 与 Bangumi
  快照测试覆盖旧配置和队列迁移；仍建议手动设置 `XDG_CONFIG_HOME`、
  `XDG_CACHE_HOME`、`XDG_STATE_HOME` 各启动一次，确认文件只写入对应目录。
- 真实 OAuth、我的收藏和 KDE Wayland 播放仍需本人账号与真机手动验证；mock 结果
  不算真机验收。
- Flatpak 构建成功只验证离线依赖与安装树，不验证沙箱行为；仍需安装产物后手动
  检查桌面门户打开本地文件、钥匙串、PulseAudio、Wayland 播放与硬件解码。
- Flatpak 权限边界需要手动确认：应用数据位于 `~/.var/app/io.github.lyndon0na.Mocchi`，未授权
  的宿主目录不可见；不上架 Flathub，不包含 Flathub 发布验收。
