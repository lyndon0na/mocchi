# Mocchi 工程设计

本文描述当前实现的分层、线程模型、关键数据流和持久化边界，供改代码前快速建立
整体认识。功能清单见 [`README.md`](../README.md)，各独立 crate 的用法与限制见
各自的 `README.md`。

文档对应 `Mocchi 0.1.0`（2026-12）。架构变化时请同步更新本文；不要把它当成
产品需求或路线图。

## 1. 设计目标与约束

- **最小进程集、原生窗口**：Qt 主进程内嵌 libmpv，视频帧通过 Wayland subsurface
  直接交给合成器，不另开播放器窗口，也不把视频纹理塞进 Qt 场景图；仅首次
  WebView 嗅探按需启动独立 `mocchi-sniff` helper。
- **界面只做展示与转发**：网络、钥匙串、BT、PikPak 取链都在后台线程；GUI
  线程只发命令、排空事件和刷新属性。
- **资源按需获取**：BT 只下当前视频与匹配字幕；PikPak 只做秒传取链；搜源只
  返回候选，不提前下载。
- **WebEngine 进程隔离**：主程序不链接 / 映射 QtWebEngine，只有首次需要通用
  页面嗅探时才启动独立 `mocchi-sniff` helper，空闲启动不产生该进程。
- **无可信明文密钥**：Bangumi / PikPak 的令牌与密码只写系统钥匙串，失败就
  明确报错，不回退到本地明文。
- **Linux + Wayland**：内嵌播放依赖 `linux-dmabuf` / `viewporter` 等协议，
  当前只在 KDE Plasma Wayland（KWin）真机验证过；X11 不支持。

非目标：任意可执行插件系统、多窗口播放器、网盘文件管理、离线任务队列、
跨设备同步。数据源扩展走声明式 Kazumi 规则与 Animeko 订阅兼容层，而不是
加载任意代码。

## 2. 分层与依赖方向

```text
qml/                          QML 页面与组件，只认属性和 JSON
  │  property / signal / invokable（cxx-qt）
  ▼
src/*_bridge.rs, src/cxxqt_object.rs
  │  维护界面状态、generation、事件队列；不直接做网络和阻塞操作
  ▼
src/bangumi/, src/pikpak/, src/player/, src/session/,
src/history.rs, src/player_prefs.rs, ...
  │  业务编排、缓存、持久化、播放会话
  ▼
mocchi-source   mocchi-pikpak   mocchi-bt   mocchi-danmaku
  搜索聚合     账号/秒传/取链   BT 选片/    Bilibili / 巴哈
                                 下载/Range 流  弹幕匹配、解析与缓存
```

依赖方向是单向的：根 crate 依赖四个业务 crate 与 `mocchi-xdg`，各库不反向依赖
界面、QML 或根 crate。`mocchi-bt` / `mocchi-pikpak` / `mocchi-source` / `mocchi-danmaku` 内部不启动 mpv，
也不读写用户界面状态；需要落盘的目录统一经 `mocchi-xdg` 解析。

### 2.1 主要模块

| 位置 | 职责 |
| --- | --- |
| `src/main.rs` | 创建 `QGuiApplication`，加载 `qrc:/qt/qml/io/mocchi/qml/main.qml`，安装日志与图片缓存 |
| `src/cxxqt_object.rs` | `Player` QObject：播放状态、选源计划、BT/PikPak 编排、历史与偏好 |
| `src/bangumi_bridge.rs` | `Bangumi` QObject：登录、搜索、探索、新番更新表、收藏、详情、剧集、详情扩展模块、首页待看 |
| `src/source_bridge.rs` | `Source` QObject：按番剧 ID / 集数 / 标题搜索资源，管理 Kazumi 插件与 Animeko 订阅 |
| `src/kazumi_plugins.rs` | Kazumi 规则插件本地持久化 |
| `src/source_subscriptions.rs` | Animeko 订阅本地持久化（地址、快照与源开关） |
| `src/stream_registry.rs` | Kazumi 插件与 Animeko 订阅的流媒体源注册表及播放前解析 |
| `src/stream_webview.rs` | 按需启动 `mocchi-sniff` 的客户端：JSON 行协议、请求关联、超时 / 取消、崩溃与非零退出处理 |
| `src/pikpak_bridge.rs` | `PikPak` QObject：账号、验证码、保存的凭据 |
| `src/downloads.rs` | `Downloads` QObject + 进程内任务管理器：后台 BT 下载与缓存库 |
| `src/danmaku_bridge.rs` | `Danmaku` QObject：按来源分别请求与缓存、汇总合并去重、状态 / 错误文本、候选标题搜索 / 选择、来源开关 / 样式 / 手动匹配偏好 |
| `src/danmaku_prefs.rs` | 弹幕偏好、按集手动匹配与按条目的手动标题选择持久化（含旧 `source` 字段迁移） |
| `src/history.rs` | 观看历史：进度、续播来源与本地持久化 |
| `src/media.rs` | 播放目标共享类型：Bangumi / 资源集号、来源分类、运行时播放路线、历史与下载共用的剧集元数据 |
| `src/store.rs` | 状态目录约定与 JSON 原子写入（临时文件 + `0600` + rename） |
| `src/bangumi/worker.rs` | 单线程 Bangumi worker：网络、缓存、快照、写回与重试 |
| `src/bangumi/on_deck.rs` | 首页「待看 / 等更新 / 继续」的纯计算 |
| `src/bangumi/page.rs` | 分页合并：按 id 去重、推进 offset、计算 `hasMore` |
| `src/bangumi/airtime.rs` | BangumiExtLinker 映射 + AniList 单条 / 整周放送时刻 |
| `src/bangumi/schedule_catalog.rs` | `bangumi-data` 固定放送周期目录、下载与 7 天缓存 |
| `src/pikpak/worker.rs` | 单线程 PikPak 服务：账号会话、播放取链、刷新直链 |
| `src/pikpak/stream.rs` | PikPak 本地多连接 Range 代理 |
| `src/player/embed/` | 进程内 libmpv、Wayland 代理、视频帧、字幕与 Anime4K |
| `crates/mocchi-sniff/` | 独立 QtWebEngine 嗅探 helper：在 `QGuiApplication` 前初始化 WebEngine，串行处理嗅探请求并清理页面 / profile |
| `crates/mocchi-danmaku/` | 弹幕数据层：Bilibili WBI 搜索 / 分集 / 分段 protobuf，巴哈姆特搜索 / 分集 / JSON 弹幕，bangumi-data 站点映射、候选标题搜索、标题匹配、缓存与手动匹配解析；按来源单次获取，跨来源合并由桥接层完成 |
| `cpp/` | Wayland presenter、视频 sub-surface、图片缓存、平台适配 |
| `qml/` | 页面、通用控件与播放器控制层 |

