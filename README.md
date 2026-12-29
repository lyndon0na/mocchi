<p align="center">
  <img src="assets/icon.svg" width="72" height="72" alt="Mocchi">
</p>

<h1 align="center">Mocchi</h1>

<p align="center">
  Linux 原生番剧客户端 · Bangumi 追番 · 多源搜源 · PikPak / BT 播放
</p>

<p align="center">
  <img alt="License" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Linux%20%2F%20Wayland-lightgrey">
  <img alt="Rust" src="https://img.shields.io/badge/rust-2021-orange">
  <img alt="Qt" src="https://img.shields.io/badge/Qt-6-green">
  <img alt="Version" src="https://img.shields.io/badge/version-0.1.0-yellow">
</p>

Mocchi 是一个面向 Linux / Wayland 的桌面番剧客户端。它用 Bangumi 管理追番进度，
从 AniBT、AnimeGarden、Mikan、动漫花园、Nyaa 聚合资源，优先走 PikPak 秒传，
失败自动回退 BT，并在同一窗口内用 libmpv 播放；也可以导入 Kazumi 声明式规则
JSON 与 Animeko 数据源订阅，把订阅里的 RSS 与流媒体源作为额外搜源。

> 当前版本为 `0.1.0`，源码构建与本地 Flatpak 打包可用；不发布到
> Flathub，AppImage 与发行版安装包尚未提供。

## 特点

- **Linux 原生**：Rust + cxx-qt/QML，视频帧通过 Wayland subsurface 交给合成器，
  不套 Electron，也不另开播放器窗口。
- **XDG 目录**：配置、缓存、状态与运行时文件分别遵循 XDG Base Directory 规范。
- **Bangumi 驱动**：探索、搜索、收藏、详情与剧集列表都在应用内完成，已看、评分、
  短评可以回写。
- **多源自动选源**：按集数、字幕、分辨率和资源标签排序，可设置 BT / 流媒体优先；
  流媒体线路按当前番剧的码率与失败记录自动评分；优先探测 PikPak 缓存，失败自动
  回退 BT，启动失败或超时按顺序自动尝试剩余候选。
- **Kazumi 规则插件兼容**：设置页可导入 Kazumi 规则 JSON、规则数组、
  `kazumi://` 分享链接、单条规则地址或规则仓库地址，不内置任何站点规则或默认
  仓库；仓库会保存为可整体开关、刷新、删除的订阅，并保留每条规则自己的开关。
  XPath / API 搜索与选集作为额外在线播放源接入，播放前先静态解析 m3u8 / mp4
  等直链与请求头，静态页面找不到媒体地址时按需启动独立 `mocchi-sniff` helper，
  在无头 QtWebEngine 页面里做通用脚本嗅探；Animeko `web-selector` 也复用同一
  嗅探器，主程序本身不链接或映射 QtWebEngine。需要人工验证码交互的规则仍会
  明确提示无法处理。
- **Animeko 订阅兼容**：设置页可添加 schemaVersion ≤ 2 的订阅 JSON，兼容
  `rss`、`json-api` 与声明式 `web-selector`；流媒体候选解析出直链与请求头后
  直接交给内嵌 mpv 播放，不下载、不走 PikPak / BT。
- **按需播放与下载**：BT 优先下载当前播放位置及前方窗口，其余数据随后缓存；
  只下当前视频和匹配字幕，退出播放器后可转后台下载；完成后可继续上传已有分片，
  支持续传、补齐和缓存管理。

## 功能

### 番剧管理

- 探索页按「近期注目」「本季高分」「最近完结」分区展示，支持按地区、类型、题材、
  年份 / 季度筛选浏览全部番剧，提供「本季新番」「高分剧场版」「经典神作」快捷
  预设，卡片显示年份 / 形式 / 集数，并按热度 / 评分 / 排名排序；搜索、收藏、详情
  与剧集列表都在应用内完成；探索首屏先显示本地快照，背景静默更新，各分区按窗口
  宽度与可见高度自动调整列数和展示条数，只在进入视口时发起或刷新该分区的请求
