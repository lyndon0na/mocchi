//! PikPak 账号 QML 桥接。

use std::pin::Pin;
use std::sync::{mpsc::Sender, Arc, Mutex};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use crate::pikpak::worker::{self, Command, Event};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(bool, logged_in, cxx_name = "loggedIn", READ, NOTIFY = changed)]
        #[qproperty(QString, username, READ, NOTIFY = changed)]
        #[qproperty(QString, user_id, cxx_name = "userId", READ, NOTIFY = changed)]
        #[qproperty(bool, busy, READ, NOTIFY = changed)]
        #[qproperty(bool, restoring, READ, NOTIFY = changed)]
        #[qproperty(QString, status, READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(QString, captcha_url, cxx_name = "captchaUrl", READ, NOTIFY = changed)]
        #[qproperty(bool, credentials_saved, cxx_name = "credentialsSaved", READ, NOTIFY = changed)]
        #[qproperty(QString, saved_username, cxx_name = "savedUsername", READ, NOTIFY = changed)]
        type PikPak = super::PikPakRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "restoreSession"]
        fn restore_session(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "ensureSession"]
        fn ensure_session(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "loadCredentials"]
        fn load_credentials(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "saveCredentials"]
        fn save_credentials(self: Pin<&mut Self>, username: QString, password: QString);

        #[qinvokable]
        fn login(
            self: Pin<&mut Self>,
            username: QString,
            password: QString,
            captcha: QString,
            remember: bool,
        );

        #[qinvokable]
        #[cxx_name = "loginWithSaved"]
        fn login_with_saved(self: Pin<&mut Self>);

        #[qinvokable]
        fn logout(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "forgetCredentials"]
        fn forget_credentials(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "retryCaptcha"]
        fn retry_captcha(self: Pin<&mut Self>, captcha: QString);

        #[qinvokable]
        #[cxx_name = "clearError"]
        fn clear_error(self: Pin<&mut Self>);

        #[qinvokable]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        fn shutdown(self: &Self);
    }
}

pub struct PikPakRust {
    logged_in: bool,
    username: QString,
    user_id: QString,
    busy: bool,
    busy_count: i32,
    restoring: bool,
    session_checked: bool,
    status: QString,
    error: QString,
    captcha_url: QString,
    credentials_saved: bool,
    saved_username: QString,
    events: Arc<Mutex<Vec<Event>>>,
    sender: Sender<Command>,
    disable_restore: bool,
}

impl Default for PikPakRust {
    fn default() -> Self {
        let service = worker::service();
        let events = service.account_events();
        let sender = service.sender();
        let disable_restore = std::env::var_os("MOCHI_PIKPAK_DISABLE_AUTH").is_some();
        Self {
            logged_in: false,
            username: QString::default(),
            user_id: QString::default(),
            busy: false,
            busy_count: 0,
            restoring: false,
            session_checked: false,
            status: QString::from("未登录"),
            error: QString::default(),
            captcha_url: QString::default(),
            credentials_saved: false,
            saved_username: QString::default(),
            events,
            sender,
            disable_restore,
        }
    }
}

impl PikPakRust {
    fn enqueue(&mut self, command: Command) {
        self.busy_count += 1;
        self.busy = true;
        if self.sender.send(command).is_err() {
            self.busy_count = self.busy_count.saturating_sub(1);
            self.busy = self.busy_count > 0;
            self.error = QString::from("PikPak 后台服务已停止");
        }
    }

    /// 本地读写钥匙串很快，不把按钮切到「连接中…」。
    fn enqueue_quiet(&mut self, command: Command) {
        self.busy_count += 1;
        if self.sender.send(command).is_err() {
            self.busy_count = self.busy_count.saturating_sub(1);
            self.busy = self.busy_count > 0;
            self.error = QString::from("PikPak 后台服务已停止");
        }
    }

    fn apply(&mut self, event: Event) {
        self.restoring = false;
        let retryable = event.view.is_none()
            && event.error.is_some()
            && !event.expired
            && event.captcha_url.is_none();
        self.session_checked = !retryable;
        self.busy_count = self.busy_count.saturating_sub(1);
        self.busy = self.busy_count > 0;
        self.credentials_saved = event.credentials_saved;
        self.saved_username = event
            .saved_username
            .map(|name| QString::from(name.as_str()))
            .unwrap_or_default();
        if let Some(view) = event.view {
            self.logged_in = true;
            self.username = QString::from(view.username.as_str());
            self.user_id = QString::from(view.user_id.as_str());
            self.status = QString::from(event.notice.as_deref().unwrap_or("已登录"));
        } else {
            self.logged_in = false;
            self.username = QString::default();
            self.user_id = QString::default();
            self.status = if event.expired {
                QString::from("登录已过期")
            } else {
                QString::from("未登录")
            };
        }

        if let Some(error) = event.error {
            let needs_captcha = error.contains("人机验证");
            self.error = QString::from(error.as_str());
            self.status = if event.expired {
                QString::from("登录已过期")
            } else if event.captcha_url.is_some() || needs_captcha {
                QString::from("需要人机验证")
            } else {
                QString::from("登录失败")
            };
        } else {
            self.error = QString::default();
        }
        self.captcha_url = event
            .captcha_url
            .map(|url| QString::from(url.as_str()))
            .unwrap_or_default();
    }
}

