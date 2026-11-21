# ani-source

ani-qt 的资源搜索：Bangumi 番剧 → AniBT 公开 API 与多个公开 RSS 站的候选种子。

```text
Bangumi subject id + 集数 + 备用标题
  → 并行查询
      AniBT      /api/anime/groups?bgmId=…（按 ID 查字幕组与资源）
      动漫花园   /topics/rss/rss.xml?keyword=…
      Mikan      /RSS/Search?searchstr=…
      Nyaa       /?page=rss&q=…&c=1_0
  → AniBT 按 ID 查不到时，用 /rss/magnets.xml?q=… 按标题兜底
  → 每站先找单集，空则找包含目标集的合集
  → 合并、按信息哈希去重、统一排序
```

## 边界

- 只读公开 API / RSS，不需要账号、API Key 或 token。
- 只返回候选，不下载、不解析视频；播放由 `ani-bt` 或 PikPak 负责。
- AniBT 有 Bangumi ID 映射；其余三站只能按标题搜索，集数从标题解析。
- AniBT 以 `/api/anime/groups?bgmId=…` 为主入口，内部 `animeId` 由服务端映射，
  客户端不需要先做一层 ID 转换；一次请求拿回各字幕组最近资源后在本地按集筛选。
- 标题按调用方给出的顺序逐个尝试；Nyaa 会把拉丁字母标题排到前面。
- 候选按字母 / 数字切词后做完整标题匹配；AniBT 有 Bangumi ID 时以 ID 为准，
  避免 `日常` 这类短标题命中 `女仆小姐的贪吃日常` 等其它番剧。
- 调用方标题里明确写了季数（如 `第三季`、`Season 3`、`S3`）时，会过滤掉标题
  明确标注为其它季的候选；没有写季数时，普通标题按第一季处理，`最终季`、
  `Part 2` 这类无法确定季数的标题仍然不猜，避免误伤不同命名习惯的续作。
- 续作可以同时传 Bangumi 连续集号（`episode`）和本季重新编号的集号
  （`alternate_episode`）。搜索会接受两套编号，并在每条候选上记录实际命中的
  `source_episode`，播放时用它从种子 / 磁力里选文件；合集同样按覆盖的编号
  选择。两套编号相同时只搜一次。
- 列表阶段 AniBT 只发一次 ID 查询；种子下载 / 磁力构建只在需要时进行。
- 动漫花园的 RSS 自带完整磁力（含 tracker）；Mikan / Nyaa 只给种子地址，
  但 Mikan 的剧集页地址和 Nyaa 的 `infoHash` 都含信息哈希，仍可拼磁力。

## 排序

集数精确优先，其次是包含目标集的合集；同分时看中文字幕、内封、1080p、
单集大小和资源标签，最后按发布日期倒序。大小未知时不扣分。具体分值见
`src/rank.rs`。

## 配置

公开站地址可以用环境变量覆盖，测试或镜像时使用：

- `ANI_SOURCE_ANIBT_BASE`（默认 `https://anibt.net`）
- `ANI_SOURCE_DMHY_BASE`（默认 `https://share.dmhy.org`）
- `ANI_SOURCE_MIKAN_BASE`（默认 `https://mikanani.me`）
- `ANI_SOURCE_NYAA_BASE`（默认 `https://nyaa.si`）

## 验证

```sh
cargo test -p ani-source
cargo clippy -p ani-source --all-targets -- -D warnings

# 真实数据手动验收：bgmId ep [备用标题…]
cargo run -p ani-source --example search -- 400602 3 '葬送的芙莉莲' 'Sousou no Frieren'
```

单测全部使用 fixture JSON / RSS + `httpmock`，不访问真实站点；真实搜索、磁力构建
仍以本人网络环境手动验收为准。