- 番剧封面按首播日期与话数显示「未开播 / 放送中 / 已完结」状态角标，首播日期缺失
  或话数未知时按未开播显示；探索「最近完结」及其查看全部结果、追番页看过 / 抛弃 /
  已看完、继续页已有更新角标的条目、追番日历与详情页不重复展示
- 设置页可开关是否显示 NSFW 内容，并单独控制 NSFW 封面是否模糊；Bangumi 接口
  需要登录后才会返回 NSFW 条目，默认显示且默认模糊列表与首页封面，详情页内不模糊
- 详情页采用沉浸式双栏布局：左栏常驻大封面、播放 / 续播、收藏评价与集数进度，
  以及评分分布、收藏统计和 infobox 资料；右栏按顺序展示简介、剧集、角色、关联与
  推荐，封面采样主 / 辅色映射整页按钮、进度条、评分柱、角标与渐变底色，窄窗口
  自动回退单栏；KDE Wayland 下窗口标题栏同步跟随详情页底色；角色、关联与推荐在
  未登录或接口失败时静默隐藏，不打断详情
- 详情剧集网格保留分类标签；分集缩略图当前暂时关闭，使用紧凑的集号网格
- 已看标记、批量标记、收藏分类、1–10 分评分与短评，失败自动回滚
- 播放到 90% 自动标记已看；自然播完后 5 秒倒计时连播下一集，可关闭
- 游客搜索无需登录；登录令牌只写入系统钥匙串

### 播放

- 单窗口内嵌 libmpv，支持本地视频、磁力、PikPak 串流与插件 / 订阅解析的流媒体直链
- 外挂字幕（ASS / SRT / SSA / VTT）、音轨 / 字幕轨切换、字幕样式实时预览
- 播放页搜源与取链期间显示搜索资源 / 解析资源 / 准备播放阶段状态，并标明 PikPak 播放或 BT 播放与完整资源名；边搜边展示候选，准备播放时可点选其他候选切换资源
- 点击新集时立即停止当前播放并进入新集的搜源 / 加载状态，不留在旧视频上等待
- 右侧剧集 / 吐槽面板采用播放器暗色表面，选集支持列表 / 网格切换并记住选择；KDE Wayland 下窗口标题栏同步跟随播放器暗色，并与视频顶部渐隐衔接
- 章节刻度、时间轴悬停时间与章节预览、全屏、快捷键、控制条自动隐藏
- 播放进度、音量、静音、倍速和字幕样式会记住
- 内置 Anime4K v4.0.1 超分（A/B/C 三档或按输出与后端自动选档），无需另装 mpv 着色器

### 资源与下载

- AniBT、AnimeGarden、Mikan、动漫花园、Nyaa 多站聚合，候选标注来源
- AniBT、AnimeGarden、Mikan 通过公开 API / RSS 按 Bangumi ID 查询，标题搜索只作兜底
- 设置页提供内置源总开关，并可独立开关全部六个搜源站；总开关关闭只停用并保留
  各站点开关状态，三个按 ID 查询的主源默认开启，三个按标题搜索的备用源默认关闭
- 搜源页只平铺内置源，Kazumi 规则与 Animeko 订阅通过带摘要和总开关的入口
  卡片进入二级配置页；总开关关闭只停用，不删除已导入的配置与子项开关
- 设置页可添加 / 刷新 / 删除 / 单独开关 Kazumi 规则插件；仓库地址保存为可整体
  开关、刷新和删除的订阅，规则只来自用户输入的 JSON、`kazumi://` 链接或
  http(s) 地址，保存在本机状态目录；搜索与选集支持 `xpath` 与 `api` 模式，
  播放页优先静态解析直链，必要时才启动独立无头 WebView helper 嗅探
- 插件候选通过稳定的 `anistream:v1:` 引用传给播放器，播放前解析直链、Referer、
  User-Agent 与自定义请求头；同一候选也能续播，历史不保存会过期的签名直链
- 设置页可添加 / 刷新 / 删除 Animeko 订阅，并单独开关订阅里的每个数据源；读取
  失败会保留上次成功快照，不支持的工厂或版本会标为不可用
- 订阅中的 `rss` 源复用普通 RSS 搜源；`json-api` 与 `web-selector` 流媒体候选
  播放前解析直链、Referer、User-Agent 与自定义请求头后交给 mpv；历史只保存稳定的
  `anistream:v1:` 引用，不保存会过期的签名直链
