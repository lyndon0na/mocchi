//! PikPak 后台服务：账号、钥匙串、网络与播放取链都在同一条线程执行。
//!
//! 账号 QObject 与播放器共用进程内的 [`Service`]，因此不会出现两个会话
//! 各刷新各的令牌。播放取链只回投播放器事件，不经过 QML。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use mocchi_pikpak::Config;

use super::playback::{self, MagnetCache, ResolveFailure, ResolveRequest};
use super::session::{PikPakSessionManager, SessionError, SessionView};

/// 会话事件；每条账号命令最终恰好回投一条。
#[derive(Debug)]
pub struct Event {
    pub view: Option<SessionView>,
    pub error: Option<String>,
    pub captcha_url: Option<String>,
    pub expired: bool,
    pub notice: Option<String>,
    pub credentials_saved: bool,
    pub saved_username: Option<String>,
}

/// 播放取链事件；`Ready` 里是临时直链，不实现 `Debug`，避免误打日志。
pub enum PlaybackEvent {
    /// 自动选源前的 PikPak 缓存探测；`cached` 与请求里的磁力顺序一致。
    Probe {
        generation: u64,
        logged_in: bool,
        cached: Vec<bool>,
        error: Option<String>,
    },
    Stage {
        generation: u64,
        text: String,
    },
    Ready {
        generation: u64,
        /// 同对象、仅 Host 不同的候选地址；第一个是取链选中的主地址。
        urls: Vec<String>,
        label: String,
        file_name: String,
        size: u64,
    },
    /// `reason` 为空表示静默回退（例如未登录），不额外打扰用户。
    Fallback {
        generation: u64,
        reason: Option<String>,
    },
}

pub enum Command {
    RestoreSession,
    LoadCredentials,
    SaveCredentials {
        username: String,
        password: String,
    },
    Login {
        username: String,
        password: String,
        captcha: String,
        remember: bool,
    },
    LoginSaved,
    Logout,
    ForgetCredentials,
    RetryCaptcha {
        captcha: String,
    },
    ProbePlayback {
        generation: u64,
        probes: Vec<(String, Option<u32>)>,
    },
    ResolvePlayback {
        generation: u64,
        magnet: String,
        episode: Option<u32>,
    },
    /// 播放中刷新直链：结果只回给调用方，不投递 `PlaybackEvent`，
    /// 避免被当成新一次 `Ready` 而重启播放器。
    RelinkPlayback {
        magnet: String,
        episode: Option<u32>,
        reply: mpsc::SyncSender<Result<Vec<String>, String>>,
    },
    Shutdown,
}

impl Command {
    fn name(&self) -> &'static str {
        match self {
            Self::RestoreSession => "恢复会话",
            Self::LoadCredentials => "读取已保存账号",
            Self::SaveCredentials { .. } => "保存账号密码",
            Self::Login { .. } => "登录",
            Self::LoginSaved => "用保存的密码登录",
            Self::Logout => "退出登录",
            Self::ForgetCredentials => "忘记密码",
            Self::RetryCaptcha { .. } => "验证后重试",
            Self::ProbePlayback { .. } => "探测资源",
            Self::ResolvePlayback { .. } => "播放取链",
            Self::RelinkPlayback { .. } => "刷新播放直链",
            Self::Shutdown => "关闭服务",
        }
    }
}

pub struct Service {
    worker: OnceLock<Sender<Command>>,
    account_events: Arc<Mutex<Vec<Event>>>,
    playback_events: Arc<Mutex<Vec<PlaybackEvent>>>,
    generation: Arc<AtomicU64>,
}

impl Service {
    /// 首次需要发送命令时才启动后台线程。
    pub fn sender(&self) -> Sender<Command> {
        self.worker
            .get_or_init(|| {
                spawn(
                    Arc::clone(&self.account_events),
                    Arc::clone(&self.playback_events),
                    Arc::clone(&self.generation),
                )
            })
            .clone()
    }

    pub fn account_events(&self) -> Arc<Mutex<Vec<Event>>> {
        Arc::clone(&self.account_events)
    }

    pub fn playback_events(&self) -> Arc<Mutex<Vec<PlaybackEvent>>> {
        Arc::clone(&self.playback_events)
    }