### 2.2 资源边界

- **PikPak 只做秒传取链**：磁力 → `resource/list` 拿 GCID → 秒传到根目录
  `tmp` → `file_detail` 拿播放直链 → 交给播放器。不做网盘浏览、离线任务、
  下载管理、任务轮询、配额页，也不深度整合。
- **BT 用 librqbit**：播放时按需串流；退出播放器时自动转后台，只下选中的视频
  与字幕，下载任务与播放器生命周期分离，下载页负责进度、续传和删除缓存。

## 3. 线程模型

| 执行体 | 生命周期 | 负责 | 不负责 |
| --- | --- | --- | --- |
| Qt GUI 线程 | 进程 | QML、桥接属性、C++ presenter、`tick` 排空事件、历史/偏好落盘 | 网络、BT、PikPak 取链 |
| Bangumi worker | 首次需要时启动（进程内常驻） | Bangumi API、OAuth、钥匙串、缓存与快照、写回重试 | 播放与 UI |
| Source worker | 首次需要时启动（进程内常驻） | 并行查询内置 / Kazumi 插件 / Animeko 订阅源，拉取规则与订阅，合并排序、内存缓存 | 下载与解析视频 |
| 弹幕请求线程 | 每次来源请求 | `mocchi-danmaku` 按来源匹配、拉取与缓存，结果入队 | 界面、跨来源合并与去重 |
| 流媒体解析线程 | 每次解析 | 按 Kazumi / 订阅源配置换取直链与请求头，必要时通过 JSON 协议请求 `mocchi-sniff` | UI、BT、PikPak |
| `mocchi-sniff` helper | 首次嗅探按需启动，跨请求复用 | 无头 QtWebEngine 通用脚本 hook、媒体请求拦截、页面 / profile 清理 | 主界面、网络搜源、BT / PikPak |
| PikPak worker | 首次需要时启动（进程内单例） | 账号会话、磁力解析、秒传、取链、刷新直链 | UI、BT |
| BT 共享运行时 | 进程（单例） | 所有播放与下载任务共享的 2 线程 tokio runtime | 界面 |
| BT 共享 Session | 进程（单例） | 单一 librqbit Session、DHT、listener 与 BT 总限速 | 各 torrent 的选片与生命周期 |
| BT Range 服务 | 每次串流 | `127.0.0.1` 上的 axum Range 服务 | 选片与下载策略 |
| PikPak Range 代理 | 每次 PikPak 串流 | tiny_http 接入 + 8 个分块下载线程 + 首块对冲线程 | 账号与取链 |
| mpv 线程 | 进程（首次播放创建，跨集复用） | libmpv 事件循环、属性、字幕、进度汇总 | Qt 窗口 |
| Wayland 代理线程 | 随 mpv 引擎 | 截获 mpv 提交的 dmabuf / shm 帧 | 合成与显示 |
| 下载管理器 | 进程 | 任务表、状态持久化、缓存库扫描 | 独立工作线程（事件由各 BT 会话产生） |

约束：

- GUI 线程可以 `send` 命令、短暂加锁取队列，但不会等待网络或 BT 初始化。
- 后台线程只把事件 `push` 进 `Arc<Mutex<Vec<_>>>`，由 GUI 定时 `tick` 排空。
- Bangumi、Source、PikPak 和嵌入播放的请求都带 `generation`；响应 generation
  不匹配就直接丢弃，避免旧请求覆盖新页面或新播放。BT 会话则由 `StopToken`
  和“换会话即丢弃旧句柄”保证取消。
