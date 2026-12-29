//! 按需启动的独立 `mocchi-sniff` helper 客户端。
//!
//! 主程序不链接 QtWebEngine；首次需要嗅探时才启动同目录 / PATH 中的
//! `mocchi-sniff`，通过 stdin/stdout 的 JSON 行协议关联请求与结果。helper 的
//! Qt / WebEngine 日志只写 stderr，协议输出独占独立描述符。

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use url::Url;

const REQUEST_TIMEOUT_MS: u64 = 15_000;
const WAIT_MARGIN_MS: u64 = 15_000;
const CANCEL_GRACE: Duration = Duration::from_millis(500);
#[cfg(test)]
const CANCEL_GRACE_TEST: Duration = Duration::from_millis(120);
const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);
const HELPER_NAME: &str = "mocchi-sniff";
const HELPER_ENV: &str = "MOCHI_SNIFF_BIN";

#[derive(Debug)]
pub enum SniffError {
    /// 嗅探 helper 不可用，调用方应回退到静态解析错误。
    Unavailable,
    /// 嗅探已执行但没有找到可播放的视频地址。
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SniffTarget {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
enum HelperLocation {
    Auto,
    #[cfg_attr(not(test), allow(dead_code))]
    Explicit(PathBuf),
}

impl HelperLocation {
    fn resolve(&self) -> PathBuf {
        match self {
            Self::Explicit(path) => path.clone(),
            Self::Auto => {
                if let Some(path) = std::env::var_os(HELPER_ENV).filter(|value| !value.is_empty()) {
                    return PathBuf::from(path);
                }
                if let Ok(executable) = std::env::current_exe() {
                    if let Some(directory) = executable.parent() {
                        let candidate = directory.join(HELPER_NAME);
                        if candidate.is_file() {
                            return candidate;
                        }
                    }
                }
                PathBuf::from(HELPER_NAME)
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ClientConfig {
    helper: HelperLocation,
    request_timeout_ms: u64,
    wait_timeout: Duration,
    cancel_grace: Duration,
    shutdown_grace: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            helper: HelperLocation::Auto,
            request_timeout_ms: REQUEST_TIMEOUT_MS,
            wait_timeout: Duration::from_millis(REQUEST_TIMEOUT_MS + WAIT_MARGIN_MS),
            cancel_grace: CANCEL_GRACE,
            shutdown_grace: SHUTDOWN_GRACE,
        }
    }
}

struct ClientState {
    child: Option<ChildHandle>,
    pending: HashMap<String, PendingRequest>,
    next_generation: u64,
    closed: bool,
}

impl ClientState {
    fn new() -> Self {
        Self {
            child: None,
            pending: HashMap::new(),
            next_generation: 0,
            closed: false,
        }
    }
}

struct ChildHandle {
    generation: u64,
    child: Child,
    stdin: ChildStdin,
}

struct PendingRequest {
    generation: u64,
    sender: mpsc::Sender<Result<HelperResponse, HelperGone>>,
}

#[derive(Debug)]
struct HelperGone;

#[derive(Deserialize)]
struct HelperResponse {
    #[serde(default)]
    id: String,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    unavailable: bool,
    #[serde(default)]
    cancelled: bool,
    #[serde(default, rename = "timedOut")]
    timed_out: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    error: String,
}

struct SniffClient {
    config: ClientConfig,
    state: Arc<Mutex<ClientState>>,
    next_request: AtomicU64,
}

impl SniffClient {
    fn new(config: ClientConfig) -> Self {
        Self {
            config,
            state: Arc::new(Mutex::new(ClientState::new())),
            next_request: AtomicU64::new(1),
        }
    }

    fn issue(
        &self,
        page_url: &str,
        headers: &[(String, String)],
    ) -> Result<IssuedRequest, SniffError> {
        if !valid_page_url(page_url) {
            return Err(SniffError::Unavailable);
        }
        let sequence = self.next_request.fetch_add(1, Ordering::Relaxed);
        let id = format!("sniff-{}-{sequence}", std::process::id());
        let line = serde_json::to_string(&serde_json::json!({
            "type": "sniff",
            "id": id,
            "pageUrl": page_url,
            "headers": headers,
            "timeoutMs": self.config.request_timeout_ms,
        }))
        .map_err(|_| SniffError::Unavailable)?;

        let generation = ensure_child(&self.state, &self.config.helper)?;
        let (sender, receiver) = mpsc::channel();
        let (write_result, dead) = {
            let mut guard = lock_state(&self.state);
            if guard.child.as_ref().map(|handle| handle.generation) != Some(generation) {
                return Err(SniffError::Unavailable);
            }
            let write_result = {
                let handle = guard.child.as_mut().expect("checked helper child");
                writeln!(handle.stdin, "{line}").and_then(|_| handle.stdin.flush())
            };
            if write_result.is_ok() {
                guard
                    .pending
                    .insert(id.clone(), PendingRequest { generation, sender });
                (Ok(()), None)
            } else {
                let dead = guard.child.take();
                (write_result, dead)
            }
        };

        if let Err(error) = write_result {
            if let Some(mut handle) = dead {
                drop(handle.stdin);
                let _ = handle.child.kill();
                let _ = handle.child.wait();
            }
            eprintln!("[mocchi-sniff] 写入请求失败：{error}");
            return Err(SniffError::Unavailable);
        }

        Ok(IssuedRequest {
            id,
            generation,
            receiver,
        })
    }

    fn wait_issued(
        &self,
        issued: IssuedRequest,
        wait_timeout: Duration,
    ) -> Result<SniffTarget, SniffError> {
        match issued.receiver.recv_timeout(wait_timeout) {
            Ok(Ok(response)) => parse_helper_response(response),
            Ok(Err(HelperGone)) => Err(SniffError::Unavailable),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(SniffError::Unavailable),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(Ok(response)) = issued.receiver.try_recv() {
                    return parse_helper_response(response);
                }
                self.cancel_pending(&issued);
                Err(SniffError::Failed("WebView 嗅探没有响应".to_owned()))
            }
        }
    }

    fn cancel_pending(&self, issued: &IssuedRequest) {
        let cancel_line = serde_json::json!({
            "type": "cancel",
            "id": issued.id,
        })
        .to_string();
        let sent = {
            let mut guard = lock_state(&self.state);
            let still_pending = guard
                .pending
                .get(&issued.id)
                .is_some_and(|pending| pending.generation == issued.generation);
            if !still_pending {
                false
            } else {
                if let Some(handle) = guard.child.as_mut() {
                    if handle.generation == issued.generation {
                        let _ = writeln!(handle.stdin, "{cancel_line}")
                            .and_then(|_| handle.stdin.flush());
                    }
                }
                true
            }
        };
        if !sent {
            return;
        }

        let helper_replied = match issued.receiver.recv_timeout(self.config.cancel_grace) {
            Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        if helper_replied {
            return;
        }

        let dead = {
            let mut guard = lock_state(&self.state);
            let was_pending = guard
                .pending
                .remove(&issued.id)
                .is_some_and(|pending| pending.generation == issued.generation);
            if was_pending
                && guard
                    .child
                    .as_ref()
                    .is_some_and(|handle| handle.generation == issued.generation)
            {
                guard.child.take()
            } else {
                None
            }
        };
        if let Some(mut handle) = dead {
            drop(handle.stdin);
            let _ = handle.child.kill();
            let _ = handle.child.wait();
        }
    }

    fn shutdown(&self) {
        let (handle, pending) = {
            let mut guard = lock_state(&self.state);
            guard.closed = true;
            let handle = guard.child.take();
            let pending = guard
                .pending
                .drain()
                .map(|(_, request)| request.sender)
                .collect::<Vec<_>>();
            (handle, pending)
        };
        for sender in pending {
            let _ = sender.send(Err(HelperGone));
        }
        let Some(mut handle) = handle else {
            return;
        };
        let _ = writeln!(handle.stdin, "{}", serde_json::json!({"type": "shutdown"}))
            .and_then(|_| handle.stdin.flush());
        drop(handle.stdin);
        let deadline = Instant::now() + self.config.shutdown_grace;
        loop {
            match handle.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = handle.child.kill();
                    let _ = handle.child.wait();
                    break;
                }
            }
        }
    }
}

impl Drop for SniffClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct IssuedRequest {
    id: String,
    generation: u64,
    receiver: mpsc::Receiver<Result<HelperResponse, HelperGone>>,
}

static GLOBAL_CLIENT: OnceLock<SniffClient> = OnceLock::new();

fn global_client() -> &'static SniffClient {
    GLOBAL_CLIENT.get_or_init(|| SniffClient::new(ClientConfig::default()))
}

pub fn sniff(page_url: &str, headers: &[(String, String)]) -> Result<SniffTarget, SniffError> {
    let client = global_client();
    let issued = client.issue(page_url, headers)?;
    client.wait_issued(issued, client.config.wait_timeout)
}

pub fn shutdown() {
    if let Some(client) = GLOBAL_CLIENT.get() {
        client.shutdown();
    }
}

fn lock_state(state: &Mutex<ClientState>) -> MutexGuard<'_, ClientState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn ensure_child(
    state: &Arc<Mutex<ClientState>>,
    helper: &HelperLocation,
) -> Result<u64, SniffError> {
    loop {
        let mut guard = lock_state(state);
        if guard.closed {
            return Err(SniffError::Unavailable);
        }
        let exited = if let Some(handle) = guard.child.as_mut() {
            match handle.child.try_wait() {
                Ok(None) => return Ok(handle.generation),
                Ok(Some(status)) => {
                    let generation = handle.generation;
                    let handle = guard.child.take().expect("checked helper child");
                    Some((generation, handle, format!("helper 已退出：{status}")))
                }
                Err(error) => {
                    let generation = handle.generation;
                    let handle = guard.child.take().expect("checked helper child");
                    Some((generation, handle, format!("helper 状态读取失败：{error}")))
                }
            }
        } else {
            None
        };
        if let Some((generation, handle, message)) = exited {
            let senders = drain_pending_generation(&mut guard, generation);
            drop(guard);
            drop(handle.stdin);
            let mut child = handle.child;
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
            eprintln!("[mocchi-sniff] {message}");
            for sender in senders {
                let _ = sender.send(Err(HelperGone));
            }
            continue;
        }

        let path = helper.resolve();
        let mut command = Command::new(&path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(target_os = "linux")]
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == 0 {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                }
            });
        }
        let mut child = command.spawn().map_err(|error| {
            eprintln!("[mocchi-sniff] 无法启动 {}：{error}", path.display());
            SniffError::Unavailable
        })?;
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SniffError::Unavailable);
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SniffError::Unavailable);
        };
        guard.next_generation = guard.next_generation.wrapping_add(1);
        if guard.next_generation == 0 {
            guard.next_generation = 1;
        }
        let generation = guard.next_generation;
        guard.child = Some(ChildHandle {
            generation,
            child,
            stdin,
        });
        drop(guard);
        let reader_state = Arc::clone(state);
        spawn_reader(reader_state, generation, stdout);
        return Ok(generation);
    }
}