    /// 开始一次新的播放取链；返回的 generation 必须随请求一起交给 worker。
    pub fn begin_playback(&self) -> u64 {
        self.generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    /// 用户停止 / 换片时作废仍在进行的取链。
    pub fn cancel_playback(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// 同步刷新一次播放直链（播放中节点失效时由本地代理调用）。
    pub fn relink(
        &self,
        magnet: &str,
        episode: Option<u32>,
        timeout: Duration,
    ) -> Result<Vec<String>, String> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.sender()
            .send(Command::RelinkPlayback {
                magnet: magnet.to_owned(),
                episode,
                reply,
            })
            .map_err(|_| "PikPak 后台已停止".to_owned())?;
        receiver
            .recv_timeout(timeout)
            .map_err(|_| "刷新播放直链超时".to_owned())?
    }

    pub fn shutdown(&self) {
        if let Some(sender) = self.worker.get() {
            let _ = sender.send(Command::Shutdown);
        }
    }
}

pub fn service() -> &'static Service {
    static SERVICE: OnceLock<Service> = OnceLock::new();
    SERVICE.get_or_init(|| Service {
        worker: OnceLock::new(),
        account_events: Arc::new(Mutex::new(Vec::new())),
        playback_events: Arc::new(Mutex::new(Vec::new())),
        generation: Arc::new(AtomicU64::new(0)),
    })
}

fn spawn(
    account_events: Arc<Mutex<Vec<Event>>>,
    playback_events: Arc<Mutex<Vec<PlaybackEvent>>>,
    generation: Arc<AtomicU64>,
) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("mocchi-pikpak".to_owned())
        .spawn(move || run(receiver, account_events, playback_events, generation))
        .expect("启动 PikPak 后台线程");
    sender
}

fn run(
    receiver: Receiver<Command>,
    account_events: Arc<Mutex<Vec<Event>>>,
    playback_events: Arc<Mutex<Vec<PlaybackEvent>>>,
    generation: Arc<AtomicU64>,
) {
    let mut worker = Worker {
        sessions: PikPakSessionManager::with_keyring(),
        config: Config::from_env(),
        account_events,
        playback_events,
        generation,
        magnet_cache: MagnetCache::new(),
        restore_attempted: false,
    };
    eprintln!("[mocchi] PikPak 后台线程已启动");
    for command in receiver {
        eprintln!("[mocchi] PikPak 后台：收到「{}」", command.name());
        match command {
            Command::RestoreSession => worker.restore_session(),
            Command::LoadCredentials => worker.load_credentials(),
            Command::SaveCredentials { username, password } => {
                worker.save_credentials(&username, &password)
            }
            Command::Login {
                username,
                password,
                captcha,
                remember,
            } => worker.login(&username, &password, &captcha, remember),
            Command::LoginSaved => worker.login_saved(),
            Command::Logout => worker.logout(),
            Command::ForgetCredentials => worker.forget_credentials(),
            Command::RetryCaptcha { captcha } => worker.retry_captcha(&captcha),
            Command::ProbePlayback { generation, probes } => {
                worker.probe_playback(generation, probes)
            }
            Command::ResolvePlayback {
                generation,
                magnet,
                episode,
            } => worker.resolve_playback(generation, magnet, episode),
            Command::RelinkPlayback {
                magnet,
                episode,
                reply,
            } => worker.relink_playback(magnet, episode, reply),
            Command::Shutdown => break,
        }
    }
}

struct Worker {
    sessions: PikPakSessionManager,
    config: Config,
    account_events: Arc<Mutex<Vec<Event>>>,
    playback_events: Arc<Mutex<Vec<PlaybackEvent>>>,
    generation: Arc<AtomicU64>,
    magnet_cache: MagnetCache,
    restore_attempted: bool,
}

impl Worker {
    fn emit_account(&self, event: Event) {
        if let Ok(mut events) = self.account_events.lock() {
            events.push(event);
        }
    }

    fn emit_view(&self, view: Option<SessionView>, notice: Option<String>) {
        self.emit_account(Event {
            view,
            error: None,
            captcha_url: None,
            expired: false,
            notice,
            credentials_saved: self.sessions.has_credentials(),
            saved_username: self.sessions.remembered_username(),
        });
    }

    fn emit_error(&self, error: SessionError) {
        self.emit_account(Event {
            view: self.sessions.view(),
            error: Some(error.message),
            captcha_url: error.captcha_url,
            expired: error.expired,
            notice: None,
            credentials_saved: self.sessions.has_credentials(),
            saved_username: self.sessions.remembered_username(),
        });
    }

