use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use mocchi_sniff::{protocol_error_line, Action, Server, SniffOutcome};

const POLL_EXIT: c_int = -1;
const POLL_IDLE: c_int = -2;
const MAX_LINE_BYTES: usize = 1024 * 1024;

extern "C" {
    fn mocchi_sniff_install_message_handler();
    fn mocchi_sniff_initialize_webengine() -> c_int;
    fn mocchi_sniff_run(
        argc: c_int,
        argv: *mut *mut c_char,
        wake_fd: c_int,
        poll_callback: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
        userdata: *mut c_void,
    ) -> c_int;
    fn mocchi_sniff_submit(
        id: *const c_char,
        page_url: *const c_char,
        headers_json: *const c_char,
        timeout_ms: c_int,
        result_callback: Option<unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void)>,
        userdata: *mut c_void,
    ) -> c_int;
    fn mocchi_sniff_cancel(id: *const c_char) -> c_int;
}

struct ProtocolWriter {
    file: File,
}

impl ProtocolWriter {
    fn from_stdout() -> io::Result<Self> {
        let protocol_fd = unsafe { libc::dup(libc::STDOUT_FILENO) };
        if protocol_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(protocol_fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            let error = io::Error::last_os_error();
            unsafe { libc::close(protocol_fd) };
            return Err(error);
        }
        if unsafe { libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) } < 0 {
            let error = io::Error::last_os_error();
            unsafe { libc::close(protocol_fd) };
            return Err(error);
        }
        Ok(Self {
            file: unsafe { File::from_raw_fd(protocol_fd) },
        })
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.file.write_all(line.as_bytes())?;
        self.file.write_all(b"\n")?;
        self.file.flush()
    }
}

enum Inbound {
    Line(String),
    Invalid(String),
    Eof,
}

fn wake_writer(fd: RawFd) {
    let byte = 1u8;
    loop {
        let written = unsafe { libc::write(fd, (&byte as *const u8).cast(), 1) };
        if written >= 0 {
            break;
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        break;
    }
}

fn spawn_stdin_reader(tx: Sender<Inbound>, wake_fd: RawFd) {
    let _ = thread::Builder::new()
        .name("mocchi-sniff-stdin".to_owned())
        .spawn(move || {
            let stdin = io::stdin();
            let mut reader = BufReader::new(stdin.lock());
            let mut bytes = Vec::new();
            loop {
                bytes.clear();
                match reader.read_until(b'\n', &mut bytes) {
                    Ok(0) => {
                        let _ = tx.send(Inbound::Eof);
                        wake_writer(wake_fd);
                        break;
                    }
                    Ok(_) => {
                        let inbound = if bytes.len() > MAX_LINE_BYTES {
                            Inbound::Invalid("请求行过长".to_owned())
                        } else {
                            match String::from_utf8(bytes.clone()) {
                                Ok(line) => Inbound::Line(line),
                                Err(_) => Inbound::Invalid("请求不是有效的 UTF-8".to_owned()),
                            }
                        };
                        if tx.send(inbound).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = tx.send(Inbound::Invalid(format!("读取 stdin 失败：{error}")));
                        let _ = tx.send(Inbound::Eof);
                        wake_writer(wake_fd);
                        break;
                    }
                }
                wake_writer(wake_fd);
            }
        });
}

struct OutcomeQueue {
    outcomes: RefCell<Vec<(String, String)>>,
}

impl OutcomeQueue {
    fn new() -> Self {
        Self {
            outcomes: RefCell::new(Vec::new()),
        }
    }

    fn push(&self, id: String, outcome: String) {
        self.outcomes.borrow_mut().push((id, outcome));
    }

    fn drain(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.outcomes.borrow_mut())
    }
}

unsafe extern "C" fn result_callback(
    id: *const c_char,
    outcome_json: *const c_char,
    userdata: *mut c_void,
) {
    if id.is_null() || outcome_json.is_null() || userdata.is_null() {
        return;
    }
    let queue = &*(userdata as *const OutcomeQueue);
    let id = CStr::from_ptr(id).to_string_lossy().into_owned();
    let outcome = CStr::from_ptr(outcome_json).to_string_lossy().into_owned();
    queue.push(id, outcome);
}

struct Runtime {
    protocol: ProtocolWriter,
    server: Server,
    inbound: Receiver<Inbound>,
    outcomes: Box<OutcomeQueue>,
    ready_sent: bool,
    quit: bool,
}

impl Runtime {
    fn new(protocol: ProtocolWriter, inbound: Receiver<Inbound>) -> Self {
        Self {
            protocol,
            server: Server::new(),
            inbound,
            outcomes: Box::new(OutcomeQueue::new()),
            ready_sent: false,
            quit: false,
        }
    }