fn spawn_reader(
    state: Arc<Mutex<ClientState>>,
    generation: u64,
    stdout: std::process::ChildStdout,
) {
    let thread_state = Arc::clone(&state);
    let spawned = thread::Builder::new()
        .name("mocchi-sniff-reader".to_owned())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let failure = loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break "mocchi-sniff 进程已退出".to_owned(),
                    Ok(_) => match parse_helper_line(&line) {
                        Ok(Some(response)) => {
                            let sender = {
                                let mut guard = lock_state(&thread_state);
                                if guard.child.as_ref().map(|handle| handle.generation)
                                    == Some(generation)
                                {
                                    guard.pending.remove(&response.id).and_then(|pending| {
                                        (pending.generation == generation).then_some(pending.sender)
                                    })
                                } else {
                                    None
                                }
                            };
                            if let Some(sender) = sender {
                                let _ = sender.send(Ok(response));
                            }
                        }
                        Ok(None) => {}
                        Err(error) => break error,
                    },
                    Err(error) => break format!("读取 mocchi-sniff 输出失败：{error}"),
                }
            };

            let (handle, senders) = {
                let mut guard = lock_state(&thread_state);
                let senders = drain_pending_generation(&mut guard, generation);
                let handle = if guard
                    .child
                    .as_ref()
                    .is_some_and(|handle| handle.generation == generation)
                {
                    guard.child.take()
                } else {
                    None
                };
                (handle, senders)
            };
            for sender in senders {
                let _ = sender.send(Err(HelperGone));
            }
            if let Some(mut handle) = handle {
                drop(handle.stdin);
                let status = match handle.child.try_wait() {
                    Ok(Some(status)) => Ok(status),
                    _ => {
                        let _ = handle.child.kill();
                        handle.child.wait()
                    }
                };
                match status {
                    Ok(status) => {
                        eprintln!("[mocchi-sniff] {failure}（{status}）");
                    }
                    Err(error) => {
                        eprintln!("[mocchi-sniff] {failure}，且无法回收进程：{error}");
                    }
                }
            }
        });
    if let Err(error) = spawned {
        eprintln!("[mocchi-sniff] 无法启动协议读取线程：{error}");
        let mut guard = lock_state(&state);
        if let Some(mut handle) = guard.child.take() {
            drop(handle.stdin);
            let _ = handle.child.kill();
            let _ = handle.child.wait();
        }
        for sender in drain_pending_generation(&mut guard, generation) {
            let _ = sender.send(Err(HelperGone));
        }
    }
}

