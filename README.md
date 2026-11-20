<img src="assets/icon.svg" width="64" height="64" alt="">

# ani-qt

Linux 原生番剧客户端：Bangumi 管理番剧，BT 与 PikPak 秒传提供资源。
技术栈与 kichi 一致：Rust + cxx-qt/QML + 进程内 libmpv + Wayland 原生 subsurface。

当前已完成播放器骨架（M0/M2）、Bangumi 番剧管理（M1）、PikPak 底层
crate（M3）、BT 按需串流（M4）、设置页 / PikPak 账号会话（M5-1）与 PikPak
秒传取链接入播放（M5-2）。

## 现在能做什么

- 打开本地视频，在同一个窗口内播放，不另开 mpv 窗口
- 播放页顶栏显示番剧标题，第二行显示实际播放的文件名
- 播放 / 暂停、拖动进度、音量 / 静音、倍速
- 挂载外挂字幕（ASS / SRT / SSA / VTT）
- 音轨 / 字幕轨切换，外挂字幕并入字幕菜单
- 音轨默认使用视频自身的默认轨，字幕默认跟随系统语言；两者都可手动指定中文 / 粤语 / 英语 / 日语 / 韩语
- 字幕样式（字号、位置、文字颜色、描边粗细 / 颜色）实时预览并记住
- 进度条章节刻度、章节悬停提示与音量 / 轨道 OSD
- 播放器控制条图标全部自绘，不依赖系统图标主题
- 音量 / 倍速 / 音轨 / 字幕 / 换源 / 更多菜单支持悬停延时展开，移出自动收起
- 全屏、快捷键、控制条自动隐藏、播完停在最后一帧并可重播
- Bangumi 番剧探索 / 搜索、我的收藏 / 在看、详情与剧集列表
- 探索页首屏是近四个月的热门番剧流，末尾接今日放送；右上角搜索框回车或点
  框内放大镜才搜，点进输入框时下方浮出最近搜索
- 搜索可按匹配度、热度、评分或排名排序，切换后自动重查
- 搜索历史只存本机最近 8 条，可点击复搜或一键清空
- 公开搜索无需登录；登录后读取自己的收藏，token 只写入系统钥匙串
- 番剧详情点某一集 → 直接进入播放页并自动搜多个公开资源站开播，候选按字幕组 /
  分辨率 / 字幕排序
- 自动选源先探测前两条 PikPak 缓存，再只启动一条候选；
  快速失败最多自动换一条，慢失败留给手动换源
- 搜不到或搜索失败时播放页可直接重试，或打开资源面板手动选择
- 播放器右侧面板可在「选集 / 评论」间切换：按当前 Bangumi 集号读取本集吐槽
  （含回复与点赞数），支持刷新与跳到 bgm.tv 网页；发评论仍需在网页完成
- 详情页铺满整窗（隐藏侧栏），「封面横幅 + 剧集网格」：每格右上角可勾选「已看」，
  状态回写 Bangumi；失败会回滚；播放到 90% 会按设置自动标记
- 详情页右键任意一集可批量标记「本集及之前」，补看多集不用逐个点
- 详情页可改收藏分类、打 1–10 分或清除评分、写短评，同样乐观更新、失败回滚
- 粘贴磁力链接或选集候选项，优先走 PikPak 秒传取链，失败自动回退 BT
- BT 合集按当前集自动选片；手动磁力或找不到对应集时列出集数供选择
- 退出播放器时，未完成的 BT 播放会自动转入后台下载；也可在播放器「更多」里
  手动转入。下载页显示进度与速度，下载中的任务也可直接播放，并把已有缓存按
  番剧归类。支持取消、继续、后台补齐和删除缓存，不再需要挂着播放器
- 播放位置每 5 秒与退出时保存；再次打开同一集会从上次位置继续
- 音量、静音与倍速会记住上次选择，重启后恢复
- 内置 Anime4K v4.0.1 超分（A 高画质 / B 均衡 / C 轻量），可在设置或
  播放器控制栏切换，不需要另装 mpv 着色器