- 流媒体线路在当前播放中解析或起播失败后会标灰禁用，自动和手动换源都跳过，
  切换剧集或重新开播后重置
- 按番剧 ID / 完整别名匹配候选，先剔除字幕组和元数据方括号；「日常」不会命中
  「女仆小姐的贪吃日常」，`Naruto` 也不会命中字幕组名或 `Naruto Shippuden`
- 多别名逐个查询并合并结果；整轮搜索约 20 秒预算，超时显示已拿到的候选
- 第一季标题没有季数时也会过滤其它季的同名资源，避免自动播放到第二季
- 自动选源、手动换源、失败重试
- 磁力优先 PikPak 秒传取链，未登录、无缓存或失败时回退 BT
- BT 合集按当前集选片，同一合集可同时播放 / 下载多集：共享 torrent 的文件选择
  取各任务并集，进度按各自文件统计；后台下载支持续传、补齐、删除与下载中播放；
  重启恢复做种时会先显示「校验中」，完整缓存也可以在下载页手动「继续做种」；
  本地缓存按番剧左侧列表、右侧文件表格展示，播放、继续或停止做种和删除收在行尾菜单
- 设置页可分别限制 BT 下载 / 上传带宽；所有 BT 下载、播放任务共享下载额度，
  所有 BT 上传共享上传额度，PikPak 串流不受影响，调整后立即生效
- 设置页可配置 BT Peer 指纹黑名单：按 peer_id、十六进制 peer_id 或扩展握手
  客户端名做不区分大小写的子串匹配，命中后拒绝新连接；默认预置迅雷、QQ 旋风、
  百度网盘、Xfplay、DLBT、Cacao 等常见吸血端，清空后关闭

### 界面

- 追番页卡片悬停在封面底部提供操作：看完的条目可直接「移至看过」，在看但已追平、下一集尚未播出的条目不显示「继续观看」，改为显示「今天 / 明天 / 周X / 下周更新」等相对更新时间，不显示具体日期
- 侧边栏「继续」页采用全宽开放预览 + 无卡片海报架：主预览固定展示主推条目的封面、进度、简介与操作，并按主推封面采样主 / 辅色，生成低饱和顶部氛围，集中在主推左上角与顶部并平滑淡回基础底色，同时用于主推区域控件配色，KDE Wayland 下窗口标题栏同步跟随，滚动时顶部氛围随主推卡上移并按可见比例整块淡出，取色失败回退系统主题，页面其余区域沿用基础主题；主推下方直接展示其余待看条目，「追番日历」按日期节点排列下一集播出时间与进度，「待看」横向书架列出尚未补完的条目，「已看完」「本机播放」默认折叠为透明入口；同一条目存在多集本机播放记录时优先展示最近播放的一集；书架海报悬停时在封面右下角显示播放按钮，点按钮直接播放，点其他位置或时间线海报打开详情，不切换顶部预览；待看条目只显示第几集，悬浮时右上角可移除记录。不在本周放送日历中的停播番不进入继续页的待看条目，未看完的归入「待看」，全部看完的在「已看完」里可一键移至「看过」
- 侧边栏为 64px 图标 Rail：上方为继续 / 追番 / 探索，下方固定下载 / 设置，与主面板同色并以留白分隔，下载数量以角标叠在下载图标上，悬停图标显示名称提示
- 所有页面在 KDE Wayland 下使用与页面底色衔接的沉浸式窗口标题栏：继续、详情与播放器跟随封面或视频氛围色，探索、追番、下载与设置沿用基础主题，切换页面与系统明暗主题时实时同步
- 页面与列表滚动条在滚动、拖动或悬停时淡入，静止后自动淡出隐藏；多行输入框的滚动条保持常显
- 跟随系统浅色 / 深色模式，运行中切换即时生效
- KDE Plasma Wayland 真机验证

## 快速开始

### 系统要求

- Linux + Wayland 合成器
- Rust 2021
- Qt 6（Qt Quick / Qt Quick Controls 2）
- libmpv、Wayland 开发库
- 支持 `linux-dmabuf` / `viewporter` 的合成器；缺失时回退 shm

当前只支持 Wayland，X11 未实现。