fn drain_pending_generation(
    state: &mut ClientState,
    generation: u64,
) -> Vec<mpsc::Sender<Result<HelperResponse, HelperGone>>> {
    let mut senders = Vec::new();
    state.pending.retain(|_, pending| {
        if pending.generation == generation {
            senders.push(pending.sender.clone());
            false
        } else {
            true
        }
    });
    senders
}

fn parse_helper_line(line: &str) -> Result<Option<HelperResponse>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|error| format!("输出不是有效 JSON：{error}"))?;
    let kind = value
        .get("type")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "输出缺少 type 字段".to_owned())?;
    match kind {
        "ready" => {
            let protocol = value
                .get("protocol")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            if protocol == 1 {
                Ok(None)
            } else {
                Err(format!("不支持的 mocchi-sniff 协议版本：{protocol}"))
            }
        }
        "protocolError" => {
            let error = value
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("未知协议错误");
            eprintln!("[mocchi-sniff] helper 报告协议错误：{error}");
            Ok(None)
        }
        "result" => {
            let response: HelperResponse = serde_json::from_value(value)
                .map_err(|error| format!("result 消息格式无效：{error}"))?;
            if response.id.is_empty() {
                return Err("result 消息缺少 id".to_owned());
            }
            Ok(Some(response))
        }
        other => Err(format!("未知的 mocchi-sniff 响应类型：{other}")),
    }
}

