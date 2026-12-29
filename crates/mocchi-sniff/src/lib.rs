//! `mocchi-sniff` 的行协议状态机。
//!
//! helper 的 stdin 每行是一条 JSON 请求，stdout 每行是一条 JSON 响应。
//! 这里不依赖 Qt，便于覆盖请求关联、重复请求、取消与超时语义。

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_TIMEOUT_MS: u64 = 15_000;
pub const MAX_TIMEOUT_MS: u64 = 120_000;
pub const TIMEOUT_GRACE_MS: u64 = 250;

const RECENT_RESULT_LIMIT: usize = 64;
const MAX_ID_LENGTH: usize = 256;
const MAX_URL_LENGTH: usize = 8192;
const MAX_HEADERS: usize = 128;
const MAX_HEADER_LENGTH: usize = 4096;

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SniffOutcome {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub unavailable: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub error: String,
}

impl SniffOutcome {
    pub fn unavailable(error: impl Into<String>) -> Self {
        Self {
            unavailable: true,
            error: error.into(),
            ..Self::default()
        }
    }

    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            ..Self::default()
        }
    }

    pub fn cancelled() -> Self {
        Self {
            cancelled: true,
            error: "WebView 嗅探已取消".to_owned(),
            ..Self::default()
        }
    }

    pub fn timed_out() -> Self {
        Self {
            timed_out: true,
            error: "WebView 嗅探超时，未找到视频地址".to_owned(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SniffRequest {
    pub id: String,
    pub page_url: String,
    pub headers_json: String,
    pub timeout_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Write(String),
    Submit(SniffRequest),
    Cancel(String),
    Exit,
}

#[derive(Debug)]
struct PendingRequest {
    deadline: Instant,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum ClientMessage {
    #[serde(rename = "sniff")]
    Sniff {
        id: String,
        #[serde(rename = "pageUrl")]
        page_url: String,
        #[serde(default)]
        headers: Vec<(String, String)>,
        #[serde(rename = "timeoutMs", default = "default_timeout_ms")]
        timeout_ms: u64,
    },
    #[serde(rename = "cancel")]
    Cancel { id: String },
    #[serde(rename = "shutdown")]
    Shutdown,
}

fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT_MS
}

#[derive(Debug)]
pub struct Server {
    pending: HashMap<String, PendingRequest>,
    recent_order: VecDeque<String>,
    recent_results: HashMap<String, String>,
    closed: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Self {
            pending: HashMap::new(),
            recent_order: VecDeque::new(),
            recent_results: HashMap::new(),
            closed: false,
        }
    }

    pub fn ready_line() -> String {
        serde_json::json!({
            "type": "ready",
            "protocol": PROTOCOL_VERSION,
        })
        .to_string()
    }

    pub fn handle_line(&mut self, line: &str, now: Instant) -> Vec<Action> {
        let trimmed = line.trim();
        if trimmed.is_empty() || self.closed {
            return Vec::new();
        }
        let message: ClientMessage = match serde_json::from_str(trimmed) {
            Ok(message) => message,
            Err(error) => {
                let id = extract_request_id(trimmed);
                return vec![Action::Write(protocol_error_line(
                    id.as_deref(),
                    &format!("无效的请求：{error}"),
                ))];
            }
        };
        match message {
            ClientMessage::Sniff {
                id,
                page_url,
                headers,
                timeout_ms,
            } => self.handle_sniff(id, page_url, headers, timeout_ms, now),
            ClientMessage::Cancel { id } => self.handle_cancel(&id, now),
            ClientMessage::Shutdown => self.shutdown(),
        }
    }

    pub fn handle_backend_result(
        &mut self,
        id: &str,
        outcome_json: &str,
        _now: Instant,
    ) -> Vec<Action> {
        if self.pending.remove(id).is_none() {
            return Vec::new();
        }
        let outcome = serde_json::from_str::<SniffOutcome>(outcome_json).unwrap_or_else(|error| {
            SniffOutcome::failed(format!("mocchi-sniff 返回了无效的嗅探结果：{error}"))
        });
        let line = result_line(id, &outcome);
        self.record_result(id, &line);
        vec![Action::Write(line)]
    }

    pub fn handle_deadlines(&mut self, now: Instant) -> Vec<Action> {
        let mut expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(id, _)| id.clone())
            .collect();
        expired.sort();

        let mut actions = Vec::with_capacity(expired.len() * 2);
        for id in expired {
            self.pending.remove(&id);
            let outcome = SniffOutcome::timed_out();
            let line = result_line(&id, &outcome);
            self.record_result(&id, &line);
            actions.push(Action::Write(line));
            actions.push(Action::Cancel(id));
        }
        actions
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|pending| pending.deadline).min()
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn handle_sniff(
        &mut self,
        id: String,
        page_url: String,
        headers: Vec<(String, String)>,
        timeout_ms: u64,
        now: Instant,
    ) -> Vec<Action> {
        if !valid_id(&id) {
            return vec![Action::Write(protocol_error_line(
                None,
                "请求 id 为空或包含无效字符",
            ))];
        }
        if self.pending.contains_key(&id) {
            return Vec::new();
        }
        if let Some(cached) = self.recent_results.get(&id) {
            return vec![Action::Write(cached.clone())];
        }
        if !valid_page_url(&page_url) {
            let outcome = SniffOutcome::unavailable("播放页地址无效");
            let line = result_line(&id, &outcome);
            self.record_result(&id, &line);
            return vec![Action::Write(line)];
        }
        if !valid_headers(&headers) {
            let outcome = SniffOutcome::unavailable("请求头无效");
            let line = result_line(&id, &outcome);
            self.record_result(&id, &line);
            return vec![Action::Write(line)];
        }

        let timeout_ms = if timeout_ms == 0 {
            DEFAULT_TIMEOUT_MS
        } else {
            timeout_ms.min(MAX_TIMEOUT_MS)
        };
        let deadline = now + Duration::from_millis(timeout_ms + TIMEOUT_GRACE_MS);
        self.pending.insert(id.clone(), PendingRequest { deadline });
        let headers_json = serde_json::to_string(&headers).unwrap_or_else(|_| "[]".to_owned());
        vec![Action::Submit(SniffRequest {
            id,
            page_url,
            headers_json,
            timeout_ms,
        })]
    }

    fn handle_cancel(&mut self, id: &str, _now: Instant) -> Vec<Action> {
        if self.pending.remove(id).is_none() {
            return Vec::new();
        }
        let outcome = SniffOutcome::cancelled();
        let line = result_line(id, &outcome);
        self.record_result(id, &line);
        vec![Action::Write(line), Action::Cancel(id.to_owned())]
    }

    pub fn handle_eof(&mut self, _now: Instant) -> Vec<Action> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Vec<Action> {
        self.closed = true;
        let mut ids: Vec<String> = self.pending.keys().cloned().collect();
        ids.sort();
        let mut actions = Vec::with_capacity(ids.len() + 1);
        for id in ids {
            self.pending.remove(&id);
            let outcome = SniffOutcome::cancelled();
            actions.push(Action::Write(result_line(&id, &outcome)));
            actions.push(Action::Cancel(id));
        }
        actions.push(Action::Exit);
        actions
    }

    fn record_result(&mut self, id: &str, line: &str) {
        if self
            .recent_results
            .insert(id.to_owned(), line.to_owned())
            .is_none()
        {
            self.recent_order.push_back(id.to_owned());
            while self.recent_order.len() > RECENT_RESULT_LIMIT {
                if let Some(old) = self.recent_order.pop_front() {
                    self.recent_results.remove(&old);
                }
            }
        }
    }
}

pub fn result_line(id: &str, outcome: &SniffOutcome) -> String {
    let mut value =
        serde_json::to_value(outcome).unwrap_or_else(|_| Value::Object(Default::default()));
    if let Some(object) = value.as_object_mut() {
        object.insert("type".to_owned(), Value::String("result".to_owned()));
        object.insert("id".to_owned(), Value::String(id.to_owned()));
    }
    value.to_string()
}

pub fn protocol_error_line(id: Option<&str>, message: &str) -> String {
    let mut object = serde_json::Map::new();
    object.insert("type".to_owned(), Value::String("protocolError".to_owned()));
    if let Some(id) = id {
        object.insert("id".to_owned(), Value::String(id.to_owned()));
    }
    object.insert("error".to_owned(), Value::String(message.to_owned()));
    Value::Object(object).to_string()
}

fn extract_request_id(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line).ok()?;
    value.get("id").and_then(Value::as_str).map(str::to_owned)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LENGTH
        && !id.chars().any(|character| character.is_control())
}