- 首页铺满内容区并按窗口宽度重排：宽屏只增加边距、列数与可见条数，不整体
  缩放控件；顶部是日期和「待看 / 等更新 / 继续」统计，主推卡约 120px，封面
  左置、右侧「继续第 N 集 + 详情」；待看用自适应网格，常规 4 列、宽屏 5 列，
  主推 + 最多 5 张卡，封面 56×76，标题一行，meta 显示「7 / 12 集 · 还差
  1 集」，今天更新用绿色徽章，其余中性，底部 2px 进度条，播放入口是封面角标；
  等更新是横向日期轴，列宽约 340，同一天的番纵向叠加，今天节点实心强调，
  行高 56；已播未看的番在待看里保留当前集，时间轴继续排它的再下一集，每行
  meta 带下一集时刻（日期由节点提供）；继续是 4 列紧凑卡，封面 44×60，meta 带低透明度
  「选集」，右上可直接跳转看全部，并按宽度显示 8 / 12 / 15 / 20 / 24 条；
  首页字号阶梯为 26 / 16 / 14 / 12，区块间距 34、卡片间距 16；本机播放仍
  收纳本地视频、磁力与秒传记录
- 待看只留未看不超过 2 集、或最近 10 天有动静（新集播出、补过进度或本机
  播放）的条目；已完结但最近 10 天补过进度的条目仍留在待看，长期没动静且
  积压的进入继续
- 卡片网格按窗口宽度自适应列数并拉伸铺满，放大窗口时右侧不留白
- 设置页集中管理 Bangumi 与 PikPak 账号
- PikPak 支持账号保存、人机验证与按需恢复；令牌与密码只写入系统钥匙串
- 保存账号后令牌失效会自动重新登录；清空账号即停止使用 PikPak
- 设置页可关闭 PikPak 秒传开关，关闭后磁力与选集直接走 BT，账号仍保留
- 界面配色跟随系统浅色 / 深色模式，运行中切换即时生效
- KDE Plasma Wayland 真机验证过；X11 未支持

PikPak 底层库 `ani-pikpak` 负责「磁力解析 → 秒传 → 文件详情 → 播放直链」；
视频播放器在登录后优先使用这条路径，未登录、没有缓存、取链失败或需要人机
验证时自动回退 BT。用法与边界见 [`ani-pikpak/README.md`](ani-pikpak/README.md)。

BT 由独立 crate `ani-bt` 负责：librqbit 只下载选中的视频与字幕，本地 HTTP
服务只绑定 `127.0.0.1` 并带随机令牌，mpv 通过 Range 请求按播放位置补 piece。
用法与边界见 [`ani-bt/README.md`](ani-bt/README.md)。

资源搜索由 `ani-source` 负责：番剧详情点某一集，会并行查询 AniBT、动漫花园、
Mikan 和 Nyaa 的公开 RSS，合并去重后按集数 / 字幕 / 分辨率排序。用法与边界见
[`ani-source/README.md`](ani-source/README.md)。

快捷键：`空格` 播放/暂停 · `←` `→` 快退/快进 10 秒 · `↑` `↓` 音量 ±5% · `F` 全屏 · `Esc` 先收浮层再退出全屏 · `M` 静音

### Anime4K 超分

内置 Anime4K v4.0.1 的 A / B / C 三档 HQ 链路，着色器随程序分发，首次播放时
写到缓存目录，不联网下载。设置页「播放器」或播放器控制栏都能切换；
播放中切换会立即生效，并记住到下次启动。

内置档位开启时会覆盖 `embed-mpv.conf` 里的 `glsl-shaders`；想使用自己的
着色器链路，请先把内置增强设为「关闭」。

## 构建

Fedora：

```sh
sudo dnf install rust cargo gcc gcc-c++ cmake mpv-devel wayland-devel \
    pkgconf-pkg-config qt6-qtbase-devel qt6-qtdeclarative-devel \
    kf6-qqc2-desktop-style
cargo build
```

Fedora 45 起 QQC2 Desktop Style 的包名是 `kf6-qqc2-desktop-style`（旧名
`qqc2-desktop-style` 是 Qt5 版，装了会在运行时报 `module "org.kde.desktop" is not installed`）。

在 Toolbx 容器里构建时，依赖只需装一次；如果容器内 `sudo` 要求密码，可以从主机以
容器 root 安装：`podman exec -u root fedora-toolbox-45 dnf install ...`，然后用
`toolbox run -c fedora-toolbox-45 -- cargo build` 构建/运行。