fn parse_helper_response(response: HelperResponse) -> Result<SniffTarget, SniffError> {
    if response.ok {
        let url = response.url.trim().to_owned();
        let parsed = Url::parse(&url)
            .map_err(|_| SniffError::Failed("WebView 嗅探返回了无效的视频地址".to_owned()))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(SniffError::Failed(
                "WebView 嗅探返回了无效的视频地址".to_owned(),
            ));
        }
        return Ok(SniffTarget {
            url,
            headers: response.headers,
        });
    }
    if response.cancelled {
        return Err(SniffError::Failed("WebView 嗅探已取消".to_owned()));
    }
    let message = response.error.trim();
    let message = if message.is_empty() {
        if response.timed_out {
            "WebView 嗅探超时，未找到视频地址"
        } else {
            "WebView 嗅探没有找到视频地址"
        }
    } else {
        message
    };
    if response.unavailable {
        Err(SniffError::Unavailable)
    } else {
        Err(SniffError::Failed(message.to_owned()))
    }
}

fn valid_page_url(page_url: &str) -> bool {
    Url::parse(page_url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tempfile::tempdir;

    fn write_helper(directory: &std::path::Path, body: &str) -> PathBuf {
        let path = directory.join("mock-mocchi-sniff");
        fs::write(&path, format!("#!/bin/sh\n{body}")).expect("write helper");
        let mut permissions = fs::metadata(&path).expect("helper metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod helper");
        path
    }

    fn test_client(path: PathBuf) -> SniffClient {
        SniffClient::new(ClientConfig {
            helper: HelperLocation::Explicit(path),
            request_timeout_ms: 500,
            wait_timeout: Duration::from_secs(2),
            cancel_grace: CANCEL_GRACE_TEST,
            shutdown_grace: Duration::from_millis(300),
        })
    }

    fn extract_id() -> &'static str {
        "id=$(printf '%s\\n' \"$line\" | sed -n 's/.*\"id\":\"\\([^\"]*\\)\".*/\\1/p')"
    }

    #[test]
    fn helper_starts_lazily_is_reused_and_parses_headers() {
        let directory = tempdir().expect("tempdir");
        let log = directory.path().join("starts.log");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"printf 'start\n' >> '{log}'
while IFS= read -r line; do
  {extract_id}
  page=$(printf '%s\n' "$line" | sed -n 's/.*"pageUrl":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"sniff"'*)
      tag=${{page##*/}}
      printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/%s.m3u8","headers":[["Referer","https://example.test/"]]}}\n' "$id" "$tag"
      ;;
  esac
done"#,
                log = log.display(),
                extract_id = extract_id(),
            ),
        );
        let client = test_client(path);
        assert!(!log.exists(), "constructing client must not spawn helper");

        let first = client
            .wait_issued(
                client
                    .issue("https://example.test/alpha", &[])
                    .expect("issue first"),
                client.config.wait_timeout,
            )
            .expect("first sniff");
        assert_eq!(first.url, "https://cdn.example.test/alpha.m3u8");
        assert_eq!(
            first.headers,
            vec![("Referer".to_owned(), "https://example.test/".to_owned())]
        );

        let second = client
            .wait_issued(
                client
                    .issue(
                        "https://example.test/beta",
                        &[("Referer".to_owned(), "https://example.test/".to_owned())],
                    )
                    .expect("issue second"),
                client.config.wait_timeout,
            )
            .expect("second sniff");
        assert_eq!(second.url, "https://cdn.example.test/beta.m3u8");
        assert_eq!(
            fs::read_to_string(&log)
                .expect("starts log")
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn concurrent_requests_correlate_ids_and_ignore_duplicate_or_mismatched_responses() {
        let directory = tempdir().expect("tempdir");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"while IFS= read -r line; do
  {extract_id}
  page=$(printf '%s\n' "$line" | sed -n 's/.*"pageUrl":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"sniff"'*)
      tag=${{page##*/}}
      printf '{{"type":"result","id":"wrong-id","ok":true,"url":"https://wrong.test/x.m3u8"}}\n'
      printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/%s.m3u8"}}\n' "$id" "$tag"
      printf '{{"type":"result","id":"%s","ok":true,"url":"https://duplicate.test/%s.m3u8"}}\n' "$id" "$tag"
      ;;
  esac
done"#,
                extract_id = extract_id(),
            ),
        );
        let client = Arc::new(test_client(path));
        let first = {
            let client = Arc::clone(&client);
            thread::spawn(move || {
                client.wait_issued(
                    client
                        .issue("https://example.test/one", &[])
                        .expect("issue one"),
                    client.config.wait_timeout,
                )
            })
        };
        let second = {
            let client = Arc::clone(&client);
            thread::spawn(move || {
                client.wait_issued(
                    client
                        .issue("https://example.test/two", &[])
                        .expect("issue two"),
                    client.config.wait_timeout,
                )
            })
        };
        assert_eq!(
            first
                .join()
                .expect("first thread")
                .expect("first result")
                .url,
            "https://cdn.example.test/one.m3u8"
        );
        assert_eq!(
            second
                .join()
                .expect("second thread")
                .expect("second result")
                .url,
            "https://cdn.example.test/two.m3u8"
        );
    }

    #[test]
    fn client_timeout_sends_cancel_and_reuses_cleaned_helper() {
        let directory = tempdir().expect("tempdir");
        let log = directory.path().join("cancel.log");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"while IFS= read -r line; do
  {extract_id}
  page=$(printf '%s\n' "$line" | sed -n 's/.*"pageUrl":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"cancel"'*)
      printf 'cancel %s\n' "$id" >> '{log}'
      printf '{{"type":"result","id":"%s","ok":false,"unavailable":false,"cancelled":true,"error":"WebView 嗅探已取消"}}\n' "$id"
      ;;
    *'"type":"sniff"'*)
      case "$page" in
        */hang) ;;
        */ok)
          printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/ok.m3u8"}}\n' "$id"
          ;;
      esac
      ;;
  esac
done"#,
                extract_id = extract_id(),
                log = log.display(),
            ),
        );
        let mut client = test_client(path);
        client.config.request_timeout_ms = 50;
        client.config.wait_timeout = Duration::from_millis(140);
        client.config.cancel_grace = Duration::from_millis(200);

        let issued = client
            .issue("https://example.test/hang", &[])
            .expect("issue hang");
        let error = client
            .wait_issued(issued, client.config.wait_timeout)
            .expect_err("hang must time out");
        assert!(matches!(error, SniffError::Failed(ref message) if message.contains("没有响应")));
        let canceled = fs::read_to_string(&log).expect("cancel log");
        assert!(canceled.contains("cancel sniff-"));

        let result = client
            .wait_issued(
                client
                    .issue("https://example.test/ok", &[])
                    .expect("issue ok"),
                client.config.wait_timeout,
            )
            .expect("helper should recover after cancel");
        assert_eq!(result.url, "https://cdn.example.test/ok.m3u8");
    }

    #[test]
    fn helper_timeout_result_is_surfaced_without_killing_reusable_helper() {
        let directory = tempdir().expect("tempdir");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"while IFS= read -r line; do
  {extract_id}
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"sniff"'*)
      sleep 0.05
      printf '{{"type":"result","id":"%s","ok":false,"unavailable":false,"timedOut":true,"error":"WebView 嗅探超时，未找到视频地址"}}\n' "$id"
      ;;
  esac
done"#,
                extract_id = extract_id(),
            ),
        );
        let client = test_client(path);
        let error = client
            .wait_issued(
                client
                    .issue("https://example.test/slow", &[])
                    .expect("issue"),
                Duration::from_secs(1),
            )
            .expect_err("helper timeout");
        assert!(matches!(
            error,
            SniffError::Failed(ref message) if message.contains("超时")
        ));
    }

    #[test]
    fn hung_helper_is_killed_after_cancel_grace_and_restarted() {
        let directory = tempdir().expect("tempdir");
        let count = directory.path().join("count.log");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"n=$(cat '{count}' 2>/dev/null || printf '0')
n=$((n + 1))
printf '%s\n' "$n" > '{count}'
IFS= read -r line
{extract_id}
if [ "$n" -eq 1 ]; then
  sleep 2
  exit 0
fi
printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/restarted.m3u8"}}\n' "$id"
while IFS= read -r line; do
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
  esac
done"#,
                count = count.display(),
                extract_id = extract_id(),
            ),
        );
        let mut client = test_client(path);
        client.config.wait_timeout = Duration::from_millis(120);
        client.config.cancel_grace = Duration::from_millis(60);
        let error = client
            .wait_issued(
                client
                    .issue("https://example.test/hung", &[])
                    .expect("issue hung"),
                client.config.wait_timeout,
            )
            .expect_err("hung helper");
        assert!(matches!(error, SniffError::Failed(_)));

        let result = client
            .wait_issued(
                client
                    .issue("https://example.test/ok", &[])
                    .expect("issue restart"),
                client.config.wait_timeout,
            )
            .expect("restarted helper");
        assert_eq!(result.url, "https://cdn.example.test/restarted.m3u8");
        assert_eq!(fs::read_to_string(&count).expect("count").trim(), "2");
    }

    #[test]
    fn nonzero_exit_and_crash_report_unavailable_then_restart() {
        for signal in [false, true] {
            let directory = tempdir().expect("tempdir");
            let count = directory.path().join("count.log");
            let exit = if signal {
                "kill -KILL $$".to_owned()
            } else {
                "exit 7".to_owned()
            };
            let path = write_helper(
                directory.path(),
                &format!(
                    r#"n=$(cat '{count}' 2>/dev/null || printf '0')
n=$((n + 1))
printf '%s\n' "$n" > '{count}'
while IFS= read -r line; do
  {extract_id}
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"sniff"'*)
      if [ "$n" -eq 1 ]; then
        {exit}
      fi
      printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/after-exit.m3u8"}}\n' "$id"
      ;;
  esac
done"#,
                    count = count.display(),
                    extract_id = extract_id(),
                    exit = exit,
                ),
            );
            let client = test_client(path);
            let first = client
                .issue("https://example.test/fail", &[])
                .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout));
            assert!(matches!(first, Err(SniffError::Unavailable)));
            let second = client
                .issue("https://example.test/ok", &[])
                .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout))
                .expect("helper restarts after exit");
            assert_eq!(second.url, "https://cdn.example.test/after-exit.m3u8");
        }
    }

    #[test]
    fn stdout_noise_and_missing_helper_are_unavailable() {
        let directory = tempdir().expect("tempdir");
        let count = directory.path().join("count.log");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"n=$(cat '{count}' 2>/dev/null || printf '0')
n=$((n + 1))
printf '%s\n' "$n" > '{count}'
IFS= read -r line
{extract_id}
if [ "$n" -eq 1 ]; then
  printf 'qt log accidentally on stdout\n'
  printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/noise.m3u8"}}\n' "$id"
  sleep 2
else
  printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/clean.m3u8"}}\n' "$id"
fi
while IFS= read -r line; do
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
  esac
done"#,
                count = count.display(),
                extract_id = extract_id(),
            ),
        );
        let client = test_client(path);
        let first = client
            .issue("https://example.test/noise", &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout));
        assert!(matches!(first, Err(SniffError::Unavailable)));
        let second = client
            .issue("https://example.test/clean", &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout))
            .expect("clean restart");
        assert_eq!(second.url, "https://cdn.example.test/clean.m3u8");

        let missing_directory = tempdir().expect("tempdir");
        let missing = test_client(missing_directory.path().join("does-not-exist"));
        let result = missing
            .issue("https://example.test/ok", &[])
            .and_then(|issued| missing.wait_issued(issued, missing.config.wait_timeout));
        assert!(matches!(result, Err(SniffError::Unavailable)));
    }

    #[test]
    fn shutdown_terminates_helper_process() {
        let directory = tempdir().expect("tempdir");
        let pid_file = directory.path().join("pid.log");
        let path = write_helper(
            directory.path(),
            &format!(
                r#"printf '%s\n' "$$" > '{pid_file}'
while IFS= read -r line; do
  {extract_id}
  case "$line" in
    *'"type":"shutdown"'*) exit 0 ;;
    *'"type":"sniff"'*)
      printf '{{"type":"result","id":"%s","ok":true,"url":"https://cdn.example.test/pid.m3u8"}}\n' "$id"
      ;;
  esac
done"#,
                pid_file = pid_file.display(),
                extract_id = extract_id(),
            ),
        );
        let client = test_client(path);
        let result = client
            .wait_issued(
                client
                    .issue("https://example.test/pid", &[])
                    .expect("issue"),
                client.config.wait_timeout,
            )
            .expect("sniff");
        assert_eq!(result.url, "https://cdn.example.test/pid.m3u8");
        let pid: i32 = fs::read_to_string(&pid_file)
            .expect("pid file")
            .trim()
            .parse()
            .expect("pid");
        client.shutdown();
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if unsafe { libc::kill(pid, 0) } != 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(
            unsafe { libc::kill(pid, 0) },
            0,
            "shutdown must terminate helper {pid}"
        );
        assert!(matches!(
            client.issue("https://example.test/after-shutdown", &[]),
            Err(SniffError::Unavailable)
        ));
    }

    #[test]
    fn invalid_page_url_does_not_spawn_helper() {
        let directory = tempdir().expect("tempdir");
        let log = directory.path().join("starts.log");
        let path = write_helper(
            directory.path(),
            &format!("printf 'start\\n' >> '{}'", log.display()),
        );
        let client = test_client(path);
        let result = client
            .issue("file:///tmp/page.html", &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout));
        assert!(matches!(result, Err(SniffError::Unavailable)));
        assert!(!log.exists());
    }

    struct LocalPageServer {
        address: SocketAddr,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl LocalPageServer {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind local server");
            listener
                .set_nonblocking(true)
                .expect("nonblocking local server");
            let address = listener.local_addr().expect("local address");
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = Arc::clone(&stop);
            let thread = thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let mut buffer = [0u8; 4096];
                            let count = stream.read(&mut buffer).unwrap_or(0);
                            let request = String::from_utf8_lossy(&buffer[..count]);
                            let target = request.split_whitespace().nth(1).unwrap_or("/");
                            let (content_type, body) = if target.starts_with("/page/success") {
                                (
                                    "text/html; charset=utf-8",
                                    format!(
                                        "<!doctype html><html><body><video src=\"http://127.0.0.1:{}/video.mp4\" muted></video></body></html>",
                                        address.port()
                                    ),
                                )
                            } else if target.starts_with("/video.mp4") {
                                ("video/mp4", String::new())
                            } else {
                                (
                                    "text/html; charset=utf-8",
                                    "<!doctype html><html><body>no media</body></html>".to_owned(),
                                )
                            };
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(response.as_bytes());
                            let _ = stream.flush();
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                address,
                stop,
                thread: Some(thread),
            }
        }

        fn url(&self, path: &str) -> String {
            format!("http://{}{path}", self.address)
        }
    }

    impl Drop for LocalPageServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    #[test]
    #[ignore = "启动真实 mocchi-sniff 与 QtWebEngine，本地 HTTP 回归成功/超时/失败路径"]
    fn live_helper_covers_success_timeout_and_failure_paths() {
        let helper = std::env::var_os(HELPER_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/mocchi-sniff")
            });
        assert!(
            helper.is_file(),
            "请先在 Toolbox 中构建 mocchi-sniff：{}",
            helper.display()
        );
        let server = LocalPageServer::start();
        let client = SniffClient::new(ClientConfig {
            helper: HelperLocation::Explicit(helper),
            request_timeout_ms: 1_500,
            wait_timeout: Duration::from_secs(6),
            cancel_grace: Duration::from_secs(1),
            shutdown_grace: Duration::from_secs(2),
        });

        let success = client
            .issue(&server.url("/page/success"), &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout))
            .expect("live success path");
        assert_eq!(success.url, server.url("/video.mp4"));

        let timeout = client
            .issue(&server.url("/page/timeout"), &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout))
            .expect_err("live timeout path");
        assert!(
            matches!(timeout, SniffError::Failed(ref message) if message.contains("超时")),
            "unexpected timeout error: {timeout:?}"
        );

        let closed_listener = TcpListener::bind("127.0.0.1:0").expect("reserve closed port");
        let closed_port = closed_listener.local_addr().expect("closed address").port();
        drop(closed_listener);
        let failure_url = format!("http://127.0.0.1:{closed_port}/page/failure");
        let failure = client
            .issue(&failure_url, &[])
            .and_then(|issued| client.wait_issued(issued, client.config.wait_timeout))
            .expect_err("live failure path");
        assert!(
            matches!(failure, SniffError::Failed(ref message) if message.contains("加载失败")),
            "unexpected failure error: {failure:?}"
        );
    }
}
