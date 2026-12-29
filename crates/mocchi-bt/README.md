# mocchi-bt

Mocchi 的按需 BT 资源：磁力或 `.torrent` URL → 选视频 → 只下需要的文件 →
本地 HTTP Range 串流，或只下载不串流。

```text
磁力链接
  → 读取本地元数据缓存；没有才用 librqbit 解析磁力 / 下载 `.torrent`（paused）
  → 按集数自动选片；无法确定时发出候选列表等待选择
  → only_files = 视频 + 匹配字幕
  → 播放模式：本地 127.0.0.1 随机令牌 URL → mpv 按 Range 请求
  → 下载模式：不启动 HTTP 服务，下完选中文件后结束
```

## 行为边界

- 一次只服务一个视频文件；`Session::start_download` 可只下载不串流。
  任务列表、持久化和续传由调用方管理，本 crate 不做 RSS 或自动搜源。
- 所有前台播放与后台下载任务共享一个进程级 librqbit `Session`、tokio runtime、
  DHT 与 listener；任务独立停止，最后一个使用某个 torrent 的任务结束时才移除它。
- 同一个种子被多个任务同时使用时共用 torrent；每个任务登记自己的视频与字幕，
  下发给 librqbit 的 `only_files` 取所有任务并集，进度也按当前任务选中的文件
  单独统计。一个任务结束只撤销自己的选择，不会覆盖或取消其他任务正在下载的集。
- 只下载选中的视频与字幕；不会整包缓存。下载完成后会话保持运行，调用方
  可以让它继续上传已有分片，但不是完整种子。
- BT 总限速通过 `set_shared_limits` 设置共享 BT 会话的下载 / 上传额度，运行中
  动态调整，`None` 表示不限速。Mocchi 将设置页的 BT 下载 / 上传限速直接作为
  共享会话的总限额，所有 torrent 共享同一额度，不为单条任务建立限速器。
- `set_peer_blacklist` 配置共享会话的 Peer 指纹黑名单。规则按换行、逗号或分号
  分隔，不区分大小写并做子串匹配；`peer:` 只匹配原始 / 十六进制 peer_id，
  `client:` 只匹配 BEP-10 扩展握手的客户端名，无前缀时两者都匹配。过滤发生在
  BitTorrent 握手和扩展握手阶段，命中后直接断开且不重试。库本身默认空列表；
  `DEFAULT_PEER_BLACKLIST` 提供 Mocchi 设置页使用的常见吸血端预置。
- 播放模式先建立 Range 串流并保持种子暂停；首个有效 GET 定位后才启动下载，
  优先当前播放位置及前方窗口，其余分块随后缓存。HEAD 与无效 Range 不会启动下载。
- 解析成功后的 `.torrent` 元数据按 BTIH 缓存（URL 资源按地址），续播直接加载；
  `$XDG_CACHE_HOME/mocchi/meta` 最多保留 256 条。手动选片会按信息哈希 + 集数记住文件序号。
- 选文件：跳过 sample/trailer/菜单等；有集数上下文时选对应集，同集多版本
  取较大者。只有一个视频时直接播放。
- 多集种子且没有可用的集数上下文（或上下文集数不在种子里）时，先发出
  `Event::Candidates`，调用方通过 `Session::choose_file` 选择后才会设置
  `only_files`、开始下载和串流。
- 字幕按「同文件名片名 / 同集数 / 同目录」排序，并用 `MOCHI_SUB_LANG`
  的语言标记加权；`signs`、`song`、`forced` 等会排到完整对话字幕之后。
- 本地 URL 带 128 位随机令牌，只绑定 `127.0.0.1`，不会对局域网暴露。

## 环境变量

| 变量 | 默认值 |
| --- | --- |
| `MOCHI_BT_CACHE_DIR` | `$XDG_CACHE_HOME/mocchi`（默认 `~/.cache/mocchi`） |
| `MOCHI_BT_DOWNLOAD_DIR` | `<cache>/bt` |
| `MOCHI_SUB_LANG` | `zh,chs,cht,chi,sc,tc,简体,繁体,简,繁` |

## 验证

```sh
cargo test -p mocchi-bt
cargo clippy -p mocchi-bt --all-targets -- -D warnings
```

单测覆盖选片、集数解析、字幕排序和 Range 解析；另有一个本地回环测试，用临时
文件生成种子、本地做种并通过 `StreamServer` 拉取 Range，不访问外网；Peer
黑名单解析与匹配另有单测。真实磁力
仍需要本人用可连接的种子手动验收；没有 peer / tracker 时只会停在「获取种子信息」。