### Fedora 依赖

```sh
sudo dnf install rust cargo gcc gcc-c++ cmake mold mpv-devel wayland-devel \
    pkgconf-pkg-config qt6-qtbase-devel qt6-qtdeclarative-devel \
    kf6-qqc2-desktop-style
```

`mold`（也可用 `lld` 代替）是链接 Qt / cxx-qt 程序所必需的：缺少它时构建会退回
GNU `ld.bfd`，并因 `--as-needed` 丢弃 `libwayland-client` 而报
`undefined reference to symbol 'wl_event_queue_destroy'`。

Fedora 自带的 `ffmpeg-free` 不含 H.264 / HEVC 等解码器，播放部分视频需要额外
安装完整编解码器。

### 构建与运行

```sh
cargo build --workspace
./target/debug/mocchi [视频路径] [外挂字幕路径]
```

也可以从 Bangumi 首页或搜索进入，不需要在命令行传视频路径。

### Flatpak 本地打包

项目提供不上架 Flathub 的本地 Flatpak 打包流程。在项目 Toolbox 容器中执行：

```sh
toolbox run -c <项目容器名> -- ./packaging/flatpak/build.sh
```

产物为 `packaging/flatpak/output/mocchi-0.1.0.flatpak`，安装命令为：

```sh
flatpak install --user ./packaging/flatpak/output/mocchi-0.1.0.flatpak
flatpak run io.github.lyndon0na.Mocchi
```

构建时会从 Flathub 仓库获取 KDE runtime/SDK，但不会向 Flathub 提交或发布本应用。
依赖、权限和验收说明见 [`docs/flatpak.md`](docs/flatpak.md)。

## 项目结构

```text
src/                                Rust 业务层与 cxx-qt 桥接
qml/                                QML 入口与外壳
qml/pages/                          路由页面
qml/dialogs/                        弹窗
qml/components/                     通用组件
qml/{home,subject,player,downloads}/  各功能域组件
cpp/                                Wayland subsurface、mpv 嵌入与平台适配
crates/mocchi-bt/                   librqbit 按需串流与本地 Range 服务
crates/mocchi-pikpak/               磁力解析、秒传与取链
crates/mocchi-sniff/                按需启动的 QtWebEngine 无头嗅探 helper
crates/mocchi-source/               多站 RSS 聚合、Kazumi 规则、Animeko 订阅与流媒体解析
crates/mocchi-xdg/                  XDG Base Directory 路径解析
```

根 crate 依赖三个业务 crate 与 `mocchi-xdg`，这些 crate 不反向依赖界面或 QML。

## 验证

```sh
cargo test --workspace
```

单元测试使用 mock 与临时目录，不访问真实 Bangumi / PikPak 账号或外网 tracker。
真实账号、真实磁力与 KDE Wayland 真机播放仍需手动验收。

## 已知限制

- 仅支持 Wayland；X11 未实现。
- 内嵌播放依赖合成器的 `linux-dmabuf` / `viewporter` 支持，缺失时回退 shm。
- PikPak 需要用户自己的账号；人机验证与令牌保存在系统钥匙串。
- 不发布到 Flathub；AppImage 与发行版安装包暂未提供。

## 许可证

本项目以 [GPL-3.0-or-later](LICENSE) 发布。第三方组件与移植代码的许可证见
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 致谢

Mocchi 建立在以下开源项目之上：

- [Bangumi](https://bgm.tv/)：番剧资料、收藏与进度
- [mpv / libmpv](https://mpv.io/)：播放内核
- [rqbit](https://github.com/ikatson/rqbit)：BT 下载与串流
- [Anime4K](https://github.com/bloc97/Anime4K)：超分着色器
- [cxx-qt](https://github.com/KDAB/cxx-qt)：Rust 与 Qt/QML 桥接
- [Qt](https://www.qt.io/) / [KDE](https://kde.org/)：界面与桌面集成

## 免责声明

Mocchi 不提供、不托管任何视频内容，与 Bangumi、PikPak 及各资源索引站没有隶属
关系。应用中的资源来自公开索引站或用户自行提供的链接；请仅将本项目用于个人
学习与研究，并遵守当地法律法规和内容源站的使用条款。
