use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::bangumi::model::{
    CalendarDay, Episode, EpisodeComment, Page, SubjectDetail, SubjectSummary, User,
    UserCollection, UserEpisodeCollection,
};

const DEFAULT_API_BASE: &str = "https://api.bgm.tv";
const DEFAULT_PRIVATE_API_BASE: &str = "https://next.bgm.tv";
const DEFAULT_OAUTH_BASE: &str = "https://bgm.tv";
/// 两次请求之间的最小间隔。Bangumi 没有公开配额，宁可慢一点也不要连发。
const DEFAULT_MIN_INTERVAL: Duration = Duration::from_millis(250);
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(10);
const RATE_LIMIT_COOLDOWN_MIN: Duration = Duration::from_secs(5);
const RATE_LIMIT_COOLDOWN_MAX: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn is_unauthorized(&self) -> bool {
        self.status == 401
    }

    /// 网络中断、超时、限流或服务端 5xx 都属于可以稍后重试的错误。
    pub fn is_transient(&self) -> bool {
        self.status == 0
            || self.status == 408
            || self.status == 429
            || (500..600).contains(&self.status)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// 进程内所有 Bangumi 请求共用的闸门：限制最小间隔，并在收到 429（或带
/// `Retry-After` 的 503）后进入冷却。冷却期内请求直接失败，让界面先显示
/// 缓存，而不是继续排队叠加压力。
pub struct RequestGate {
    min_interval: Duration,
    state: Mutex<GateState>,
}

#[derive(Default)]
struct GateState {
    next_slot: Option<Instant>,
    cooldown_until: Option<Instant>,
}

impl RequestGate {
    pub fn new() -> Self {
        Self::with_interval(DEFAULT_MIN_INTERVAL)
    }

    fn with_interval(min_interval: Duration) -> Self {
        Self {
            min_interval,
            state: Mutex::new(GateState::default()),
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self::with_interval(Duration::ZERO)
    }

    fn wait(&self) -> Result<(), ApiError> {
        let now = Instant::now();
        let start = {
            let mut state = self.lock();
            if let Some(until) = state.cooldown_until {
                if until > now {
                    let seconds = (until - now).as_secs().max(1);
                    return Err(ApiError::new(
                        429,
                        format!("请求太频繁，请 {seconds} 秒后再试"),
                    ));
                }
                state.cooldown_until = None;
            }
            let start = state.next_slot.map_or(now, |slot| slot.max(now));
            if !self.min_interval.is_zero() {
                state.next_slot = Some(start + self.min_interval);
            }
            start
        };
        if start > now {
            thread::sleep(start - now);
        }
        Ok(())
    }

    fn note(&self, status: u16, retry_after: Option<Duration>) {
        let cooldown = match status {
            429 => retry_after.unwrap_or(RATE_LIMIT_COOLDOWN),
            503 if retry_after.is_some() => retry_after.unwrap_or(RATE_LIMIT_COOLDOWN),
            _ => return,
        }
        .clamp(RATE_LIMIT_COOLDOWN_MIN, RATE_LIMIT_COOLDOWN_MAX);

        let mut state = self.lock();
        let until = Instant::now() + cooldown;
        state.cooldown_until = Some(state.cooldown_until.map_or(until, |old| old.max(until)));
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TokenResponse {
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub expires_in: i64,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
struct SearchBody<'a> {
    keyword: &'a str,
    sort: &'a str,
    filter: SearchFilter,
}

#[derive(Debug, Clone, Serialize)]
struct SearchFilter {
    #[serde(rename = "type")]
    subject_types: Vec<i32>,
    nsfw: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    air_date: Option<Vec<String>>,
}

pub struct BangumiClient {
    agent: ureq::Agent,
    gate: Arc<RequestGate>,
    api_base: String,
    private_base: String,
    pub oauth_base: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    user_agent: String,
}

impl BangumiClient {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build();

        let api_base = std::env::var("ANI_BANGUMI_API")
            .unwrap_or_else(|_| DEFAULT_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let oauth_base = std::env::var("ANI_BANGUMI_OAUTH")
            .unwrap_or_else(|_| DEFAULT_OAUTH_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let private_base = std::env::var("ANI_BANGUMI_PRIVATE_API")
            .unwrap_or_else(|_| DEFAULT_PRIVATE_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let client_id = non_empty_env("ANI_BANGUMI_CLIENT_ID");
        let client_secret = non_empty_env("ANI_BANGUMI_CLIENT_SECRET");
        let user_agent = std::env::var("ANI_BANGUMI_UA")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "lyndon0na/ani-qt/{} (https://github.com/lyndon0na/ani-qt)",
                    env!("CARGO_PKG_VERSION")
                )
            });

        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(RequestGate::new()),
            api_base,
            private_base,
            oauth_base,
            client_id,
            client_secret,
            user_agent,
        }
    }

    pub fn oauth_available(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }

    /// 后台补同步用的快速失败客户端：超时更短，避免离线时长时间占住 worker。
    pub fn for_background_sync(&self) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .timeout_connect(Some(Duration::from_secs(4)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::clone(&self.gate),
            api_base: self.api_base.clone(),
            private_base: self.private_base.clone(),
            oauth_base: self.oauth_base.clone(),
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            user_agent: self.user_agent.clone(),
        }
    }

    pub fn search_subjects(
        &self,
        keyword: &str,
        sort: &str,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<SubjectSummary>, ApiError> {
        let body = SearchBody {
            keyword,
            sort,
            filter: SearchFilter {
                subject_types: vec![2],
                nsfw: false,
                air_date: None,
            },
        };
        let url = format!(
            "{}/v0/search/subjects?limit={}&offset={}",
            self.api_base, limit, offset
        );
        decode_api(self.send_json(&url, self.agent.post(&url), token, &body))
    }

    /// 每日放送，返回一周七天；探索页只取本机当天那一组。
    pub fn calendar(&self) -> Result<Vec<CalendarDay>, ApiError> {
        let url = format!("{}/calendar", self.api_base);
        self.get(&url, None)
    }

    /// 近期注目：`since` 之后的动画按收藏热度排序，探索页取前几条。
    pub fn recent_subjects(
        &self,
        since: &str,
        limit: i32,
        offset: i32,
    ) -> Result<Page<SubjectSummary>, ApiError> {
        let body = SearchBody {
            keyword: "",
            sort: "heat",
            filter: SearchFilter {
                subject_types: vec![2],
                nsfw: false,
                air_date: Some(vec![format!(">={since}")]),
            },
        };
        let url = format!(
            "{}/v0/search/subjects?limit={limit}&offset={offset}",
            self.api_base,
        );
        decode_api(self.send_json(&url, self.agent.post(&url), None, &body))
    }

    pub fn subject(&self, id: i32, token: Option<&str>) -> Result<SubjectDetail, ApiError> {
        let url = format!("{}/v0/subjects/{id}", self.api_base);
        self.get(&url, token)
    }

    pub fn episodes(
        &self,
        subject_id: i32,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<Episode>, ApiError> {
        let url = format!(
            "{}/v0/episodes?subject_id={}&limit={}&offset={}",
            self.api_base, subject_id, limit, offset
        );
        self.get(&url, token)
    }

    /// 章节吐槽箱。走新站私有接口，免登录，一次返回全部吐槽和回复。
    pub fn episode_comments(&self, episode_id: i32) -> Result<Vec<EpisodeComment>, ApiError> {
        let url = format!("{}/p1/episodes/{episode_id}/comments", self.private_base);
        self.get(&url, None)
    }

    pub fn collections(
        &self,
        username: &str,
        collection_type: i32,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<UserCollection>, ApiError> {
        let mut url = url::Url::parse(&format!(
            "{}/v0/users/{}/collections",
            self.api_base,
            encode_path(username)
        ))
        .map_err(|error| ApiError::new(0, format!("收藏地址无效：{error}")))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("subject_type", "2");
            if collection_type > 0 {
                query.append_pair("type", &collection_type.to_string());
            }
            query.append_pair("limit", &limit.to_string());
            query.append_pair("offset", &offset.to_string());
        }
        self.get(url.as_str(), token)
    }

    pub fn user_collection(
        &self,
        username: &str,
        subject_id: i32,
        token: Option<&str>,
    ) -> Result<Option<UserCollection>, ApiError> {
        let url = format!(
            "{}/v0/users/{}/collections/{}",
            self.api_base,
            encode_path(username),
            subject_id
        );
        match self.get(&url, token) {
            Ok(collection) => Ok(Some(collection)),
            Err(error) if error.status == 404 => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn episode_collections(
        &self,
        subject_id: i32,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<UserEpisodeCollection>, ApiError> {
        let url = format!(
            "{}/v0/users/-/collections/{}/episodes?limit={}&offset={}",
            self.api_base, subject_id, limit, offset
        );
        self.get(&url, token)
    }

    pub fn set_episode_collections(
        &self,
        subject_id: i32,
        episode_ids: &[i32],
        state: i32,
        token: Option<&str>,
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct Body<'a> {
            episode_id: &'a [i32],
            #[serde(rename = "type")]
            state: i32,
        }

        let url = format!(
            "{}/v0/users/-/collections/{}/episodes",
            self.api_base, subject_id
        );
        let body = Body {
            episode_id: episode_ids,
            state,
        };
        expect_empty_api(self.send_json(&url, self.agent.patch(&url), token, &body))
    }

    pub fn update_collection(
        &self,
        subject_id: i32,
        collection_type: Option<i32>,
        rate: Option<i32>,
        comment: Option<&str>,
        token: Option<&str>,
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct Body {
            #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
            collection_type: Option<i32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            rate: Option<i32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            comment: Option<String>,
        }

        let url = format!("{}/v0/users/-/collections/{}", self.api_base, subject_id);
        let body = Body {
            collection_type,
            rate,
            comment: comment.map(str::to_owned),
        };
        expect_empty_api(self.send_json(&url, self.agent.post(&url), token, &body))
    }

    pub fn me(&self, token: &str) -> Result<User, ApiError> {
        let url = format!("{}/v0/me", self.api_base);
        self.get(&url, Some(token))
    }

    pub fn authorize_url(&self, redirect_uri: &str, state: &str) -> Result<String, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let mut url = url::Url::parse(&format!("{}/oauth/authorize", self.oauth_base))
            .map_err(|error| ApiError::new(0, format!("授权地址无效：{error}")))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("client_id", client_id);
            query.append_pair("response_type", "code");
            query.append_pair("redirect_uri", redirect_uri);
            query.append_pair("state", state);
        }
        Ok(url.into())
    }

    pub fn exchange_code(&self, code: &str, redirect_uri: &str) -> Result<TokenResponse, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let client_secret = self
            .client_secret
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_secret"))?;
        let url = format!("{}/oauth/access_token", self.oauth_base);
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code", code),
            ("redirect_uri", redirect_uri),
        ];
        let response = self.run(&url, || {
            self.request(self.agent.post(&url), None).send_form(form)
        })?;
        decode(response)
    }

    pub fn refresh_token(&self, refresh_token: &str) -> Result<TokenResponse, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let client_secret = self
            .client_secret
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_secret"))?;
        let url = format!("{}/oauth/access_token", self.oauth_base);
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("refresh_token", refresh_token),
        ];
        let response = self.run(&url, || {
            self.request(self.agent.post(&url), None).send_form(form)
        })?;
        decode(response)
    }

    fn request<B>(
        &self,
        request: ureq::RequestBuilder<B>,
        token: Option<&str>,
    ) -> ureq::RequestBuilder<B> {
        let mut request = request
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json");
        if let Some(token) = token.filter(|token| !token.trim().is_empty()) {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request
    }

    fn get<T: DeserializeOwned>(&self, url: &str, token: Option<&str>) -> Result<T, ApiError> {
        let response = self.run(url, || self.request(self.agent.get(url), token).call())?;
        decode(response)
    }

    /// 所有请求的统一入口：先过闸门，再发请求，最后记录状态与耗时。
    fn run(
        &self,
        url: &str,
        call: impl FnOnce() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<ureq::http::Response<ureq::Body>, ApiError> {
        self.gate.wait()?;
        let started = Instant::now();
        match call() {
            Ok(response) => {
                let status = response.status().as_u16();
                self.gate.note(status, retry_after(&response));
                if debug_enabled() {
                    eprintln!(
                        "[bangumi] {url} -> {status} {}ms",
                        started.elapsed().as_millis()
                    );
                }
                Ok(response)
            }
            Err(error) => {
                let message = network_error_message(&error);
                if debug_enabled() {
                    eprintln!(
                        "[bangumi] {url} -> 失败 {}ms：{message}",
                        started.elapsed().as_millis()
                    );
                }
                Err(ApiError::new(0, format!("网络请求失败：{message}")))
            }
        }
    }

    /// Bangumi 的写接口只认严格等于 `application/json` 的 Content-Type，
    /// 带 charset 的会直接 415，所以这里自己序列化并显式设置请求头。
    fn send_json<T: Serialize>(
        &self,
        url: &str,
        request: ureq::RequestBuilder<ureq::typestate::WithBody>,
        token: Option<&str>,
        body: &T,
    ) -> Result<ureq::http::Response<ureq::Body>, ApiError> {
        let text = serde_json::to_string(body)
            .map_err(|error| ApiError::new(0, format!("请求体序列化失败：{error}")))?;
        self.run(url, || {
            self.request(request, token)
                .header("Content-Type", "application/json")
                .send(text.as_str())
        })
    }
}

impl Default for BangumiClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl BangumiClient {
    pub fn for_test(base: String) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(RequestGate::disabled()),
            api_base: base.clone(),
            private_base: base.clone(),
            oauth_base: base,
            client_id: Some("client".to_owned()),
            client_secret: Some("secret".to_owned()),
            user_agent: "ani-qt-test".to_owned(),
        }
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn encode_path(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn decode<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, ApiError> {
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        return Err(api_error_from_body(status, &body));
    }
    response
        .body_mut()
        .read_json::<T>()
        .map_err(|error| ApiError::new(status, format!("响应解析失败：{error}")))
}

fn decode_api<T: DeserializeOwned>(
    result: Result<ureq::http::Response<ureq::Body>, ApiError>,
) -> Result<T, ApiError> {
    result.and_then(decode)
}

fn expect_empty_api(
    result: Result<ureq::http::Response<ureq::Body>, ApiError>,
) -> Result<(), ApiError> {
    result.and_then(expect_empty)
}

fn expect_empty(mut response: ureq::http::Response<ureq::Body>) -> Result<(), ApiError> {
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(());
    }
    let body = response.body_mut().read_to_string().unwrap_or_default();
    Err(api_error_from_body(status, &body))
}

fn api_error_from_body(status: u16, body: &str) -> ApiError {
    #[derive(Deserialize)]
    struct ErrorBody {
        #[serde(default)]
        title: String,
        #[serde(default)]
        description: String,
    }

    if let Ok(error) = serde_json::from_str::<ErrorBody>(body) {
        let message = match (error.title.trim(), error.description.trim()) {
            ("", "") => String::new(),
            ("", description) => description.to_owned(),
            (title, "") => title.to_owned(),
            (title, description) => format!("{title}：{description}"),
        };
        if !message.is_empty() {
            return ApiError::new(status, message);
        }
    }

    let message = if status == 401 {
        "登录已失效，请重新登录".to_owned()
    } else if status == 403 {
        "没有权限修改 Bangumi 收藏，请重新登录并授予 write:collection 权限".to_owned()
    } else if status == 404 {
        "没有找到对应的条目".to_owned()
    } else if status == 429 {
        "请求太频繁，请稍后再试".to_owned()
    } else {
        format!("Bangumi 返回 HTTP {status}")
    };
    ApiError::new(status, message)
}

fn retry_after(response: &ureq::http::Response<ureq::Body>) -> Option<Duration> {
    let value = response.headers().get("retry-after")?.to_str().ok()?;
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

fn debug_enabled() -> bool {
    matches!(
        std::env::var("ANI_BANGUMI_DEBUG").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

fn network_error_message(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "请求超时".to_owned(),
        ureq::Error::HostNotFound => "无法解析服务器地址".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到 Bangumi".to_owned(),
        ureq::Error::StatusCode(status) => format!("HTTP {status}"),
        _ => "网络连接失败".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    #[test]
    fn transient_errors_cover_network_rate_limit_and_server_failures() {
        assert!(ApiError::new(0, "网络请求失败").is_transient());
        assert!(ApiError::new(429, "请求太频繁").is_transient());
        assert!(ApiError::new(503, "服务不可用").is_transient());
        assert!(!ApiError::new(401, "登录失效").is_transient());
        assert!(!ApiError::new(404, "没有找到").is_transient());
    }

    #[test]
    fn request_gate_spaces_requests() {
        let gate = RequestGate::with_interval(Duration::from_millis(60));
        let started = Instant::now();
        gate.wait().expect("first");
        gate.wait().expect("second");
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn request_gate_rejects_during_rate_limit_cooldown() {
        let gate = RequestGate::with_interval(Duration::ZERO);
        gate.note(429, Some(Duration::from_secs(30)));
        let error = gate.wait().expect_err("cooldown");
        assert_eq!(error.status, 429);
        assert!(error.message.contains("秒后再试"));
    }

    #[test]
    fn rate_limit_cooldown_skips_follow_up_requests() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/calendar");
            then.status(429).header("retry-after", "30").body("{}");
        });
        let client = client_with_gate(&server, RequestGate::disabled());
        assert_eq!(client.calendar().expect_err("limited").status, 429);
        assert_eq!(client.calendar().expect_err("cooldown").status, 429);
        assert_eq!(mock.hits(), 1);
    }

    fn client(server: &MockServer) -> BangumiClient {
        client_with_gate(server, RequestGate::disabled())
    }

    fn client_with_gate(server: &MockServer, gate: RequestGate) -> BangumiClient {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build();
        BangumiClient {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(gate),
            api_base: server.base_url(),
            private_base: server.base_url(),
            oauth_base: server.base_url(),
            client_id: Some("client".to_owned()),
            client_secret: Some("secret".to_owned()),
            user_agent: "ani-qt-test".to_owned(),
        }
    }

    #[test]
    fn episode_comments_decode_private_api_payload() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/episodes/1128641/comments")
                .header("user-agent", "ani-qt-test");
            then.status(200).json_body(serde_json::json!([{
                "id": 1171862,
                "mainID": 1128641,
                "creatorID": 695549,
                "relatedID": 0,
                "createdAt": 1664904592,
                "content": "第一集整体观感不错",
                "state": 0,
                "user": {
                    "id": 695549,
                    "nickname": "Earendil_C",
                    "avatar": {
                        "small": "https://example.invalid/avatar.jpg",
                        "medium": "https://example.invalid/avatar_m.jpg"
                    }
                },
                "reactions": [{"value": 54, "users": []}],
                "replies": [{
                    "id": 1174526,
                    "relatedID": 1171862,
                    "createdAt": 1665242912,
                    "content": "太可爱了",
                    "user": {"nickname": "甲"},
                    "reactions": []
                }]
            }]));
        });

        let comments = client(&server).episode_comments(1128641).expect("comments");
        mock.assert();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].user.nickname, "Earendil_C");
        assert_eq!(comments[0].reactions[0].value, 54);
        assert_eq!(comments[0].replies[0].content, "太可爱了");
    }

    #[test]
    fn search_sends_anime_filter_and_decodes_page() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "24")
                .query_param("offset", "0")
                .header("user-agent", "ani-qt-test")
                .json_body(serde_json::json!({
                    "keyword": "孤独摇滚",
                    "sort": "match",
                    "filter": {"type": [2], "nsfw": false}
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "limit": 24,
                "offset": 0,
                "data": [{
                    "id": 328609,
                    "type": 2,
                    "name": "ぼっち・ざ・ろっく！",
                    "name_cn": "孤独摇滚！",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "eps": 12,
                    "score": 8.6
                }]
            }));
        });

        let page = client(&server)
            .search_subjects("孤独摇滚", "match", 24, 0, None)
            .expect("search");
        mock.assert();
        assert_eq!(page.total, 1);
        assert_eq!(page.data[0].id, 328609);
    }

    #[test]
    fn calendar_decodes_weekday_groups_and_scores() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/calendar")
                .header("user-agent", "ani-qt-test");
            then.status(200).json_body(serde_json::json!([{
                "weekday": {"en": "Fri", "cn": "星期五", "ja": "金曜日", "id": 5},
                "items": [{
                    "id": 390200,
                    "type": 2,
                    "name": "例のアニメ",
                    "name_cn": "示例动画",
                    "air_date": "2026-10-05",
                    "images": {"common": "https://example.invalid/cal.jpg"},
                    "rating": {"total": 42, "score": 7.8}
                }]
            }]));
        });

        let days = client(&server).calendar().expect("calendar");
        mock.assert();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].weekday.id, 5);
        assert_eq!(days[0].weekday.cn, "星期五");
        assert_eq!(days[0].items[0].subject_type, 2);
        assert_eq!(days[0].items[0].rating.score, 7.8);
    }

    #[test]
    fn recent_subjects_filters_by_air_date_and_sorts_by_heat() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "12")
                .query_param("offset", "0")
                .header("user-agent", "ani-qt-test")
                .json_body(serde_json::json!({
                    "keyword": "",
                    "sort": "heat",
                    "filter": {
                        "type": [2],
                        "nsfw": false,
                        "air_date": [">=2026-07-19"]
                    }
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 473,
                "limit": 12,
                "offset": 0,
                "data": [{
                    "id": 428712,
                    "type": 2,
                    "name": "無職転生 III",
                    "name_cn": "无职转生 第三季",
                    "images": {"common": "https://example.invalid/recent.jpg"},
                    "eps": 12,
                    "date": "2026-07-04",
                    "rating": {"score": 8.0, "rank": 210, "total": 10052}
                }]
            }));
        });

        let page = client(&server)
            .recent_subjects("2026-07-19", 12, 0)
            .expect("recent");
        mock.assert();
        assert_eq!(page.total, 473);
        assert_eq!(page.data[0].date.as_deref(), Some("2026-07-04"));
    }

    #[test]
    fn maps_401_to_relogin_message_without_leaking_token() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/v0/me");
            then.status(401).json_body(serde_json::json!({
                "title": "Unauthorized",
                "description": "need Login"
            }));
        });

        let error = client(&server).me("secret-token").expect_err("401");
        assert_eq!(error.status, 401);
        assert!(error.is_unauthorized());
        assert!(!error.message.contains("secret-token"));
        assert!(error.message.contains("need Login"));
    }

    #[test]
    fn calendar_uses_root_path_and_decodes_weekdays() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/calendar");
            then.status(200).json_body(serde_json::json!([{
                "weekday": {"en": "Mon", "cn": "星期一", "ja": "月曜日", "id": 1},
                "items": [{
                    "id": 390200,
                    "type": 2,
                    "name": "列女战纪",
                    "name_cn": "列女战纪",
                    "images": {"common": "https://example.invalid/cover.jpg"}
                }]
            }]));
        });

        let days = client(&server).calendar().expect("calendar");
        mock.assert();
        assert_eq!(days[0].weekday.id, 1);
        assert_eq!(days[0].items[0].id, 390200);
    }

    #[test]
    fn build_authorize_url_encodes_redirect_and_state() {
        let server = MockServer::start();
        let client = client(&server);
        let url = client
            .authorize_url("http://127.0.0.1:4567/callback", "state value")
            .expect("url");
        assert!(url.starts_with(&format!("{}/oauth/authorize?", server.base_url())));
        assert!(url.contains("client_id=client"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A4567%2Fcallback"));
        assert!(url.contains("state=state+value"));
    }

    #[test]
    fn collections_omit_type_for_all() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/v0/users/tester/collections")
                .query_param("subject_type", "2")
                .query_param("limit", "24")
                .query_param("offset", "0")
                .query_param_missing("type");
            then.status(200).json_body(serde_json::json!({
                "total": 0, "limit": 24, "offset": 0, "data": []
            }));
        });

        let page = client(&server)
            .collections("tester", 0, 24, 0, None)
            .expect("collections");
        mock.assert();
        assert_eq!(page.total, 0);
    }

    #[test]
    fn episode_collections_decode_watched_state() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/v0/users/-/collections/42/episodes")
                .query_param("limit", "1000")
                .query_param("offset", "0")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "limit": 1000,
                "offset": 0,
                "data": [{
                    "episode": {"id": 101, "type": 0, "sort": 1, "ep": 1},
                    "type": 2,
                    "updated_at": 1700000000
                }]
            }));
        });

        let page = client(&server)
            .episode_collections(42, 1000, 0, Some("token"))
            .expect("episode states");
        mock.assert();
        assert_eq!(page.data[0].episode.id, 101);
        assert_eq!(page.data[0].state, 2);
    }

    #[test]
    fn set_episode_collections_sends_type_and_ids() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(PATCH)
                .path("/v0/users/-/collections/42/episodes")
                .header("authorization", "Bearer token")
                .header("content-type", "application/json")
                .json_body(serde_json::json!({
                    "episode_id": [101],
                    "type": 2
                }));
            then.status(204);
        });

        client(&server)
            .set_episode_collections(42, &[101], 2, Some("token"))
            .expect("mark watched");
        mock.assert();
    }

    #[test]
    fn user_collection_returns_none_when_not_collected() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/v0/users/tester/collections/42");
            then.status(404).json_body(serde_json::json!({
                "title": "Not Found",
                "description": "collection not found"
            }));
        });

        let collection = client(&server)
            .user_collection("tester", 42, Some("token"))
            .expect("collection lookup");
        assert!(collection.is_none());
    }

    #[test]
    fn update_collection_sends_partial_type() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/users/-/collections/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });

        client(&server)
            .update_collection(42, Some(2), None, None, Some("token"))
            .expect("update collection");
        mock.assert();
    }

    #[test]
    fn update_collection_sends_partial_rate() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/users/-/collections/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"rate": 8}));
            then.status(204);
        });

        client(&server)
            .update_collection(42, None, Some(8), None, Some("token"))
            .expect("update rating");
        mock.assert();
    }

    #[test]
    fn update_collection_sends_partial_comment() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/users/-/collections/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"comment": "很好看"}));
            then.status(204);
        });

        client(&server)
            .update_collection(42, None, None, Some("很好看"), Some("token"))
            .expect("update comment");
        mock.assert();
    }
}