- 播放上下文、BT 会话和 PikPak 代理由 `PlayerRust` 持有；转入后台下载时，
  BT 会话所有权移交给 `Downloads`。PikPak 会话由单例 `Service` 持有。

## 4. QML 边界约定

桥接层使用 cxx-qt 暴露 QObject：

- 标量状态用 `#[qproperty]`；
- 列表和结构化数据统一序列化成 JSON 字符串（如 `searchJson`、`sourcesJson`），
  由 QML `JSON.parse`；
- 命令用 `#[qinvokable]`，C++ / QML 侧名称通过 `#[cxx_name]` 显式指定
  camelCase；
- 事件用 `changed` 通知整体刷新；播放器把高频字段拆成 `progressChanged`
  （`position` / `duration`）和 `transferChanged`（`btProgress` / `btStatus` /
  `cacheRangesJson`），避免每 100 ms 的进度刷新触发页面整体同步；另有
  `watchedThresholdReached` / `playbackEnded` 两个语义信号。

QML 侧有两个定时器：

- `qml/main.qml` 在窗口活动时每 100 ms（非活动时 500 ms）调 `bangumi.tick()`、
  `source.tick()`、`pikpak.tick()`、`downloads.tick()`；
- `qml/pages/PlayerPage.qml` 每 100 ms 调 `backend.tick()`，并轮询 mpv 的位置、时长、
  缓冲、音量、倍速等属性。

因此桥接层不依赖 Qt 事件循环的内部信号机制，所有跨线程结果都通过“队列 + tick”
进入 GUI。这样做的好处是线程边界清楚、容易测试；代价是最多约一个 tick 的显示
延迟。

页面由 `Loader` 按路由懒加载；普通页面间只额外保留上一个 `Loader` 页面，
回到继续页、进入播放器或离开详情 / 播放器后卸载页面主体，避免已访问页面永久
占用场景图、纹理和绑定。退出前台的页面先进入 `retiringRoutes`，等转场动画结束
后才真正卸载，避免点击侧栏时同步销毁整棵树；详情页的左右栏也只在详情页激活或
播放器覆盖时加载，并延迟卸载以吸收快速往返。离开播放器页会清空弹幕桥接结果，
重新进入时从磁盘缓存恢复。

路由切换、页面卸载和页面激活都避开点击同步路径：页面激活与 JSON 重建通过
`Qt.callLater` 合并延后，未展开的筛选面板、骨架屏和隐藏弹窗内容按需加载；
追番收藏网格和时刻表行使用 `GridView` / `ListView` 虚拟化，海报架也只在滚动
附近创建卡片。路由稳定约 1.5 秒后 `main.qml` 调用 `Player.purgeImageCache` 清理
Qt Quick 未引用图片与共享圆角遮罩缓存；再空闲更久才调用 `Player.trimMemory`
触发 QML GC 与 `malloc_trim`，窗口失焦或最小化时则尽快完成两段回收，防止浏览
页面后图片与堆页长期滞留，也不打断点击和转场。搜索等页面状态在卸载后重新从
桥接属性恢复，不保留临时滚动位置。启动时还会把 glibc 的 mmap 阈值固定为
1 MiB（未显式覆盖 `MALLOC_MMAP_THRESHOLD_` / `GLIBC_TUNABLES` 时），避免
glibc 动态抬高阈值后，解码器多线程的大块视频帧缓冲落进各线程 arena 并在退出
播放后无法被 `malloc_trim` 回收。

`RoundedImage` 的圆角遮罩由 `cpp/rounded_mask_item.*` 提供：按物理像素尺寸和
圆角半径生成共享的 `QImage`/`QSGTexture`，通过 `QSGTextureProvider` 交给
`MultiEffect.maskSource`，避免为每张图片创建独立离屏 layer 与 4x MSAA 纹理。

## 5. 关键数据流

### 5.1 番剧浏览与写回

```text
QML 搜索 / 探索 / 详情 / 追番
  → Bangumi QObject 发 Command，并递增对应 generation
  → Bangumi worker 查缓存 / 调 API / 合并首页数据
  → Event 入队
  → tick 校验 generation 后更新 JSON 属性
```

几个约定：

- 读缓存优先：探索、新番更新表、详情、剧集、吐槽、放送日历与详情扩展模块（角色 / 关联 / 推荐）都有 TTL；
  过期数据可以先展示再后台刷新；探索首屏和首页待看还会在启动时同步恢复本地快照。
  追番列表第一页按分类在内存中复用 60 秒，手动刷新、收藏或进度变更后失效。
- 启动时 `hydrateLocal` 只读本地快照，不联网、不读钥匙串；真正需要账号时才
  校验会话。
- 已看、收藏分类、评分、短评采用乐观更新：先改本地状态，写失败回滚并提示。
- 未收藏条目的已看状态先记在本机，收藏后再上传；待同步记录有退避重试。
- 首页待看由 `on_deck` 纯函数根据在看收藏、收藏进度、放送日历与剧集计算，
  不在 QML 里重复业务规则。