impl qobject::PikPak {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    pub fn restore_session(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.disable_restore {
                rust.status = QString::from("未登录");
                rust.restoring = false;
            } else {
                rust.restoring = true;
                rust.status = QString::from("正在恢复登录…");
                rust.error = QString::default();
                rust.captcha_url = QString::default();
                rust.enqueue(Command::RestoreSession);
            }
        }
        self.as_mut().notify();
    }

    /// 首次需要 PikPak（打开设置账号区或开始播放）时才恢复会话。
    pub fn ensure_session(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.disable_restore || rust.restoring || rust.session_checked {
                return;
            }
            rust.restoring = true;
            rust.status = QString::from("正在恢复登录…");
            rust.error = QString::default();
            rust.captcha_url = QString::default();
            rust.enqueue(Command::RestoreSession);
        }
        self.as_mut().notify();
    }

    /// 只读取钥匙串里的账号信息回填设置页，不发起网络校验。
    pub fn load_credentials(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.disable_restore {
                return;
            }
            rust.enqueue_quiet(Command::LoadCredentials);
        }
        self.as_mut().notify();
    }

    /// 只保存账号密码到钥匙串；连接测试由设置页「测试」按钮触发。
    pub fn save_credentials(mut self: Pin<&mut Self>, username: QString, password: QString) {
        let username = username.to_string();
        let password = password.to_string();
        let validation = if username.trim().is_empty() {
            Some("请填写 PikPak 账号")
        } else if password.is_empty() {
            Some("请填写 PikPak 密码")
        } else {
            None
        };
        {
            let mut rust = self.as_mut().rust_mut();
            match validation {
                Some(message) => rust.error = QString::from(message),
                None => {
                    rust.error = QString::default();
                    rust.enqueue_quiet(Command::SaveCredentials { username, password });
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn login(
        mut self: Pin<&mut Self>,
        username: QString,
        password: QString,
        captcha: QString,
        remember: bool,
    ) {
        let username = username.to_string();
        let password = password.to_string();
        let captcha = captcha.to_string();
        let validation = if username.trim().is_empty() {
            Some("请填写 PikPak 账号")
        } else if password.is_empty() {
            Some("请填写 PikPak 密码")
        } else {
            None
        };
        {
            let mut rust = self.as_mut().rust_mut();
            match validation {
                Some(message) => rust.error = QString::from(message),
                None => {
                    rust.error = QString::default();
                    rust.captcha_url = QString::default();
                    rust.status = QString::from("正在登录 PikPak…");
                    rust.enqueue(Command::Login {
                        username,
                        password,
                        captcha,
                        remember,
                    });
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn logout(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.status = QString::from("正在退出…");
            rust.enqueue(Command::Logout);
        }
        self.as_mut().notify();
    }

    pub fn login_with_saved(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::default();
            rust.captcha_url = QString::default();
            rust.status = QString::from("正在使用保存的密码登录…");
            rust.enqueue(Command::LoginSaved);
        }
        self.as_mut().notify();
    }

    pub fn forget_credentials(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.status = QString::from("正在忘记保存的密码…");
            rust.enqueue(Command::ForgetCredentials);
        }
        self.as_mut().notify();
    }

    pub fn retry_captcha(mut self: Pin<&mut Self>, captcha: QString) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::default();
            rust.status = QString::from("正在使用保存的密码重试…");
            rust.enqueue(Command::RetryCaptcha {
                captcha: captcha.to_string(),
            });
        }
        self.as_mut().notify();
    }

    pub fn clear_error(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::default();
            if !rust.logged_in && rust.captcha_url.is_empty() {
                rust.status = QString::from("未登录");
            }
        }
        self.as_mut().notify();
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let events = {
            let mut queue = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        if events.is_empty() {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            for event in events {
                rust.apply(event);
            }
        }
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        let _ = self.sender.send(Command::Shutdown);
    }
}
