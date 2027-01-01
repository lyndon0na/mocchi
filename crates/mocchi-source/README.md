# mocchi-source

Mocchi 的资源搜索：Bangumi 番剧 → AniBT 公开 API 与多个公开 RSS 站的候选种子，
以及 Kazumi 声明式规则插件和 Animeko 数据源订阅里的 RSS / JSON API / Web Selector
候选。

```text
Bangumi subject id + 集数 + 备用标题
  → 并行查询
      AniBT       /api/anime/groups?bgmId=…（按 ID 查字幕组与资源）
      AnimeGarden /feed.xml?subject=…（按 ID 聚合动漫花园 / 萌番组）
      Mikan       /RSS/Bangumi?bangumiId=…（按 ID 取整季，ID 来自 bangumi-data）
      动漫花园    /topics/rss/rss.xml?keyword=…
      Mikan       /RSS/Search?searchstr=…
      Nyaa        /?page=rss&q=…&c=1_0
  → AniBT 按 ID 查不到时，用 /rss/magnets.xml?q=… 按标题兜底
  → 每站保留单集与包含目标集的合集
  → 合并、按信息哈希去重、统一排序
```

## 边界

- 只读公开 API / RSS，不需要账号、API Key 或 token。
- 搜索阶段只返回候选，不下载；Kazumi / Animeko 订阅的流媒体候选在播放前解析
  直链与请求头，播放仍由内嵌 mpv 负责。
- AniBT、AnimeGarden 与 Mikan by-id 有 Bangumi ID 映射；动漫花园、Mikan、Nyaa
  的直连只能按标题搜索，集数从标题解析。
- Mikan by-id 的 ID 来自 bangumi-data 的 `sites` 数组，后台加载后缓存到
  `MOCHI_CACHE_DIR/source/bangumi-data-mikan.json`；映射未就绪或无对应 ID 时返回空，
  由并行的 Mikan 按标题搜索兜底。
- AniBT 以 `/api/anime/groups?bgmId=…` 为主入口，内部 `animeId` 由服务端映射，
  客户端不需要先做一层 ID 转换；一次请求拿回各字幕组最近资源后在本地按集筛选。
- AnimeGarden 的 `feed.xml?subject=…` 已由服务端按 subject 归好并补全 tracker，
  一次取回最近 300 条后在本地按集筛选，不需要再做标题匹配与季数过滤；候选
  按原始站点标注为动漫花园或萌番组。
- 标题按调用方给出的顺序逐个尝试并合并结果，不只取第一个有结果的别名；
  Nyaa 会把拉丁字母标题排到前面。
- 候选先剔除开头的字幕组 / 元数据方括号，按别名分隔符拆段，再去掉季数与集数
  尾巴后做完整词组匹配；AniBT 有 Bangumi ID 时以 ID 为准。这样 `日常` 不会
  命中 `女仆小姐的贪吃日常`，`Naruto` 也不会命中字幕组名、`Naruto Shippuden`
  或 `Boruto -Naruto Next Generations-`。
- 调用方标题里明确写了季数（如 `第三季`、`Season 3`、`S3`）时，会过滤掉标题
  明确标注为其它季的候选；没有写季数时，普通标题按第一季处理，`最终季`、
  `Part 2` 这类无法确定季数的标题仍然不猜，避免误伤不同命名习惯的续作。Kazumi
  规则与 Animeko 流媒体源查询续作时会要求候选标题明确标注同一季数，不再用未标
  季数的同系列条目兜底；例外是条目沿用跨季连续集号时，允许用未标季数的合并条目
  按集号对准目标集。标题里带季数但站点搜不到时，Kazumi 与网页 / JSON 订阅源会
  退回到去掉季数标记的基础标题再找，再从中按季数筛选。
- 续作可以同时传 Bangumi 连续集号（`episode`）和本季重新编号的集号
  （`alternate_episode`）。搜索会接受两套编号，并在每条候选上记录实际命中的
  `source_episode`，播放时用它从种子 / 磁力里选文件；合集同样按覆盖的编号
  选择。两套编号相同时只搜一次。
- 列表阶段 AniBT 只发一次 ID 查询；种子下载 / 磁力构建只在需要时进行。
- 每个站点、每个标题别名单独容错：AniBT 的某个别名超时或报错会继续尝试后续
  别名；单次请求超时受整轮搜索剩余预算限制。
- 动漫花园的 RSS 自带完整磁力（含 tracker）；Mikan / Nyaa 只给种子地址，
  但 Mikan 的剧集页地址和 Nyaa 的 `infoHash` 都含信息哈希，仍可拼磁力。

## 搜索预算

`Sources` 默认给整轮搜索 20 秒预算；超时后返回其它站点已经拿到的候选，并在
note 里说明哪些站点超时。直接调用单个 provider 时仍使用 provider 自己的请求
超时，不共享这层总预算。

## 排序

单集和包含目标集的合集一起参与排序。合集既可能是 `01-12` 这类集数区间，也可能
只写「全集」「合集」「Complete」「Batch」「全 12 话」而不带区间；两种都会保留，
不按集数多少猜是否完整。同等质量下单集略优先，合集在分辨率、字幕、内封、
单集大小或片源标签上明显更好时排到前面。其余同分项按发布日期倒序，大小未知时
不扣分。具体分值见 `src/rank.rs`。

## 配置

公开站地址可以用环境变量覆盖，测试或镜像时使用：