- 放送时刻优先用 BangumiExtLinker 的 `bgm_id -> anilist_id` 映射，再按标题、
  年份与集数校验；失败才退回 AniList 标题搜索。映射和整季时刻都落缓存。新番
  更新表由 AniList `airingSchedules` 主动发现本周的放送，`bangumi-data` 提供
  AniList ↔ Bangumi 映射、中文标题、首播时间与固定档期，Bangumi 日历补充元数据
  并并入未被覆盖且仍在放送的当前条目；早于本周完结、首播晚于本周或早于目录首播
  时间的节点过滤。`bangumi-data` 未收录的 AniList 条目用 BangumiExtLinker 反向
  映射补 Bangumi ID，仍无唯一映射时以负的 AniList media ID 占位展示，点击改为按
  标题搜索。Bangumi 日历失败时仍用 AniList 与 `bangumi-data` 展示排期，无法确定
  时刻的条目按星期留在「待定」区。

### 5.2 搜源

```text
SubjectPage 选定集数
  → Source.search(subjectId, episode, titlesJson)
  → mocchi-source 并行查询 AniBT / AnimeGarden / Mikan by-id / 动漫花园 / Mikan / Nyaa，
    以及已启用的 Kazumi 规则插件与 Animeko 订阅源（rss / json-api / web-selector）
  → 每站尝试全部标题别名并合并单集与合集；按信息哈希去重
  → 按集数、字幕、分辨率、大小、片源、发布时间排序
  → releasesJson 回投 QML
```

`Source` worker 内还有 10 分钟、最多 64 条的内存缓存。标题会补充 Bangumi
别名与 AniList 缓存标题，但最多尝试 6 个标题。`mocchi-source` 会给整轮搜索
20 秒预算，超时返回其它站点已拿到的结果；候选标题会剔除字幕组 / 元数据后做
完整别名匹配。

Kazumi 规则由 `crates/mocchi-source/src/kazumi.rs` 按规则 JSON 的 `searchMode` /
`chapterMode` 走 XPath 或 API 路径；`crates/mocchi-source/src/kazumi_import.rs` 只负责
规则 JSON / `kazumi://` 链接 / 规则仓库目录的解析与抓取，不内置站点或默认
仓库。规则插件和仓库订阅记录写入 `source-kazumi-plugins.json`，启动时注册到
全局 `source_ref` 表（`kz:<id>`，`factory_id = "kazumi"`）；订阅总开关与规则
开关共同决定规则是否参与搜索。

Animeko 订阅由 `crates/mocchi-source/src/subscription.rs` 解析 `schemaVersion ≤ 2` 的
JSON（包括旧格式 `exportedMediaSourceDataList.mediaSources`），按 `factoryId`
构建 `rss` / `json-api` / `web-selector` provider；未知工厂或过高版本只会让
对应源不可用，不会阻断其它源。订阅记录写入 `source-subscriptions.json`，启动
时按 `sub:<subscription-id>:<source-id>` 注册到同一张全局 `source_ref` 表。

### 5.3 从选集到开播

```text
选集 / 粘贴磁力
  → playBest / openRelease / openMagnet
  → source_plan::plan：过滤空源、去重、最多 6 条，标注是否可走 PikPak
  → 本地已有完整 BT 缓存？直接走 BT
  → 否则探测前两条 PikPak 候选（最多 8 秒）
  → 选中的候选：
       prefer_pikpak 且未命中完整缓存 → PikPak 取链
       其他 / PikPak 不可用            → BT
  → 内嵌 mpv 播放
```

流媒体候选（Kazumi 规则与 Animeko `json-api` / `web-selector`）在
`Release::torrent_url` 中携带稳定的 `anistream:v1:` 引用；播放前由解析线程按
`source_ref` 取回源配置，通过 `resolve_stream` 换成直链与请求头。Kazumi 与
`web-selector` 先做静态 HTTP 与通用媒体地址提取；静态页面找不到媒体地址时，
解析线程经 `src/stream_webview.rs` 按需启动独立可执行文件 `mocchi-sniff`，通过
stdin/stdout 的 JSON 行协议发送带 `id` 的嗅探请求。helper 在创建
`QGuiApplication` 之前初始化 QtWebEngine，随后在串行任务里加载临时无头页面：
脚本只做通用 hook（fetch / XHR 的 `#EXTM3U` 响应、`video` / `source` /
`iframe` 扫描、媒体请求拦截），不内置站点规则；每个任务结束或取消时销毁页面、
解除 interceptor 并删除临时 profile。客户端按 `id` 关联结果，处理重复请求、
超时取消、helper 崩溃 / 非零退出与按需重启；helper 的 Qt / WebEngine 日志固定
写入 stderr，协议 stdout 由独立描述符独占。`json-api` 直接走声明式 HTTP 请求，
不使用 WebView。播放页入口地址与请求头由 `crates/mocchi-source/src/stream.rs` 的
`PlaybackPageRequest` 统一准备，静态解析与 WebView 嗅探使用同一份信息。

自动选源的状态机在 `PlayerRust::AutoPlan`：

- `Probing`：探测前两条 PikPak 缓存；超时按原排序开播。
- `Starting`：只启动一条候选；PikPak 取链失败或超时先回退同一条的 BT。
- `Playing`：已经出画面，之后失败不再静默换源。
- `Stopped`：自动尝试结束，保留候选供手动换源。