播放器还需要完整编解码器。Fedora 官方的 `ffmpeg-free` 在构建时禁用了
`h264,hevc,vc1,vvc` 解码器，直接播放这些格式会黑屏并报
`Failed to initialize a decoder for codec 'hevc'`。启用 RPM Fusion 并安装完整
`ffmpeg-libs`（会替换掉 `ffmpeg-free*`，`mpv-libs` 不受影响）：

```sh
sudo dnf install https://download1.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm \
                 https://download1.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-$(rpm -E %fedora).noarch.rpm
sudo dnf install --allowerasing ffmpeg-libs
```

Toolbx 里同样可用 `podman exec -u root <容器名> dnf install ...` 完成，不需要密码。

运行：

```sh
./target/debug/ani-qt [视频路径] [外挂字幕路径]
```

只跑底层库的单测（不访问真实账号）：

```sh
cargo test -p ani-pikpak
cargo test -p ani-source
```

调试用环境变量：

- `ANI_HWDEC`：覆盖 mpv 的 `hwdec`（默认 `auto-safe`；本机硬解不可用时用 `ANI_HWDEC=no`）
- `ANI_EMBED_GPU`：`vulkan` 或 `opengl`，覆盖内嵌 mpv 的 `gpu-context` / `gpu-api`
- `ANI_SHADER_CACHE_DIR`：覆盖内置 Anime4K 着色器的落盘目录（默认
  `$XDG_CACHE_HOME/ani-qt/shaders/anime4k-v4.0.1`）
- `ANI_BANGUMI_API`：覆盖 Bangumi API 地址（测试时指向本地 mock）
- `ANI_BANGUMI_PRIVATE_API`：覆盖新站私有 API 地址（默认 `https://next.bgm.tv`，
  章节吐槽走 `/p1/episodes/{id}/comments`）
- `ANI_BANGUMI_OAUTH`：覆盖 OAuth 地址（测试时指向本地 mock）
- `ANI_BANGUMI_UA`：覆盖请求 User-Agent
- `ANI_BANGUMI_DEBUG=1`：把每次 Bangumi 请求的地址、状态码与耗时打印到 stderr，
  用于区分限流、超时和服务端错误
- `ANI_ANILIST_API`：覆盖 AniList GraphQL 地址（默认 `https://graphql.anilist.co`，
  测试时指向本地 mock）
- `ANI_BANGUMI_EXTLINKER_URL`：覆盖 BangumiExtLinker 映射表地址（默认
  `https://rhilip.github.io/BangumiExtLinker/data/anime_map.json`）
- `ANI_BANGUMI_DISABLE_AUTH=1`：跳过 keyring 会话恢复，用于 offscreen / 截图检查
- `ANI_BANGUMI_KEYRING_USER`：覆盖 Bangumi 会话在钥匙串里的用户名（默认
  `bangumi.oauth`），用于本地 mock 接口联调，避免覆盖真实账号会话
- `ANI_PIKPAK_DISABLE_AUTH=1`：跳过 PikPak 会话恢复，用于 offscreen / 截图检查
- `ANI_PIKPAK_DEVICE_ID`：覆盖 PikPak 设备 id（调试用，不写文件）
- `ANI_PIKPAK_DEVICE_FILE`：覆盖设备 id 文件路径（默认
  `$XDG_STATE_HOME/ani-qt/pikpak/device-id`）
- `ANI_PIKPAK_FILE_IDS_FILE`：覆盖临时文件 id 缓存路径（默认
  `$XDG_STATE_HOME/ani-qt/pikpak/file-ids.json`）
- `ANI_PIKPAK_*`：覆盖 PikPak 端点与客户端身份，见
  [`ani-pikpak/README.md`](ani-pikpak/README.md)
- `ANI_BT_CACHE_DIR`：BT 与字幕缓存根目录（默认 `~/.cache/ani-qt`）
- `ANI_BT_DOWNLOAD_DIR`：种子文件落盘目录（默认 `<cache>/bt`）
- `ANI_SUB_LANG`：外挂字幕语言偏好，逗号分隔（默认中文优先；设置页的语言
  偏好优先，自动档认不出系统语言时回退到这里）
