# ani-source

ani-qt 的片源搜索：Bangumi 番剧 → AniBT 候选种子。

```text
Bangumi subject id + 集数
  → GET /rss/anime.xml?bgmId=…&episode=…
  → 空则拉整季，按 episodeKey 范围匹配合集
  → 仍空则按标题查 /rss/magnets.xml
  → 排序后的 Release 列表
```

## 边界

- 只读公开 RSS，不需要账号、API Key 或 token。
- 只返回候选，不下载、不解析视频；播放由 `ani-bt` 或 PikPak 负责。
- 当前只有 AniBT 一个 provider；接口留在 `Provider` trait，后续可加 DMHY/Nyaa。
- 列表阶段不发额外请求；`magnet()` 只在需要时下载 `.torrent` 取 tracker。

## 排序

集数精确优先，其次是包含目标集的合集；同分时看中文字幕、内封、1080p、
单集大小和片源标签，最后按发布日期倒序。具体分值见 `src/rank.rs`。

## 验证

```sh
cargo test -p ani-source
cargo clippy -p ani-source --all-targets -- -D warnings

# 真实数据手动验收：bgmId ep [备用标题…]
cargo run -p ani-source --example search -- 400602 3 '葬送的芙莉莲'
cargo run -p ani-source --example search -- 543360 3
```

单测全部使用 fixture RSS + `httpmock`，不访问 AniBT；真实搜索、磁力构建仍以
本人网络环境手动验收为准。