启动失败或超时按顺序自动尝试下一条候选，直到成功或候选耗尽；已经出画面后中断时
停止并留给用户手动换源。手动 `playNextSource` / `playSource` 会关闭自动切换，
所选候选失败后不再静默换源。
失败的流媒体候选记录在当前 `AutoPlan` 的 `failed_keys` 中并随 `sourcesJson`
下发给界面标灰禁用；自动切换、`playNextSource` 和手动 `playSource` 都会跳过，
切换剧集或重新开播的新计划会清空，`previewSources` 重搜同一集时保留已有标记。

自动选源按 `source-prefs.json` 的播放优先级分成两个搜索阶段。`Source` 的
`searchScoped` 支持 `stream`（只查 Kazumi / Animeko 流媒体源）、`bt`（只查内置
BT 源）和 `all`（手动换源面板使用）；搜索缓存键也包含这个范围。流媒体优先先搜
`stream`，全部线路都失败且该阶段搜索结束后才搜 `bt`；BT 优先顺序相反，不会在
开播前同时查询两类来源。

每个阶段内部采用渐进模式：首个候选快照到达就调用 `playBest` 开播，后续
`Partial` 快照通过 `updateAutoSources` 更新 `AutoPlan`。搜索未结束时若已尝试的
候选全部失败，状态机停在 `Stopped` 等待新候选；当前阶段候选全部失败且
`search_pending` 为 false 时，`autoExhausted` 置位，QML 才启动另一阶段搜索。
`update_auto_sources` 会按最新优先级与番剧样本重新排序候选，同时保留当前候选。
手动选源同样会关闭自动切换；手动换源面板的 `search` 仍使用 `all` 范围。

### 5.4 PikPak 取链

```text
磁力
  → mocchi-pikpak：resource/list 拿文件清单与 GCID
  → 查找 / 创建根目录 tmp
  → 秒传到 tmp（同名文件复用）
  → file_detail 拿播放档位与直链
  → 同族 CDN 候选地址
  → RangeProxy（或 MOCHI_PIKPAK_STREAM=0 时直接给 mpv）
```

`src/pikpak/playback.rs` 额外维护两类缓存：

- 磁力文件清单：内存中 10 分钟，最多 32 条；
- 已解析的临时文件 id：按账号写入 `file-ids.json`，30 天有效，最多 64 条。

本地多连接代理把文件切块，由 8 个线程并发拉取；起播先凑齐开头 1 MiB 窗口，
再放开全部并发。所有 CDN 节点都冷却后，代理按 10 秒节流刷新一次直链，保留
已下载分块和播放器连接；刷新后仍失败才让本次播放报错。

### 5.5 BT 串流与后台下载

```text
磁力 / .torrent URL
  → 读取本地元数据缓存；没有才联网解析
  → 选视频；合集无法确定集数时发出 Candidates
  → only_files = 当前视频 + 匹配字幕
  → 播放模式：本地 127.0.0.1 Range 服务 → mpv
  → 下载模式：不启动 HTTP，服务下完选中文件
  → 完成后保持会话，让 rqbit 继续上传已有分片
```

播放退出时，已选定文件的 BT 会话可以转成后台任务；`Downloads` 接管会话与
事件队列，继续在后台下载。所有 BT 任务共享一个进程级 librqbit `Session`、
tokio runtime、DHT 和 listener，BT 总限速只设在共享会话上；任务独立停止、选片
和做种。同一 torrent 由 per-task lease 管理：每个任务登记自己的文件选择，
`only_files` 取所有 lease 的并集，进度按各自选中的文件统计；最后一个 lease
结束时才移除 torrent。下载完成后任务转入「做种中」，继续上传已有分片；不做种
时由用户停止或进程退出时停止。任务元数据写入 state 目录，进程退出后
未完成任务在下次启动时标记为「已中断」，由用户决定继续或删除；做种任务会记录
做种意图，下次启动重新校验完整缓存后自动恢复上传。

缓存库需要的历史信息由 `PlayerRust` 在历史变化时推送快照，`Downloads` 不再
单独打开一份 `HistoryStore`；只有影响归组的变化才标脏，下一次 `tick` 再重建
分组，播放进度更新不会反复扫描缓存目录。启动时的 `.torrent` 解析、缓存文件
扫描与任务完整度核对，以及后续缓存库刷新都在后台扫描线程完成，结果送回
GUI 线程的 `tick` / `ensure_library_view` 后再应用。

### 5.6 内嵌播放器

```text
PlayerRust
  → embed::start
      ├─ 首次播放创建 UnixStream 对，替换 mpv 的 WAYLAND_SOCKET
      ├─ mocchi-embed-mpv 线程运行 libmpv
      └─ 代理线程接收 mpv 的 Wayland 请求
            └─ 截获 dmabuf / shm 帧
                  → C++ WaylandVideoSurface
                        → 父窗口下的 wl_subsurface
                              → 合成器直接合成
```

QML 只画控制条、标题、加载环等 2D 内容；窗口背景透明，视频 surface 在 Qt
内容下层。mpv 的 OSC、OSD 和原生窗口都不参与交互，按键由 QML 转发。