- `MOCHI_SOURCE_ANIBT_BASE`（默认 `https://anibt.net`）
- `MOCHI_SOURCE_ANIMEGARDEN_BASE`（默认 `https://api.animes.garden`）
- `MOCHI_SOURCE_BANGUMI_DATA_URL`（默认 `https://unpkg.com/bangumi-data@0.3/dist/data.json`）
- `MOCHI_SOURCE_DMHY_BASE`（默认 `https://share.dmhy.org`）
- `MOCHI_SOURCE_MIKAN_BASE`（默认 `https://mikanani.me`）
- `MOCHI_SOURCE_NYAA_BASE`（默认 `https://nyaa.si`）

## 验证

```sh
cargo test -p mocchi-source
cargo clippy -p mocchi-source --all-targets -- -D warnings

# 真实数据手动验收：bgmId ep [备用标题…]
cargo run -p mocchi-source --example search -- 400602 3 '葬送的芙莉莲' 'Sousou no Frieren'
```

单测全部使用 fixture JSON / RSS + `httpmock`，不访问真实站点；真实搜索、磁力构建
仍以本人网络环境手动验收为准。

## Kazumi 规则插件

`kazumi_import` 负责解析用户显式提供的规则，不内置任何站点规则、域名或默认
仓库：

- `parse_import` 支持单条规则 JSON、规则数组，以及文本中的多条 `kazumi://` /
  `kazumi:` 分享链接（标准 / URL-safe Base64、百分号编码、有无 padding）；
- `normalize_repository_url` / `catalog_url` / `parse_catalog` / `rule_url`
  支持用户提供的规则仓库目录、`index.json` 目录与 GitHub 仓库网页地址
  （自动转换为 raw 地址）；
- `fetch_text` 限制超时与 4 MiB 响应大小，429 与非 2xx 明确报错。

`kazumi::KazumiRule` 解析 Kazumi 规则 JSON（API level ≤ 10），按
`searchMode` / `chapterMode` 走 XPath 或声明式 API 搜索与选集。XPath 实现常用
子集（后代、属性、文本、位置 / `contains` / `starts-with` 谓词、常用轴与
union）；API 配置支持 GET / POST、请求头、模板变量以及受限 JSONPath（字段、
下标、`[*]` 与多键并集，不含过滤与递归）。`build_provider` 把规则包装为普通 `Provider`，
返回的候选通过 `stream::stream_release` 携带 `factory_id = "kazumi"` 的
`StreamRelease` 与稳定 `anistream:v1:` 引用。

流媒体候选会在 `Release::torrent_url` 里放一个稳定的 `anistream:v1:<hex>`
引用，同时把解析所需的 token 放在 `Release::stream`。播放前
`stream::resolve_stream` 按 `factory_id = "kazumi"` 分发到
`kazumi::resolve_stream`，由 `kazumi_media::resolve_page` 把播放页静态解析为
`StreamTarget { url, headers }`：支持直链、`video` / `source` / `iframe` /
`embed` / `object`、最多 3 层 iframe、脚本内转义 / 百分号编码 URL、通用
`player_aaaa` 播放器配置解码和 HLS 优先。`kazumi_media` 本身只做静态 HTTP
解析、不执行页面脚本；静态页面找不到媒体地址时，由应用层经
`src/stream_webview.rs` 按需启动独立 `mocchi-sniff` helper
（`crates/mocchi-sniff/cpp/stream_webview.cpp`），用临时无头 QtWebEngine 页面继续做
通用嗅探，`web-selector` 复用同一路径。

## Animeko 订阅与流媒体

`subscription::parse_subscription` / `fetch_subscription` 读取 Animeko
`schemaVersion ≤ 2` 的 JSON（`mediaSources`，以及旧格式
`exportedMediaSourceDataList.mediaSources`）。`build_provider` 按 `factoryId`
构建 provider 或返回明确错误；未知工厂、过高版本不会阻断同一订阅里的其它源。

当前支持三类声明的数据源：

- `rss`：按 `searchUrl` 的 `{keyword}` / `{page}` 请求 RSS，复用 `feed` 解析，
  生成普通种子 / 磁力候选。
- `json-api`：声明式 search → subject → play 请求，支持 GET / POST、模板变量、
  线路与分集字段映射；播放前由 `resolve_stream` 请求播放阶段并生成请求头。
- `web-selector`：HTTP 请求配合 CSS 选择器与 JSONPath 提取 HTML / JSON 页面，
  支持线路分组、目标集过滤、`matchVideoUrl` 的 JS 风格前瞻 / 后顾正则、
  `\/` / `\uXXXX` 转义地址与 iframe 播放页回退。

流媒体候选会在 `Release::torrent_url` 里放一个稳定的 `anistream:v1:<hex>`
引用，同时把解析所需的 token 放在 `Release::stream`。`stream::resolve_stream`
在播放前按 `factory_id` 把 token 换成 `StreamTarget { url, headers }`；调用方
只把当次解析出的直链交给播放器，不把签名直链写进历史。

`kazumi` 与 `web-selector` 的静态播放页解析共用 `stream::PlaybackPageRequest`
准备的入口页与请求头。模块内只做静态 HTTP 解析，不执行页面 JavaScript；静态
页面找不到媒体地址时，由应用层（根 crate 的 `src/stream_registry.rs`、
`src/stream_webview.rs` 与独立 workspace crate `crates/mocchi-sniff/`）按需启动 helper，
用临时无头 QtWebEngine 页面继续做通用嗅探（fetch / XHR 的 `#EXTM3U`、
`<video>` / `<source>` / `<iframe>` 与媒体请求拦截）。嗅探不内置站点规则，
也不执行规则 JSON 中的任意脚本；需要人工验证码或其它浏览器交互的站点仍会返回
明确错误。`json-api` 直接走声明式 HTTP 解析，不使用 WebView。