    fn poll(&mut self) -> c_int {
        if self.quit {
            return POLL_EXIT;
        }
        if !self.ready_sent {
            if self.protocol.write_line(&Server::ready_line()).is_err() {
                self.quit = true;
                return POLL_EXIT;
            }
            self.ready_sent = true;
        }

        let now = Instant::now();
        let mut actions = Vec::new();
        while let Ok(inbound) = self.inbound.try_recv() {
            match inbound {
                Inbound::Line(line) => actions.extend(self.server.handle_line(&line, now)),
                Inbound::Invalid(message) => {
                    actions.push(Action::Write(protocol_error_line(None, &message)));
                }
                Inbound::Eof => actions.extend(self.server.handle_eof(now)),
            }
        }
        for (id, outcome) in self.outcomes.drain() {
            actions.extend(self.server.handle_backend_result(&id, &outcome, now));
        }
        actions.extend(self.server.handle_deadlines(now));

        loop {
            let mut followups = Vec::new();
            for action in actions {
                match action {
                    Action::Write(line) => {
                        if let Err(error) = self.protocol.write_line(&line) {
                            eprintln!("[mocchi-sniff] 写协议输出失败：{error}");
                            self.quit = true;
                            break;
                        }
                    }
                    Action::Submit(request) => {
                        let request_id = request.id.clone();
                        let submitted = match (
                            CString::new(request.id),
                            CString::new(request.page_url),
                            CString::new(request.headers_json),
                        ) {
                            (Ok(id), Ok(page_url), Ok(headers_json)) => {
                                let outcome_ptr = self.outcomes.as_ref() as *const OutcomeQueue;
                                let status = unsafe {
                                    mocchi_sniff_submit(
                                        id.as_ptr(),
                                        page_url.as_ptr(),
                                        headers_json.as_ptr(),
                                        request.timeout_ms.min(c_int::MAX as u64) as c_int,
                                        Some(result_callback),
                                        outcome_ptr.cast_mut().cast(),
                                    )
                                };
                                status == 0
                            }
                            _ => false,
                        };
                        if !submitted {
                            let outcome = serde_json::to_string(&SniffOutcome::unavailable(
                                "mocchi-sniff 无法接受嗅探请求",
                            ))
                            .unwrap_or_else(|_| "{}".to_owned());
                            followups.extend(self.server.handle_backend_result(
                                &request_id,
                                &outcome,
                                now,
                            ));
                        }
                    }
                    Action::Cancel(id) => {
                        if let Ok(id) = CString::new(id) {
                            unsafe {
                                mocchi_sniff_cancel(id.as_ptr());
                            }
                        }
                    }
                    Action::Exit => {
                        self.quit = true;
                    }
                }
            }
            for (id, outcome) in self.outcomes.drain() {
                followups.extend(self.server.handle_backend_result(&id, &outcome, now));
            }
            if followups.is_empty() {
                break;
            }
            actions = followups;
        }

        if self.quit {
            return POLL_EXIT;
        }
        match self.server.next_deadline() {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                remaining.as_millis().min(c_int::MAX as u128) as c_int
            }
            None => POLL_IDLE,
        }
    }
}

unsafe extern "C" fn poll_callback(userdata: *mut c_void) -> c_int {
    if userdata.is_null() {
        return POLL_EXIT;
    }
    let runtime = &mut *(userdata as *mut Runtime);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.poll())) {
        Ok(next) => next,
        Err(_) => {
            eprintln!("[mocchi-sniff] 协议轮询发生 panic");
            POLL_EXIT
        }
    }
}

fn main() -> ExitCode {
    let protocol = match ProtocolWriter::from_stdout() {
        Ok(protocol) => protocol,
        Err(error) => {
            eprintln!("[mocchi-sniff] 无法接管协议输出：{error}");
            return ExitCode::from(2);
        }
    };

    unsafe { mocchi_sniff_install_message_handler() };
    // QtWebEngine 必须在 QGuiApplication（mocchi_sniff_run 内）创建之前初始化。
    if unsafe { mocchi_sniff_initialize_webengine() } != 1 {
        eprintln!("[mocchi-sniff] WebEngine 必须在 QGuiApplication 之前初始化");
        return ExitCode::from(2);
    }

    let mut pipe_fds = [0 as RawFd; 2];
    if unsafe { libc::pipe2(pipe_fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        eprintln!(
            "[mocchi-sniff] 无法创建唤醒管道：{}",
            io::Error::last_os_error()
        );
        return ExitCode::from(2);
    }
    let read_fd = unsafe { OwnedFd::from_raw_fd(pipe_fds[0]) };
    let write_fd = Arc::new(unsafe { OwnedFd::from_raw_fd(pipe_fds[1]) });

    let (tx, rx) = mpsc::channel();
    spawn_stdin_reader(tx, write_fd.as_raw_fd());

    let mut runtime = Runtime::new(protocol, rx);
    let args: Vec<CString> = std::env::args_os()
        .map(|arg| {
            CString::new(arg.as_bytes()).unwrap_or_else(|_| CString::new("mocchi-sniff").unwrap())
        })
        .collect();
    let mut argv: Vec<*mut c_char> = args.iter().map(|arg| arg.as_ptr().cast_mut()).collect();
    argv.push(std::ptr::null_mut());
    let argc = (argv.len() - 1) as c_int;

    let exit_code = unsafe {
        mocchi_sniff_run(
            argc,
            argv.as_mut_ptr(),
            read_fd.as_raw_fd(),
            Some(poll_callback),
            (&mut runtime as *mut Runtime).cast(),
        )
    };
    ExitCode::from(exit_code.clamp(0, 255) as u8)
}