视频链路的取舍：

- 只支持 Wayland（KWin 验证；需要合成器支持 `linux-dmabuf` / `viewporter`，
  缺失时回退 shm）；
- 父窗口必须透明，Qt 侧不能再画不透明背景盖住视频；
- mpv 自己的 OSC / 键位 / OSD 不参与交互，按键由 QML 转发；
- 不走 `QQuickFramebufferObject`，避免多一次 GPU 拷贝和与 Qt 渲染线程的耦合。

内嵌 mpv 与 Wayland 代理按进程复用：切集、自动连播、重试和换源都通过
`loadfile replace` 替换文件，不重建 mpv、Vulkan 设备或代理线程。每集开播前会
重新套用音量 / 静音 / 倍速 / 暂停、字幕样式、音轨与字幕偏好、HTTP 请求头、
demuxer 缓存限制、Anime4K、续播位置和标题，切集期间代理还会丢弃旧文件的尾帧。
旧文件的 `StartFile` / `FileLoaded` / `EndFile` 按 mpv playlist entry id 与目标
路径过滤，GUI 侧再用 `embed_generation` 隔离迟到的 `Progress` / `Stopped`。

只有渲染后端或引擎相关配置变化、mpv / 代理异常退出，或用户真正退出播放器时才
回收引擎；`embed::close` 异步等待 mpv 与代理退出并归还内存，之后再次进入播放器
会新建引擎。文件级加载失败保留当前引擎，供重试或换源继续复用。

`embed` 线程把结果回投成 `StartEvent`：

- `Ready`：首帧文件已加载，字幕已挂载；
- `Progress`：约每 5 秒汇总一次播放位置；
- `Stopped`：正常停止或 EOF，带最后进度；
- `Failed` / `Cancelled`：失败或主动取消。

所有回投事件带 `embed_generation`；换片后旧会话的迟到事件不会影响新会话。

### 5.7 进度、已看与连播

- 播放中由 `ProgressTracker` 按 5 秒聚合，GUI 同时从 mpv 轮询实时位置。
- 少于 5 秒不创建续播记录；达到 90% 视为看完；10 分钟以上长片额外允许最后
  100 秒算完成。
- 达到阈值时发 `watchedThresholdReached`，由 QML 调 Bangumi 桥接写回；
  `autoMarkWatched` 关闭时不发。
- 自然 EOF 且已看完才发 `playbackEnded`，QML 据此连播；提前 EOF 会忽略，
  避免片源问题误标已看或跳集。
- 同一集用 key 去重，防止进度轮询重复触发写回或连播。

### 5.8 弹幕

```text
播放上下文 / 来源开关变化
  → Danmaku.load / setBilibiliEnabled / setBahamutEnabled
  → 对每个开启来源并行起后台线程，分别调用 mocchi-danmaku::Client::fetch
  → 成功或失败结果按来源写入 outcomes
  → 合并已返回的成功来源：跨来源完全相同的弹幕（时间 / 模式 / 颜色 / 文本）去重
  → commentsJson / commentCount / bilibiliCount / bahamutCount / error 回投 QML
```

- 两个来源开关默认都开启，可任意组合，也允许都关闭；都关闭时不发起请求。全局
  「显示弹幕」开关独立，关闭后保留来源开关与已缓存结果。
- 当前播放上下文下按来源分别保留成功或失败结果：关闭来源立即从合并画面剔除其
  弹幕（已无可用已加载来源时清空），重新开启复用缓存（失败也复用，需「刷新」重试）；
  `reload` 强制重拉当前开启的全部来源。
- 合并按 Bilibili → 巴哈姆特顺序拼接弹幕，只去除跨来源完全相同的条目；内部仍
  保留来源标签、作品名 / 集标题拼接。QML 在「显示弹幕」行显示已加载总数，并用
  两个来源的 `bilibiliCount` / `bahamutCount` 渲染数量角标，不展示作品名、集数或
  来源明细；数量为 0 的角标和按钮使用中性色，数量大于 0 才使用高亮色。错误按
  失败来源记录，自动匹配的 `NotFound` / `Empty` 不显示；其他失败在多来源时以
  `Bilibili：` / `巴哈姆特：` 前缀拼接。
- 每个来源独立按“按集手动匹配 > 按条目的手动标题 > `bangumi-data` 站点映射 >
  标题搜索”求值；手动匹配或手动标题变化使某来源失效时，若还有另一个已加载的开启
  来源，立即只合并显示仍有效的来源（被失效来源的旧弹幕立刻移除），等新结果到达后
  再合并；只有没有其他已加载开启来源时，才保留旧画面直到新结果到达（新结果失败时
  也保留旧画面并显示错误）。
- 手动匹配按 `subjectId:episodeId` 保存，只作用于可识别出的来源（`ss`/`md`/B 站
  链接 → Bilibili；`baha:`/巴哈链接/纯数字视频 sn → 巴哈姆特），并只使该来源缓存
  失效；无法识别的串让两个来源都尝试解析并报错。手动标题按 `subjectId:source`
  保存，选择候选只影响候选所属来源，不再切换来源开关；清除手动标题只重拉此前存在
  手动标题的来源。
