//! PikPak 账号后台线程：钥匙串与网络都不在 GUI 线程执行。

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ani_pikpak::Config;

use super::session::{PikPakSessionManager, SessionError, SessionView};

/// 会话事件；每条命令最终恰好回投一条。
#[derive(Debug)]
pub struct Event {
    pub view: Option<SessionView>,
    pub error: Option<String>,
    pub captcha_url: Option<String>,
    pub expired: bool,
    pub notice: Option<String>,
}

pub enum Command {
    RestoreSession,
    Login {
        username: String,
        password: String,
        captcha: String,
    },
    Logout,
    Shutdown,
}

pub fn spawn(events: Arc<Mutex<Vec<Event>>>) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || run(receiver, events));
    sender
}

fn run(receiver: Receiver<Command>, events: Arc<Mutex<Vec<Event>>>) {
    let mut worker = Worker {
        sessions: PikPakSessionManager::with_keyring(),
        config: Config::from_env(),
        events,
    };
    for command in receiver {
        match command {
            Command::RestoreSession => worker.restore_session(),
            Command::Login {
                username,
                password,
                captcha,
            } => worker.login(&username, &password, &captcha),
            Command::Logout => worker.logout(),
            Command::Shutdown => break,
        }
    }
}

struct Worker {
    sessions: PikPakSessionManager,
    config: Config,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Worker {
    fn emit(&self, event: Event) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }

    fn emit_view(&self, view: Option<SessionView>, notice: Option<String>) {
        self.emit(Event {
            view,
            error: None,
            captcha_url: None,
            expired: false,
            notice,
        });
    }

    fn emit_error(&self, error: SessionError) {
        self.emit(Event {
            view: self.sessions.view(),
            error: Some(error.message),
            captcha_url: error.captcha_url,
            expired: error.expired,
            notice: None,
        });
    }

    fn restore_session(&mut self) {
        // 让 QML 先完成首帧，再碰钥匙串。
        thread::sleep(Duration::from_millis(250));
        match self.sessions.restore(&self.config) {
            Ok(outcome) => self.emit_view(outcome.view, outcome.notice),
            Err(error) => self.emit_error(error),
        }
    }

    fn login(&mut self, username: &str, password: &str, captcha: &str) {
        let captcha = (!captcha.trim().is_empty()).then_some(captcha);
        match self
            .sessions
            .login(&self.config, username, password, captcha)
        {
            Ok(view) => self.emit_view(Some(view), None),
            Err(error) => self.emit_error(error),
        }
    }

    fn logout(&mut self) {
        match self.sessions.logout() {
            Ok(()) => self.emit_view(None, None),
            Err(error) => self.emit_error(error),
        }
    }
}