- `ANI_SOURCE_ANIBT_BASE`：覆盖 AniBT 地址（测试时指向本地 mock）
- `ANI_SOURCE_DMHY_BASE`：覆盖动漫花园地址
- `ANI_SOURCE_MIKAN_BASE`：覆盖 Mikan 地址
- `ANI_SOURCE_NYAA_BASE`：覆盖 Nyaa 地址
- `ANI_HISTORY_FILE`：覆盖观看历史文件（默认
  `$XDG_STATE_HOME/ani-qt/playback.json`，未设置 `XDG_STATE_HOME` 时为
  `~/.local/state/ani-qt/playback.json`）
- `ANI_DOWNLOADS_FILE`：覆盖后台下载任务文件（默认
  `$XDG_STATE_HOME/ani-qt/downloads.json`）

### Bangumi 登录

OAuth 使用 Authorization Code + 本地 `127.0.0.1` 回调。Bangumi 应用后台的回调地址需要留空；应用启动时会随机绑定本地端口。

OAuth 凭据不写进仓库，通过环境变量注入：

```sh
ANI_BANGUMI_CLIENT_ID=... ANI_BANGUMI_CLIENT_SECRET=... ./target/debug/ani-qt
```

没有 OAuth 凭据时，可以在登录窗口粘贴个人 Access Token。两种登录方式的 token 都只保存在系统钥匙串（Secret Service / KWallet）；钥匙串不可用时登录会失败并提示原因，不会回退到明文文件。

启动时只读取 `~/.cache/ani-qt/bangumi/v1/session-snapshot.json` 里的昵称、头像地址和上次选中的收藏分类，再从 `collections-<分类>.json` 读取该分类的上次列表，立即显示上次内容，不联网、不读钥匙串。真正需要账号时才校验会话：进入「追番」或打开番剧详情会触发一次校验，PikPak 只在首次播放需要时恢复会话；设置页只读取本机保存的账号，不主动联网校验。会话校验遇到网络失败会自动退避重试 3 次（1 / 2 / 4 秒），期间继续显示本地内容；仍失败时提示“无法验证登录，显示上次内容”，下次进入相关页面会再次尝试。点击分类标签会立即保存选中状态；每个分类各自缓存第一页，离线切换时先显示各自上次内容。快照不含 token 或密码；退出登录、会话失效或钥匙串中已没有会话时清除。

封面和头像使用 Qt 的网络磁盘缓存，存放在 `~/.cache/ani-qt/qml-network`，上限 256MB；重启后优先使用已缓存的图片，HTTP 缓存过期后再重新请求。

M1 已支持剧集已看、收藏分类、评分与短评回写。写入需要 Bangumi
令牌具备 `write:collection` 权限，失败时会提示并回滚界面。

### BangumiExtLinker + AniList 放送时刻

