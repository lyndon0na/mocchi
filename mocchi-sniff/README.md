# mocchi-sniff

`mocchi` 按需启动的独立 QtWebEngine 无头嗅探 helper。主程序不链接
QtWebEngine，只在静态播放页解析失败后首次需要通用嗅探时启动它。

## 构建与路径

```sh
cargo build --workspace
```

开发产物为 `target/debug/mocchi-sniff`，与 `mocchi` 位于同一目录；Flatpak 会把它
安装到 `/app/bin/mocchi-sniff`。主程序先查找自身同目录，再回退到 `PATH`，也可用
`MOCHI_SNIFF_BIN` 覆盖。

## 行协议

stdin / stdout 每行一个 JSON 对象。helper 启动后先输出：

```json
{"type":"ready","protocol":1}
```

嗅探请求与取消：

```json
{"type":"sniff","id":"req-1","pageUrl":"https://example.test/watch","headers":[["Referer","https://example.test/"]],"timeoutMs":15000}
{"type":"cancel","id":"req-1"}
{"type":"shutdown"}
```

结果按 `id` 关联：

```json
{"type":"result","id":"req-1","ok":true,"url":"https://cdn.example.test/video.m3u8","headers":[["Referer","https://example.test/"]]}
{"type":"result","id":"req-1","ok":false,"unavailable":false,"cancelled":false,"timedOut":true,"url":"","headers":[],"error":"WebView 嗅探超时，未找到视频地址"}
```

- 活跃请求的重复 `id` 不会重复提交页面任务；已完成请求的重复 `id` 会重放缓存
  结果，缓存保留最近 64 条。
- 取消会移除待处理请求并立即清理当前页面 / profile；未知或过期的取消被忽略。
- 每个请求有独立超时与取消宽限期；客户端在 helper 崩溃、非零退出或协议输出
  被污染时按不可用处理，并在下次需要时重新启动 helper。

## 进程与日志边界

- Rust `main` 在创建 `QGuiApplication` 之前调用 `mocchi_sniff_initialize_webengine`，
  随后进入 Qt 事件循环；C++ 引擎在单个 GUI 线程上串行执行任务。
- 每个任务使用临时 `QWebEngineProfile`（内存缓存、不持久化 Cookie）和临时页面；
  完成、取消、超时或退出时先停止页面，再解除 interceptor、删除页面与 profile。
- 启动时复制 stdout 专供协议输出并设置 `CLOEXEC`，原 stdout 重定向到 stderr；
  Qt / WebEngine 消息处理器也只写 stderr，避免日志污染 JSON 输出。