fn valid_page_url(page_url: &str) -> bool {
    if page_url.is_empty() || page_url.len() > MAX_URL_LENGTH {
        return false;
    }
    Url::parse(page_url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn valid_headers(headers: &[(String, String)]) -> bool {
    headers.len() <= MAX_HEADERS
        && headers.iter().all(|(name, value)| {
            name.len() <= MAX_HEADER_LENGTH && value.len() <= MAX_HEADER_LENGTH
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniff(id: &str, url: &str, timeout_ms: u64) -> String {
        serde_json::json!({
            "type": "sniff",
            "id": id,
            "pageUrl": url,
            "headers": [["Referer", "https://example.test/"]],
            "timeoutMs": timeout_ms,
        })
        .to_string()
    }

    fn parse_line(line: &str) -> Value {
        serde_json::from_str(line).expect("valid JSON line")
    }

    #[test]
    fn submits_request_and_routes_backend_result_by_id() {
        let mut server = Server::new();
        let now = Instant::now();
        let actions =
            server.handle_line(&sniff("req-1", "https://example.test/watch/1", 2000), now);
        assert_eq!(
            actions,
            vec![Action::Submit(SniffRequest {
                id: "req-1".to_owned(),
                page_url: "https://example.test/watch/1".to_owned(),
                headers_json: r#"[["Referer","https://example.test/"]]"#.to_owned(),
                timeout_ms: 2000,
            })]
        );

        let actions = server.handle_backend_result(
            "req-1",
            r#"{"ok":true,"url":"https://cdn.example.test/video.m3u8","headers":[["X-Test","1"]]}"#,
            now,
        );
        let Action::Write(line) = &actions[0] else {
            panic!("expected result write");
        };
        let value = parse_line(line);
        assert_eq!(value["type"], "result");
        assert_eq!(value["id"], "req-1");
        assert_eq!(value["ok"], true);
        assert_eq!(value["url"], "https://cdn.example.test/video.m3u8");
        assert_eq!(value["headers"][0][0], "X-Test");
        assert!(!server.has_pending());
    }

    #[test]
    fn duplicate_active_request_is_ignored_but_completed_request_can_be_replayed() {
        let mut server = Server::new();
        let now = Instant::now();
        let line = sniff("req-dup", "https://example.test/watch", 2000);
        assert!(matches!(
            server.handle_line(&line, now).as_slice(),
            [Action::Submit(_)]
        ));
        assert!(server.handle_line(&line, now).is_empty());

        let first =
            server.handle_backend_result("req-dup", r#"{"ok":false,"error":"no media"}"#, now);
        let replay = server.handle_line(&line, now);
        assert_eq!(first, replay);
        assert!(server.next_deadline().is_none());
    }

    #[test]
    fn cancel_removes_pending_and_ignores_late_backend_result() {
        let mut server = Server::new();
        let now = Instant::now();
        server.handle_line(
            &sniff("req-cancel", "https://example.test/watch", 2000),
            now,
        );
        let actions = server.handle_line(r#"{"type":"cancel","id":"req-cancel"}"#, now);
        assert_eq!(actions.len(), 2);
        let Action::Write(line) = &actions[0] else {
            panic!("expected cancel result");
        };
        let value = parse_line(line);
        assert_eq!(value["id"], "req-cancel");
        assert_eq!(value["cancelled"], true);
        assert_eq!(actions[1], Action::Cancel("req-cancel".to_owned()));

        assert!(server
            .handle_backend_result(
                "req-cancel",
                r#"{"ok":true,"url":"https://late.test/a"}"#,
                now
            )
            .is_empty());
        assert!(server
            .handle_line(r#"{"type":"cancel","id":"missing"}"#, now)
            .is_empty());
    }

    #[test]
    fn timeout_emits_one_result_cancel_and_ignores_late_result() {
        let mut server = Server::new();
        let now = Instant::now();
        server.handle_line(
            &sniff("req-timeout", "https://example.test/watch", 100),
            now,
        );
        let deadline = server.next_deadline().expect("deadline");
        assert!(server
            .handle_deadlines(deadline - Duration::from_millis(1))
            .is_empty());

        let actions = server.handle_deadlines(deadline);
        assert_eq!(actions.len(), 2);
        let Action::Write(line) = &actions[0] else {
            panic!("expected timeout result");
        };
        let value = parse_line(line);
        assert_eq!(value["timedOut"], true);
        assert_eq!(value["error"], "WebView 嗅探超时，未找到视频地址");
        assert_eq!(actions[1], Action::Cancel("req-timeout".to_owned()));
        assert!(!server.has_pending());

        assert!(server
            .handle_backend_result(
                "req-timeout",
                r#"{"ok":true,"url":"https://late.test/a"}"#,
                deadline
            )
            .is_empty());
    }

    #[test]
    fn out_of_order_results_keep_request_correlation() {
        let mut server = Server::new();
        let now = Instant::now();
        server.handle_line(&sniff("req-a", "https://example.test/a", 2000), now);
        server.handle_line(&sniff("req-b", "https://example.test/b", 2000), now);

        let actions_b = server.handle_backend_result(
            "req-b",
            r#"{"ok":true,"url":"https://cdn.example.test/b.m3u8"}"#,
            now,
        );
        let actions_a = server.handle_backend_result(
            "req-a",
            r#"{"ok":true,"url":"https://cdn.example.test/a.m3u8"}"#,
            now,
        );
        let Action::Write(line_b) = &actions_b[0] else {
            panic!("expected b");
        };
        let Action::Write(line_a) = &actions_a[0] else {
            panic!("expected a");
        };
        assert_eq!(parse_line(line_b)["id"], "req-b");
        assert_eq!(parse_line(line_a)["id"], "req-a");
    }

    #[test]
    fn invalid_requests_return_correlated_errors_without_backend_submit() {
        let mut server = Server::new();
        let now = Instant::now();
        let actions = server.handle_line(&sniff("bad-url", "file:///tmp/a.html", 1000), now);
        let Action::Write(line) = &actions[0] else {
            panic!("expected error result");
        };
        let value = parse_line(line);
        assert_eq!(value["id"], "bad-url");
        assert_eq!(value["unavailable"], true);
        assert_eq!(value["error"], "播放页地址无效");

        let actions = server.handle_line("{not json", now);
        let Action::Write(line) = &actions[0] else {
            panic!("expected protocol error");
        };
        let value = parse_line(line);
        assert_eq!(value["type"], "protocolError");
        assert!(value["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()));
    }

    #[test]
    fn shutdown_cancels_all_pending_requests_and_exits() {
        let mut server = Server::new();
        let now = Instant::now();
        server.handle_line(&sniff("req-z", "https://example.test/z", 2000), now);
        server.handle_line(&sniff("req-a", "https://example.test/a", 2000), now);
        let actions = server.handle_line(r#"{"type":"shutdown"}"#, now);
        assert_eq!(actions.len(), 5);
        assert!(matches!(actions[0], Action::Write(_)));
        assert_eq!(actions[1], Action::Cancel("req-a".to_owned()));
        assert!(matches!(actions[2], Action::Write(_)));
        assert_eq!(actions[3], Action::Cancel("req-z".to_owned()));
        assert_eq!(actions[4], Action::Exit);
        assert!(!server.has_pending());
    }
}