Bangumi 的 `episode.airdate` 只有日期，subject infobox 也没有 AniList ID。
首页优先读取 [BangumiExtLinker](https://github.com/rhilip/BangumiExtLinker)
的 `anime_map.json`（CC BY 4.0），用 `bgm_id -> anilist_id` 直接映射，但
直接 ID 也要按原文标题、开始年份和集数校验，指向同一系列的另一季时退回
AniList `Page(search, type: ANIME)` 搜索。搜索会把「第二季 / Season 2」
这类后缀归一化，并在完整标题搜不到时退回去掉季数的基础标题；结果仍按
规范化标题、开始年份和集数打分，低于阈值就不采用。映射表和整季
`Media.airingSchedule`（每页 50 集，自动翻页）都缓存在 `ANI_CACHE_DIR`（默认
`~/.cache/ani-qt/bangumi/v1`）下：映射表 24 小时刷新一次，失败后保留旧表并
退避 6 小时；映射只在换季时重新校验，排期在新增集数或失败退避到期时重新
查询。已经建立过映射的条目，资源搜索也会复用缓存里的 AniList 原文 /
罗马音 / 英文标题，不会为搜索额外请求 AniList。
`airingAt` 转成本机时区显示；没有可靠时刻的番仍按 Bangumi 日期判断
（`airdate <= 今天` 算已播），不会因为 AniList 缺数据晚一天。

首页打开、窗口重新获得焦点时会按当前时间重算；一直开着时，按最近的
`airingAt` 设置一次性定时器，到点后把已播的「等更新」条目挪回待看，再排下
一个时刻，不做轮询。

### PikPak 账号

设置页 →「BT」→ 填入 PikPak 账号与密码后会自动保存到系统钥匙串；只有点
「测试」才会登录并校验连接。首次登录可能会要求人机验证：点「打开验证页面」完成
验证，把页面给出的验证令牌粘回密码下方，再点「验证后重试」。

- 保存后账号与密码写入独立的系统钥匙串条目（Secret Service / KWallet），不写
  明文文件，也不回传 QML；没有单独的「记住密码」开关。钥匙串不可用时登录会失败。
- 保存过账号时，账号输入框会自动回填，密码框用圆点内容填满表示已保存；密码
  本身不会回显，点「测试」会用系统钥匙串里的密码重新检查一次连接。
- 首次播放需要时才恢复会话；设置页打开时只回填本机保存的账号，不联网。若没有
  有效会话但保存过密码，首次播放会用原设备 id 自动登录一次。refresh token 被
  拒时也会先尝试自动重登。遇到人机验证
  会停下并弹出验证流程，不会循环重试。恢复和播放取链失效时各最多自动尝试一次，
  避免密码错误时反复请求；网络 / 钥匙串暂时失败则留到下次需要时再试。
- 自动重登碰到人机验证时，设置页（或其他页面的登录框）可以只粘贴验证令牌，
  密码留空即使用已保存的密码。
- 只想暂停秒传时关闭「使用 PikPak 秒传取链」开关，账号与会话都会保留；
  想彻底停止使用 PikPak 时清空账号输入框：会同时删除会话与保存的账号密码；
  没有单独的「清除」或「退出登录」按钮。
- 设备 id 首次生成后写入 `$XDG_STATE_HOME/ani-qt/pikpak/device-id`，权限
  `0600`；删除后重新生成可能重新触发人机验证。
- access token 临近过期才主动刷新；网络失败则保留本地会话等下次重试。
- 播放取链也可能刷新令牌，刷新结果会同步回钥匙串，避免重启后继续使用旧
  refresh token。
- 秒传文件统一放进 PikPak 根目录下自动创建 / 复用的 `tmp` 目录；取不到这个
  目录时不会退回根目录，而是直接回退 BT。`tmp` 不会自动清理。

### PikPak 优先与 BT 回退

「使用 PikPak 秒传取链」开关开启时，磁力播放和番剧选集都先尝试 PikPak：

1. 解析磁力文件清单，按当前集数和文件大小选视频；批量合集优先匹配当前集。
2. 在根目录找到或创建 `tmp`，把选中的视频秒传进去；`tmp` 里已有同名文件时
   直接复用，不重复秒传。
3. 取文件详情里的可用档位，交给内嵌播放器。

以下情况自动回退 BT，并在播放页显示原因：未登录、磁力里没有可播放视频、
PikPak 没有缓存 / 没有 GCID、没有可用播放档位、人机验证、网络失败、登录失效。
回退不弹错误框；登录失效会清除会话，但保存过的密码会保留，供自动重登或下次启动。

PikPak 只取视频直链，不带种子里分外挂字幕。因此选集候选声明为
`EXTERNAL` 时直接走 BT，避免静默丢字幕；手动磁力仍优先 PikPak。

关闭开关后不会恢复 PikPak 会话，也不会发起缓存探测或取链；磁力、选集与上次
用 PikPak 播放过的续播记录都直接走 BT。

### BT 播放

播放页顶栏点「磁力播放」，粘贴 `magnet:?xt=urn:btih:…` 或 `http(s)://…torrent`
即可。磁力优先 PikPak，失败回退 BT；`.torrent` URL 直接走 BT。也可以直接从
命令行启动：

```sh
./target/debug/ani-qt 'magnet:?xt=urn:btih:...'
```

M4 的行为边界：

- 从番剧某一集进入时，按文件名里的集数自动选择对应视频；同集有多个版本时
  取较大的一个。
- 手动磁力 / `.torrent` 遇到合集，或从某一集进入但在合集里找不到该集时，
  播放器会列出可选的集数、文件名和大小；点选后只下载并播放这一集，字幕也
  跟随该视频重新匹配。取消选择会停止本次播放。
- 只有一个视频的种子仍直接播放，不额外弹窗。
- 只下载选中的视频与匹配字幕，不会整包缓存；离开播放器时未完成的 BT 播放会
  自动转成后台下载（也可在「更多」里手动转入），任务在下载页查看和续传。
  下载页也会扫描 `bt/` 与 `meta/`，按观看历史把旧缓存归到对应番剧；尾部缺片
  的条目可直接后台补齐。
- 播放器的缓存条表示本地缓存范围：本地文件或完整 BT 缓存直接画满；BT
  边下边播按磁盘上实际落盘的数据区间显示；PikPak 流式播放显示代理/mpv
  的真实缓冲区间。
- 字幕按同名文件、集数、目录和 `ANI_SUB_LANG` 排序；`signs` / `song` /
  `forced` 会排在完整对话字幕之后。
- 首次解析成功后会把 `.torrent` 元数据写到 `~/.cache/ani-qt/meta`，续播直接
  加载，不再重新等 peer / DHT；元数据最多保留 256 条。
- 首次播放且磁力没有 peer / tracker 时仍会停在「获取种子信息」，可以点「停止」退出。
- 视频与字幕缓存不会自动清理；需要时删除 `~/.cache/ani-qt/bt` 与 `~/.cache/ani-qt/subs`。

### 选集与资源搜索

番剧详情里点本篇任意一集，会直接进入播放页；该集有观看记录时先复用上次的资源
和播放方式，没有记录才自动搜源开播，不再先弹资源面板：

- 上次的资源打不开（文件被删、取链或 BT 明确报错）时，自动退回普通搜源，
  不会卡在「打开失败」。
- 本篇并行查询 AniBT、动漫花园、Mikan、Nyaa 的公开 RSS：AniBT 按 Bangumi ID，
  其余三站按番剧标题；标题优先中文名、原名，再带 Bangumi infobox 别名，
  最多 6 个，Nyaa 先试罗马音 / 英文标题。每站先找单集，没有再回退到包含
  该集的合集。
- 候选会标注来源站；同一信息哈希被多个站返回时只显示主来源。
- SP / OP / ED 暂不自动搜源，仍可用「本地文件」或「粘贴磁力」。
- 候选按中文字幕、内封、1080p、单集大小排序；点一行时本地已有**完整**
  缓存的资源直接本地播放，其余优先 PikPak 秒传，外挂字幕候选和 PikPak
  失败时回退 BT。
- 搜不到或搜索失败时，播放页显示原因并提供「重试」「选择资源…」「返回详情」；
  手动面板仍保留本地文件与粘贴磁力入口。
- 搜索还没结束就返回详情页时，会取消这次待开播，不会在后台突然开始播放。

### 自动选源

点本篇集数后自动执行，不再需要手动点「自动播放最佳」；资源面板里的按钮仍保留，
用于手动选择或重试：

1. 用当前排序取前 6 条候选，先按顺序检查本地 BT 缓存；有**完整**缓存的候选
   直接本地播放，跳过 PikPak 探测与取链。稀疏文件或只下了一部分不算命中。
2. 没有完整缓存时，登录 PikPak 只对前 2 条非外挂候选调用一次 `resource/list`
   探测缓存，结果缓存 10 分钟，真正取链时复用。
3. 优先选命中 PikPak 缓存的最高排序候选；都没有缓存时选排序第 1 条。
4. 只启动这一条候选。PikPak 不可用时回退同一条的 BT；外挂字幕候选直接 BT。
   自动回退或手动换源时，同样优先选本地已完整缓存的候选。
5. 磁力无效、种子里没有视频、PikPak 无缓存 / 无直链、BT 明确报错或播放器启动
   失败这类「快速失败」，最多再自动换 1 条候选。
6. 拿到 metadata 但一直没有 peer、首帧迟迟不来这类「慢失败」不自动换源，播放页
   提示「当前资源没有数据」，并保留候选列表供手动换源。

换源不弹层：有剧集面板时，当前剧集卡片右侧的切换按钮和顶栏换源按钮都会把右侧
面板的选集列表临时换成候选资源列表（带当前源勾选，再点一次切换按钮回到选集），
点哪条播哪条，切完自动回到选集。继续观看直接复用了上次的资源
时列表里只有那一两条，切换按钮不会隐藏，点开时先补搜本集候选再展示，搜索本身
不会打断正在播放的画面；没有剧集上下文的本地文件 / 磁力播放仍用顶栏弹出菜单
列出候选。自动选源不会把 BT 候选当在线镜像逐个试，避免多个死种串行等待。

### Bangumi 剧集已看

- 登录且条目在收藏里时，详情页每格剧集右上角会出现勾选圈；横幅里显示「已看 X / 总集数」。
- 点勾选圈立即写入 Bangumi（`type=2`），再点一次取消（`type=0`）；写入期间其余勾选暂时锁定。
- 「批量」菜单可标记到续播集或整部本篇；右键任意一集可标记「到本集及之前」。
  只提交尚未看过的集；网络失败时保留本机已看状态，永久错误才整体回滚。
- 离线或网络失败时，已看状态先留在本机并落盘排队；恢复网络后按账号自动重放，
  关闭应用也不会丢。设置页显示待同步条数和「立即同步」按钮。冲突时本地未同步
  的进度优先于服务端旧数据，列表与首页「待看」也会叠加这部分增量。
- 默认在播放进度达到 90% 时自动标为已看（设置 →「播放器」可关闭）；24 分钟
  正片大约在片尾曲开头触发，10 分钟以内的短片只按 90% 判断。
- 未收藏的多集条目播完只在本机记已看，详情页显示「本机已看 N 集」；等你点收藏
  （任意分类）后再把这些进度批量上传。单集条目 / 电影播完直接加入「看过」并标记。
- 设置 →「播放器」可关闭「未收藏时也在本机记录已看」；既有收藏保持原分类。
- 自动标记只对带 Bangumi 剧集 ID 的播放生效；未登录或已经看过时静默跳过，
  不打断播放。本机播放进度仍单独保存。
- 本机已看的上传失败与普通已看一样进入离线队列，恢复网络后按账号自动重放。
- 令牌缺少 `write:collection` 权限时会提示重新登录，界面回滚到写入前的状态。

### Bangumi 收藏与评分

- 详情页横幅里的收藏按钮可在想看 / 在看 / 看过 / 搁置 / 抛弃之间切换，列表随之刷新。
- 已收藏时可以点 10 个圆点评分（1–10 分），或点「清除」发 `rate=0` 取消评分；
  未收藏时评分入口不显示。
- 详情页「评价」弹层可编辑单行短评（最多 380 字），清空后保存即删除短评。
- 收藏、评分与短评都先更新界面再请求接口，失败回滚到操作前的状态并显示错误。
- 同一时间只允许一个收藏写入请求，写入期间相关控件暂时禁用。

### 观看进度与继续观看

- 进度只保存在本机，不同步 Bangumi；换设备或删除历史文件后不会恢复。
- 按番剧 ID + 集数记录，同一集换字幕组 / 资源仍沿用上次位置；没有番剧
  上下文的本地文件按路径记录，磁力按链接记录。
- 续播沿用上次实际播放方式：上次走 PikPak 才重新秒传取链；回退 BT 后记住
  BT，下次直接复用本地缓存。PikPak 记录保存原始磁力而不是临时直链。
- 续播时如果本地已有**完整** BT 缓存，会优先本地播放；稀疏文件或只下了一部分
  仍按上次播放方式，避免半截种子卡住。
- 点集、自动回退和手动换源与续播共用同一套缓存判断：完整缓存直接本地播放，
  半截缓存仍走 PikPak 或重新下载缺失片段。点已经看过的集数会直接复用该集
  上次的资源与播放方式，不再重新搜源；只有旧资源不可用时才退回搜索。
- 少于 5 秒不建记录；进度达到 90% 或自然播完会标成完成，10 分钟以上的视频
  还会在最后 100 秒兜底；完成后不再出现在「继续观看」里，也不会自动跳到片尾。
- 播放器报告 EOF 但实际进度还没达到完成阈值时按「片源提前结束」处理，
  不标记已看、不连播，避免缓存不完整或断流被误判成播完。
- 自然播完后默认 5 秒倒计时连播下一集（设置 →「播放器」可关闭）；只有详情页
  能定位到同一条目的下一篇时才生效，下一集未播出或已经是最后一集时停在「播放结束」。
- 「继续观看」卡片右侧悬停可移除；历史文件权限为 `0600`，路径和来源不会
  写进日志。

安装桌面文件（消除启动时 `App info not found for 'io.ani.AniQt'` 的 portal 警告）：

```sh
install -Dm644 packaging/io.ani.AniQt.desktop ~/.local/share/applications/io.ani.AniQt.desktop
install -Dm644 assets/icon.svg ~/.local/share/icons/hicolor/scalable/apps/io.ani.AniQt.svg
```

## 播放器为什么这样接

内嵌 libmpv 不是“把视频塞进 QML 纹理”，而是：

1. Rust 侧启动 libmpv，`vo=gpu-next`，Wayland 连接指向进程内代理（`src/player/embed/proxy`）；
2. 代理截下 mpv 提交的 dmabuf / shm 帧，交给 C++ `WaylandVideoSurface`；
3. C++ 把帧作为 Qt 窗口的 `wl_subsurface` 直接提交给合成器，Z 序在 Qt 窗口内容之下；
4. QML 只画控制条、标题栏、加载环等 2D chrome，窗口底色透明。

这样做的代价与边界：

- 只支持 Wayland（KWin 验证；需要合成器支持 `linux-dmabuf` / `viewporter`，缺失时回退 shm）；
- 父窗口必须透明，Qt 侧不能再画不透明背景盖住视频；
- mpv 自己的 OSC / 键位 / OSD 不参与交互，按键由 QML 转发；
- 不走 `QQuickFramebufferObject`，避免多一次 GPU 拷贝和与 Qt 渲染线程的耦合。

## 资源边界

- **PikPak 只做秒传取链**：磁力 → `resource/list` 拿 GCID → 秒传到根目录 `tmp` → `file_detail` 拿播放直链 → 交给播放器。
  不做网盘浏览、离线任务、下载管理、任务轮询、配额页，也不深度整合。
- **BT 用 librqbit**：播放时按需串流；退出播放器时自动转后台，只下选中的
  视频与字幕，下载任务与播放器生命周期分离，下载页负责进度、续传和删除缓存。
- v1 先手动磁力，RSS 自动搜源后置。

## 路线

- M0：可运行播放器骨架（已完成）
- M1：Bangumi 番剧库 / 搜索 / 收藏 / 详情与剧集（已完成，剧集已看 / 收藏 / 评分 / 短评可回写）
- M2：播放器体验完善（已完成，早期编号保留）
- M3：`ani-pikpak` 独立 crate（auth / http / resource / media 秒传取链，已完成；单测不碰真实账号）
- M4：librqbit BT + 本地流 + 字幕匹配（已完成）
- P0：AniBT 选集搜源与播放闭环（已完成）
- 多站资源：AniBT + 动漫花园 + Mikan + Nyaa 聚合（已完成）
- P1：本地观看进度与继续观看（已完成）
- M5-1：设置页骨架 + PikPak 账号会话（已完成）
- M5-2：PikPak 秒传取链接入播放（已完成）
- M6：打包（.desktop、AppImage）

## 验证边界

- `cargo test` 中的 Bangumi 测试只使用 mock / 录制响应，不使用真实账号或 token。
- `cargo test -p ani-pikpak` 只使用 `httpmock`，不访问 PikPak；真实登录、秒传与
  取链仍需本人账号手动验证。
- PikPak 会话测试只使用 `httpmock` 与临时目录，不访问真实账号；真实登录、
  自动重登、人机验证和钥匙串读写仍需本人账号手动验收。
- PikPak 播放取链测试用 `httpmock` 覆盖 `tmp` 目录、磁力解析、秒传与文件详情；
  真实缓存命中、签名直链和回退 BT 仍需本人账号 / 网络手动验收。
- 自动选源的候选过滤 / 去重、PikPak 探测缓存与单次回退有单测；真实死种、
  慢速 BT 和换源体验仍需本人网络环境手动验收。
- `cargo test -p ani-bt` 覆盖选片、集数 / 字幕排序、Range 解析、元数据缓存，
  以及本地回环种子串流；不访问 tracker、DHT 或外网，真实磁力播放仍需本人网络
  环境手动验收。
- QML 可以用 `QT_QPA_PLATFORM=offscreen` 加 `ANI_BANGUMI_DISABLE_AUTH=1` 做加载检查。
- 观看历史测试只使用临时目录，不读写真实用户历史；真实续播仍需在 KDE
  Wayland 下用本地文件 / BT 资源手动验收。
- 真实 OAuth、我的收藏和 KDE Wayland 播放仍需本人账号与真机手动验证；mock 结果不算真机验收。