- 偏好写入 `danmaku.json`（`bilibili_enabled` / `bahamut_enabled`）；读取旧版单个
  `source` 字段时迁移为两个开关（`auto` → 都开启，`bilibili` → 仅 B 站，
  `bahamut` → 仅巴哈），其余偏好保持不变。

## 6. 持久化与安全边界

### 6.1 钥匙串

系统钥匙串 service 固定为 `io.github.lyndon0na.Mocchi`：

| 用户名 | 内容 |
| --- | --- |
| `bangumi.oauth` | Bangumi access / refresh token 等会话 JSON |
| `pikpak.session` | PikPak 会话与令牌 |
| `pikpak.credentials` | 用户明确选择保存的用户名与密码 |

钥匙串不可用时会话操作直接失败并提示，不会写明文文件。

### 6.2 config 目录

默认根目录为 `$XDG_CONFIG_HOME/mocchi`，未设置时为 `~/.config/mocchi`：

| 文件 | 内容 |
| --- | --- |
| `player.json` | 音量、静音、倍速、字幕样式、语言偏好等 |
| `source-prefs.json` | 内置源总开关与站点开关、扩展源总开关、来源优先级 |
| `stream-scores.json` | 按番剧与流媒体线路记录的平均实测码率、播放次数、失败次数与最近失败时间；v2 起样本键包含 `subject_id` |
| `source-kazumi-plugins.json` | Kazumi 规则插件、仓库订阅、启用状态与最近错误 |
| `source-subscriptions.json` | Animeko 订阅地址、成功快照、源开关与最近错误 |
| `danmaku.json` | 弹幕全局开关、来源开关（`bilibili_enabled` / `bahamut_enabled`）、样式 / 偏移 / 屏蔽词、按集手动匹配与按条目的手动标题；读取旧 `source` 字段时迁移 |

旧版本放在 state 目录的 `player.json`、`source-prefs.json` 与
`source-kazumi-plugins.json` 会在首次启动时自动迁移到 config 目录；
`pikpak/file-ids.json` 会迁移到 cache 目录，Bangumi 的
`bangumi/v1/pending-episode-watches.json` 与
`bangumi/v1/local-episode-watches.json` 会迁移到 state 目录。

### 6.3 state 目录

默认根目录为 `$XDG_STATE_HOME/mocchi`，未设置时为 `~/.local/state/mocchi`：

| 文件 | 内容 |
| --- | --- |
| `playback.json` | 观看历史、播放位置、来源与完成状态 |
| `downloads.json` | 后台下载任务记录 |
| `search-history.json` | 最近 8 条搜索词 |
| `home-hidden.json` | 首页手动移除的条目与隐藏时间 |
| `pikpak/device-id` | PikPak 设备 id（权限 0600） |
| `bangumi/v1/pending-episode-watches.json` | 断网时待同步的已看操作 |
| `bangumi/v1/local-episode-watches.json` | 未收藏条目的本机已看记录 |

### 6.4 cache 目录

默认根目录为 `$XDG_CACHE_HOME/mocchi`：

| 路径 | 内容 |
| --- | --- |
| `bangumi/v1/` | Bangumi API 缓存、会话快照、AniList 映射与时刻 |
| `bt/` | BT 选择性下载的视频与字幕 |
| `meta/` | `.torrent` 元数据缓存（最多 256 条） |
| `subs/` | 外挂字幕临时文件 |
| `shaders/anime4k-v4.0.1/` | 内置 Anime4K 着色器 |
| `danmaku/` | 弹幕批次与播放上下文缓存（6 小时 TTL）、`bangumi-data-map.json` 站点映射缓存（7 天 TTL） |
| `qml-network/` | Qt 网络图片磁盘缓存（上限 256 MB） |
| `pikpak/file-ids.json` | PikPak 临时文件 id 缓存 |

PikPak 本地串流使用预分配临时文件，打开后立即 unlink，退出时由内核回收；
优先放 cache 目录，失败时回退系统临时目录。

标题栏调色板的临时文件优先写入 `$XDG_RUNTIME_DIR/io.github.lyndon0na.Mocchi/titlebar`；
`XDG_RUNTIME_DIR` 缺失或不安全时回退到临时目录下按 UUID 创建的私有目录，
退出时清理。

### 6.5 隐私与日志

- 直链和带签名的 URL 不写日志；`mask_url` 只保留主机名。
- 观看历史的 source key 使用类型前缀 + FNV-1a 哈希，不暴露完整磁力或 URL。
- BT / PikPak 本地 HTTP 只绑定 `127.0.0.1`，URL 带随机令牌。
- 会话快照只含昵称、头像地址和收藏列表，不含 token 或密码。
- Animeko 订阅源参数与快照只保存在本机 `source-subscriptions.json`（权限 0600），
  可能包含用户提供的认证头或 Cookie；界面快照不下发源参数，日志也不打印订阅内容。

## 7. 失败处理与回退

