# ani-bt

ani-qt 的按需 BT 片源：磁力或 `.torrent` URL → 选视频 → 只下需要的文件 →
本地 HTTP Range 串流。

```text
磁力链接
  → librqbit 解析磁力 / 下载 `.torrent` 元数据（paused）
  → 选最大且非 sample 的视频
  → only_files = 视频 + 匹配字幕
  → 本地 127.0.0.1 随机令牌 URL
  → mpv 按 Range 请求，librqbit 按播放位置补 piece
```

## 行为边界

- 只服务一个视频文件，不做任务列表、下载管理、RSS 或自动搜源。
- 只下载选中的视频与字幕；不会整包缓存，也不保证做种。
- 自动选文件：跳过 sample/trailer/菜单等，选中最大的视频。批量合集不会
  弹剧集选择器，这是 M4 的已知边界。
- 字幕按「同文件名片名 / 同集数 / 同目录」排序，并用 `ANI_SUB_LANG`
  的语言标记加权；`signs`、`song`、`forced` 等会排到完整对话字幕之后。
- 本地 URL 带 128 位随机令牌，只绑定 `127.0.0.1`，不会对局域网暴露。

## 环境变量

| 变量 | 默认值 |
| --- | --- |
| `ANI_BT_CACHE_DIR` | `$XDG_CACHE_HOME/ani-qt`（默认 `~/.cache/ani-qt`） |
| `ANI_BT_DOWNLOAD_DIR` | `<cache>/bt` |
| `ANI_SUB_LANG` | `zh,chs,cht,chi,sc,tc,简体,繁体,简,繁` |

## 验证

```sh
cargo test -p ani-bt
cargo clippy -p ani-bt --all-targets -- -D warnings
```

单测覆盖选片、集数解析、字幕排序和 Range 解析；另有一个本地回环测试，用临时
文件生成种子、本地做种并通过 `StreamServer` 拉取 Range，不访问外网。真实磁力
仍需要本人用可连接的种子手动验收；没有 peer / tracker 时只会停在「获取种子信息」。