    fn emit_expired(&self, message: &str) {
        self.emit_account(Event {
            view: None,
            error: Some(message.to_owned()),
            captcha_url: None,
            expired: true,
            notice: None,
            credentials_saved: self.sessions.has_credentials(),
            saved_username: self.sessions.remembered_username(),
        });
    }

    fn emit_playback(&self, event: PlaybackEvent) {
        if let Ok(mut events) = self.playback_events.lock() {
            events.push(event);
        }
    }

    fn restore_session(&mut self) {
        self.restore_attempted = true;
        eprintln!("[mocchi] PikPak 后台：开始恢复会话");
        match self.sessions.restore(&self.config) {
            Ok(outcome) => {
                eprintln!("[mocchi] PikPak 后台：会话恢复完成");
                match outcome.view.as_ref() {
                    Some(view) => self.magnet_cache.bind_account(&view.user_id),
                    None => self.magnet_cache.clear(),
                }
                self.emit_view(outcome.view, outcome.notice);
            }
            Err(error) => {
                if !error.expired && error.captcha_url.is_none() {
                    // 网络 / 钥匙串暂时失败：下次需要 PikPak 时再自动重试一次。
                    self.restore_attempted = false;
                }
                eprintln!("[mocchi] PikPak 后台：会话恢复失败：{}", error.message);
                self.emit_error(error);
            }
        }
    }

    /// 设置页回填只看本机钥匙串，不恢复会话、不发网络请求。
    fn load_credentials(&mut self) {
        if let Err(error) = self.sessions.load_remembered_credentials() {
            eprintln!(
                "[mocchi] PikPak 后台：读取已保存账号失败：{}",
                error.message
            );
        }
        self.emit_view(self.sessions.view(), None);
    }

    /// 自动保存只写钥匙串；登录和连接校验留给「测试」按钮。
    fn save_credentials(&mut self, username: &str, password: &str) {
        eprintln!("[mocchi] PikPak 后台：保存账号密码");
        match self.sessions.save_credentials(username, password) {
            Ok(()) => {
                self.restore_attempted = false;
                self.emit_view(self.sessions.view(), None);
            }
            Err(error) => self.emit_error(error),
        }
    }

    /// 播放取链前按需恢复一次会话；未登录时仍保持原有的 BT 回退。
    fn ensure_session_for_playback(&mut self) {
        if !self.restore_attempted {
            self.restore_session();
        }
    }

    fn login(&mut self, username: &str, password: &str, captcha: &str, remember: bool) {
        let captcha = (!captcha.trim().is_empty()).then_some(captcha);
        eprintln!("[mocchi] PikPak 后台：开始登录");
        match self
            .sessions
            .login(&self.config, username, password, captcha, remember)
        {
            Ok(view) => {
                eprintln!("[mocchi] PikPak 后台：登录完成");
                self.magnet_cache.bind_account(&view.user_id);
                self.emit_view(Some(view), None);
            }
            Err(error) => {
                self.emit_error(error);
            }
        }
    }

    fn logout(&mut self) {
        match self.sessions.logout() {
            Ok(()) => {
                self.magnet_cache.clear();
                self.emit_view(None, None);
            }
            Err(error) => {
                self.emit_error(error);
            }
        }
    }

    fn login_saved(&mut self) {
        eprintln!("[mocchi] PikPak 后台：使用保存的密码登录");
        match self.sessions.login_with_saved(&self.config) {
            Ok(view) => {
                self.magnet_cache.bind_account(&view.user_id);
                self.emit_view(Some(view), None);
            }
            Err(error) => self.emit_error(error),
        }
    }

    fn forget_credentials(&mut self) {
        match self.sessions.forget_credentials() {
            Ok(()) => self.emit_view(
                self.sessions.view(),
                Some(String::from("已忘记保存的 PikPak 密码")),
            ),
            Err(error) => self.emit_error(error),
        }
    }

    fn retry_captcha(&mut self, captcha: &str) {
        eprintln!("[mocchi] PikPak 后台：使用保存的密码重试验证");
        match self
            .sessions
            .login_with_saved_captcha(&self.config, captcha)
        {
            Ok(view) => {
                self.magnet_cache.bind_account(&view.user_id);
                self.emit_view(Some(view), None);
            }
            Err(error) => self.emit_error(error),
        }
    }