| 场景 | 行为 |
| --- | --- |
| PikPak 未登录 / 未启用 | 直接走 BT，不报错 |
| PikPak 取链失败 / 超时 | 回退同一条候选的 BT |
| PikPak 播放中所有节点失败 | 按 10 秒节流刷新直链；仍失败则结束本次播放 |
| Kazumi / `web-selector` 静态播放页解析失败 | 按需启动 / 复用 `mocchi-sniff` 继续嗅探；helper 不可用、崩溃或非零退出时回退静态解析错误 |
| 流媒体解析失败 / 超时 | 当前候选失败，自动选源继续尝试下一条候选 |
| 自动选源候选启动失败 / 超时 | 按顺序尝试下一条候选 |
| 全部候选启动失败 / 超时 | 停止并保留候选，等用户手动换源 |
| Bangumi 会话校验网络失败 | 1 / 2 / 4 秒退避重试，继续显示上次内容 |
| Bangumi 写回失败 | 回滚乐观更新并提示 |
| 弹幕部分来源失败 | 继续显示已成功来源的弹幕，错误行标出失败来源与原因（消息未带来源名时加 `Bilibili：` / `巴哈姆特：` 前缀） |
| 弹幕自动匹配未命中 / 全部失败 / 都关闭 | 未命中不显示错误；真正失败显示原因；「显示弹幕」开关展示实际启停状态，无弹幕时显示当前匹配状态；均不阻塞播放 |
| 下载中退出程序 | 任务标记为已中断，下次可继续 |
| 做种中退出程序 | 下次启动自动恢复做种，只上传本地已有分片 |

超时常量集中在 `src/cxxqt_object.rs`：

| 常量 | 值 | 用途 |
| --- | --- | --- |
| `AUTO_PROBE_TIMEOUT` | 8 秒 | 自动选源探测 PikPak 缓存 |
| `AUTO_PIKPAK_TIMEOUT` | 25 秒 | 自动选源的 PikPak 取链 |
| `PIKPAK_RESOLVE_TIMEOUT` | 75 秒 | 手动播放的 PikPak 取链 |
| `AUTO_BT_START_TIMEOUT` | 20 秒 | 自动选源的 BT 起播 |
| `STREAM_RESOLVE_TIMEOUT` | 45 秒 | 自动选源的流媒体取链与起播 |
| `AUTO_PLAN_LIMIT` | 6 | 自动选源候选上限 |

## 8. 构建与资源清单

`build.rs` 是构建清单的唯一入口：

- `QML_FILES`：所有 QML 文件，注册到 `io.mocchi` 模块；
- `CPP_FILES` / `CPP_HEADERS`：C++ 源文件与头文件；
- `CxxQtBuilder::files`：cxx-qt 桥接文件（`cxxqt_object.rs`、
  `bangumi_bridge.rs`、`source_bridge.rs`、`pikpak_bridge.rs`、
  `downloads.rs`、`danmaku_bridge.rs`）。

新增 QML、C++ 或桥接文件时必须同步这里，否则不会编译或打包。`cpp/protocol/`
下的 Wayland 协议代码由构建脚本生成后纳入版本管理，不要手改生成头。

## 9. 已知限制与设计取舍

- **只支持 Wayland**：X11 没有内嵌视频 surface 路径；离屏检查只能验证 QML
  加载，不能验证真实视频输出、全屏和 HDR。
- **单 PikPak worker**：账号与播放取链共用一条线程，首次需要 PikPak 时才启动，
  令牌刷新只有一份状态；代价是长时间取链会延迟同一时刻的账号命令。
- **下载管理没有独立常驻线程**：任务状态由 GUI tick 驱动，BT 会话和缓存目录
  扫描各自在后台线程；这减少了共享状态，但任务很多时状态刷新会受 tick 频率影响。
- **自动选源逐条尝试候选**：单条候选可能等待超时，但会按排序尝试到成功或
  候选耗尽为止。
- **本地 HTTP 服务面向本机**：BT Range 服务与 PikPak 代理都只绑定回环地址，
  依赖随机令牌，不做局域网共享。
- **不持久化 PikPak 离线任务**：PikPak 只做秒传取链，应用退出后不保留远端
  任务或下载队列。
- **WebView 嗅探只做通用 hook**：Kazumi 与 `web-selector` 静态解析失败时才启动
  `mocchi-sniff` 并在独立进程中加载无头 QtWebEngine，不执行规则中的任意脚本，
  也不支持人工验证码；`json-api` 不使用 WebView。
- **UI 设计稿只有静态页**：`design/home-redesign.html` 是视觉参考，不是可执行
  组件库；实际样式以实现为准。

## 10. 维护建议

- 改播放链路前先确认三件事：谁拥有会话、取消信号是什么、事件 generation
  在哪里校验。
- 新增后台请求时沿用现有模式：`Command` + `Event` + `generation` + `tick`，
  不要在 GUI 线程直接阻塞。
- 新增持久化数据时先判断它属于 state 还是 cache，并考虑权限、版本号与损坏
  文件容错。
- 改 PikPak / BT / 搜源优先改独立 crate 并在 crate 内补测试，桥接层只做状态
  转发。
- 真实账号、真实磁力、tracker 和 KDE Wayland 真机验证仍需手动完成；mock
  测试不等于真机验收。