    fn probe_playback(&mut self, generation: u64, probes: Vec<(String, Option<u32>)>) {
        if request_cancelled(self.generation.load(Ordering::Acquire), generation) {
            return;
        }
        self.ensure_session_for_playback();
        let Some(client) = self.sessions.client() else {
            self.emit_playback(PlaybackEvent::Probe {
                generation,
                logged_in: false,
                cached: Vec::new(),
                error: None,
            });
            return;
        };

        // 两条候选并行探测：缓存命中直接判断，未命中的磁力清单并发请求。
        // 网络请求期间不持有缓存的锁，否则第二条仍会等第一条返回。
        let probes: Vec<(String, Option<u32>)> = probes.into_iter().take(2).collect();
        let mut results: Vec<(usize, Result<_, _>)> = Vec::with_capacity(probes.len());
        let mut pending = Vec::new();
        for (index, (magnet, episode)) in probes.iter().enumerate() {
            match self.magnet_cache.cached_listing(magnet) {
                Some(listing) => results.push((index, Ok((listing, *episode)))),
                None => pending.push((index, magnet.clone(), *episode)),
            }
        }
        if !pending.is_empty() {
            let fetched = thread::scope(|scope| {
                let handles: Vec<_> = pending
                    .into_iter()
                    .map(|(index, magnet, episode)| {
                        scope.spawn(move || {
                            (
                                index,
                                magnet.clone(),
                                episode,
                                client.list_magnet_resources(&magnet),
                            )
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join())
                    .collect::<Vec<_>>()
            });
            for outcome in fetched {
                match outcome {
                    Ok((index, magnet, episode, result)) => {
                        if let Ok(listing) = &result {
                            self.magnet_cache.remember_listing(&magnet, listing.clone());
                        }
                        results.push((index, result.map(|listing| (listing, episode))));
                    }
                    Err(_) => {
                        results.push((
                            usize::MAX,
                            Err(mocchi_pikpak::Error::ApiChanged(
                                "PikPak 缓存探测线程异常结束".to_owned(),
                            )),
                        ));
                    }
                }
            }
        }
        results.sort_by_key(|(index, _)| *index);
        let mut cached = Vec::with_capacity(results.len());
        let mut error = None;
        for (_, outcome) in results {
            match outcome {
                Ok((listing, episode)) => {
                    cached.push(playback::cached_in_listing(&listing, episode))
                }
                Err(failure) => {
                    cached.push(false);
                    error.get_or_insert_with(|| failure.to_string());
                }
            }
        }
        self.sync_tokens();
        if request_cancelled(self.generation.load(Ordering::Acquire), generation) {
            return;
        }
        self.emit_playback(PlaybackEvent::Probe {
            generation,
            logged_in: true,
            cached,
            error,
        });
    }

    fn resolve_playback(&mut self, generation: u64, magnet: String, episode: Option<u32>) {
        if request_cancelled(self.generation.load(Ordering::Acquire), generation) {
            eprintln!("[mocchi] PikPak 后台：丢弃过期的播放请求 {generation}");
            return;
        }
        self.ensure_session_for_playback();
        if self.sessions.client().is_none() {
            eprintln!("[mocchi] PikPak 后台：未登录，播放直接回退 BT");
            self.emit_playback(PlaybackEvent::Fallback {
                generation,
                reason: None,
            });
            return;
        }

        let request = ResolveRequest { magnet, episode };
        let events = Arc::clone(&self.playback_events);
        let current = Arc::clone(&self.generation);
        let mut allow_recover = true;
        loop {
            let result = {
                let Some(client) = self.sessions.client() else {
                    return;
                };
                playback::resolve(
                    client,
                    &mut self.magnet_cache,
                    &request,
                    |text| {
                        eprintln!("[mocchi] PikPak 取链：{text}");
                        if let Ok(mut queue) = events.lock() {
                            queue.push(PlaybackEvent::Stage {
                                generation,
                                text: text.to_owned(),
                            });
                        }
                    },
                    || {
                        let latest = current.load(Ordering::Acquire);
                        let cancelled = request_cancelled(latest, generation);
                        if cancelled {
                            eprintln!(
                                "[mocchi] PikPak 后台：取链已被取消（请求 {generation}，当前 {latest}）"
                            );
                        }
                        cancelled
                    },
                )
            };
            self.sync_tokens();

            if generation != self.generation.load(Ordering::Acquire) {
                return;
            }
            match result {
                Ok(resolved) => {
                    eprintln!("[mocchi] PikPak 取链完成：{}", resolved.label);
                    self.emit_playback(PlaybackEvent::Ready {
                        generation,
                        urls: resolved.candidates,
                        label: resolved.label,
                        file_name: resolved.file_name,
                        size: resolved.size,
                    });
                    return;
                }
                Err(ResolveFailure::Cancelled) => return,
                Err(ResolveFailure::Unavailable(reason)) => {
                    eprintln!("[mocchi] PikPak 回退 BT：{reason}");
                    self.emit_playback(PlaybackEvent::Fallback {
                        generation,
                        reason: Some(reason),
                    });
                    return;
                }
                Err(ResolveFailure::Failed { message, auth }) => {
                    eprintln!("[mocchi] PikPak 回退 BT：{message}");
                    if auth && allow_recover {
                        allow_recover = false;
                        eprintln!("[mocchi] PikPak 后台：尝试用保存的密码自动重登");
                        match self.sessions.recover(&self.config) {
                            Ok(view) => {
                                self.emit_view(
                                    Some(view),
                                    Some(String::from("PikPak 登录已过期，已自动重新登录")),
                                );
                                continue;
                            }
                            Err(error) => {
                                let _ = self.sessions.expire();
                                self.emit_error(error);
                                self.emit_playback(PlaybackEvent::Fallback {
                                    generation,
                                    reason: Some(String::from("PikPak 登录已过期，已回退 BT")),
                                });
                                return;
                            }
                        }
                    }
                    if auth {
                        let _ = self.sessions.expire();
                        self.emit_expired("PikPak 登录已过期，请重新登录");
                    }
                    let reason = if auth {
                        "PikPak 登录已过期，已回退 BT".to_owned()
                    } else {
                        format!("{message}，已回退 BT")
                    };
                    self.emit_playback(PlaybackEvent::Fallback {
                        generation,
                        reason: Some(reason),
                    });
                    return;
                }
            }
        }
    }

    /// 播放中刷新直链：复用缓存的临时文件 id，只查一次文件详情。
    ///
    /// 这里不投递 `Fallback`：播放已经开始，切 BT 的位置对不上；刷新失败就让
    /// 本地代理继续用现有节点重试，真的取不到再由播放器报错。
    fn relink_playback(
        &mut self,
        magnet: String,
        episode: Option<u32>,
        reply: mpsc::SyncSender<Result<Vec<String>, String>>,
    ) {
        self.ensure_session_for_playback();
        let mut allow_recover = true;
        let result = loop {
            let Some(client) = self.sessions.client() else {
                break Err("PikPak 未登录，无法刷新播放直链".to_owned());
            };
            match playback::refresh_links(client, &mut self.magnet_cache, &magnet, episode) {
                Ok(urls) => break Ok(urls),
                Err(ResolveFailure::Failed { message, auth }) if auth && allow_recover => {
                    allow_recover = false;
                    eprintln!("[mocchi] PikPak 刷新直链：登录已过期，尝试自动重登");
                    match self.sessions.recover(&self.config) {
                        Ok(view) => {
                            self.emit_view(
                                Some(view),
                                Some(String::from("PikPak 登录已过期，已自动重新登录")),
                            );
                            continue;
                        }
                        Err(error) => {
                            let _ = self.sessions.expire();
                            self.emit_error(error);
                            break Err(message);
                        }
                    }
                }
                Err(ResolveFailure::Failed { message, auth }) => {
                    if auth {
                        let _ = self.sessions.expire();
                        self.emit_expired("PikPak 登录已过期，请重新登录");
                    }
                    break Err(message);
                }
                Err(ResolveFailure::Unavailable(reason)) => break Err(reason),
                Err(ResolveFailure::Cancelled) => break Err("刷新直链已取消".to_owned()),
            }
        };
        self.sync_tokens();
        match &result {
            Ok(urls) => eprintln!("[mocchi] PikPak 刷新直链成功：{} 个候选节点", urls.len()),
            Err(error) => eprintln!("[mocchi] PikPak 刷新直链失败：{error}"),
        }
        let _ = reply.send(result);
    }

    fn sync_tokens(&mut self) {
        match self.sessions.sync_tokens() {
            Ok(true) => {}
            Ok(false) => {}
            Err(error) => eprintln!("[mocchi] 同步 PikPak 令牌失败：{error}"),
        }
    }
}

/// 只有 generation 被后续请求 / 停止操作推进后才算取消；相等表示仍然有效。
fn request_cancelled(latest: u64, generation: u64) -> bool {
    latest != generation
}

#[cfg(test)]
mod tests {
    use super::request_cancelled;

    #[test]
    fn request_is_only_cancelled_after_the_generation_moves_on() {
        assert!(!request_cancelled(7, 7));
        assert!(request_cancelled(8, 7));
    }
}
