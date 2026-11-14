use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use librqbit::ManagedTorrent;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_util::io::ReaderStream;

use crate::range::parse_range;
use crate::session::StopToken;

/// 只服务一个文件的本地 HTTP 服务。
pub(crate) struct StreamServer {
    pub url: String,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

struct StreamState {
    handle: Arc<ManagedTorrent>,
    file_id: usize,
    file_len: u64,
    content_type: &'static str,
    token: String,
    stop: Arc<StopToken>,
}

impl StreamServer {
    pub async fn start(
        handle: Arc<ManagedTorrent>,
        file_id: usize,
        file_len: u64,
        path: &Path,
        stop: Arc<StopToken>,
    ) -> Result<Self, String> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|err| format!("无法绑定本地串流端口：{err}"))?;
        let addr: SocketAddr = listener
            .local_addr()
            .map_err(|err| format!("无法读取本地串流地址：{err}"))?;
        let token = random_token().map_err(|err| format!("无法生成串流令牌：{err}"))?;
        let state = Arc::new(StreamState {
            handle,
            file_id,
            file_len,
            content_type: content_type(path),
            token: token.clone(),
            stop,
        });
        let app = Router::new()
            .route("/{token}", get(handle_request).head(handle_request))
            .with_state(state);

        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let serve = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        let task = tokio::spawn(async move {
            if let Err(err) = serve.await {
                eprintln!("[ani-qt] 本地 BT 串流停止：{err}");
            }
        });

        Ok(Self {
            url: format!("http://{addr}/{token}"),
            shutdown: Some(shutdown_tx),
            task,
        })
    }

    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        self.task.abort();
    }
}

async fn handle_request(
    State(state): State<Arc<StreamState>>,
    AxumPath(token): AxumPath<String>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    if token != state.token {
        return StatusCode::NOT_FOUND.into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if state.stop.is_stopped() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let range = headers
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .map(|value| parse_range(value, state.file_len));
    let (partial, start, end) = match range {
        None => (false, 0, state.file_len.saturating_sub(1)),
        Some(Ok(Some((start, end)))) => (true, start, end),
        Some(Err(_)) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(CONTENT_RANGE, format!("bytes */{}", state.file_len))
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::RANGE_NOT_SATISFIABLE.into_response());
        }
        Some(Ok(None)) => (false, 0, state.file_len.saturating_sub(1)),
    };
    let length = end.saturating_sub(start) + 1;
    let status = if partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };

    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, state.content_type)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, length.to_string());
    if partial {
        builder = builder.header(
            CONTENT_RANGE,
            format!("bytes {start}-{end}/{}", state.file_len),
        );
    }

    if method == Method::HEAD {
        return builder
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }

    let mut stream = match Arc::clone(&state.handle).stream(state.file_id).await {
        Ok(stream) => stream,
        Err(err) => {
            eprintln!("[ani-qt] BT 串流打开文件失败：{err:#}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if start > 0 {
        if let Err(err) = stream.seek(std::io::SeekFrom::Start(start)).await {
            eprintln!("[ani-qt] BT 串流跳转失败：{err}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    }
    let body = Body::from_stream(ReaderStream::with_capacity(stream.take(length), 256 * 1024));
    builder
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mkv") => "video/x-matroska",
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("avi") => "video/x-msvideo",
        Some("mov") => "video/quicktime",
        Some("ts") | Some("m2ts") => "video/mp2t",
        Some("flv") => "video/x-flv",
        Some("wmv") => "video/x-ms-wmv",
        _ => "application/octet-stream",
    }
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| err.to_string())?;
    let mut token = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(token, "{byte:02x}");
    }
    Ok(token)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use librqbit::{
        create_torrent, AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions,
        Session, SessionOptions,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ani-bt-{name}-{}-{}",
            std::process::id(),
            random_token().unwrap_or_else(|_| "token".to_owned())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_content() -> Vec<u8> {
        (0..300_000u32)
            .map(|index| (index.wrapping_mul(31) % 251) as u8)
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ranges_are_served_from_a_real_torrent_stream() {
        let root = temp_dir("range");
        let source_dir = root.join("source");
        std::fs::create_dir_all(&source_dir).unwrap();
        let content = test_content();
        std::fs::write(source_dir.join("video.mkv"), &content).unwrap();

        let torrent = create_torrent(
            &source_dir,
            CreateTorrentOptions {
                name: None,
                trackers: Vec::new(),
                piece_length: Some(16 * 1024),
            },
            &librqbit::spawn_utils::BlockingSpawner::new(1),
        )
        .await
        .unwrap();

        let seeder = Session::new_with_opts(
            source_dir.clone(),
            SessionOptions {
                dht: None,
                persistence: None,
                listen: Some(ListenerOptions {
                    listen_addr: "127.0.0.1:0".parse().unwrap(),
                    ..ListenerOptions::default()
                }),
                ..SessionOptions::default()
            },
        )
        .await
        .unwrap();
        let seeder_handle = seeder
            .add_torrent(
                AddTorrent::from_bytes(torrent.as_bytes().unwrap()),
                Some(AddTorrentOptions {
                    paused: false,
                    output_folder: Some(source_dir.to_string_lossy().into_owned()),
                    overwrite: true,
                    ..AddTorrentOptions::default()
                }),
            )
            .await
            .unwrap()
            .into_handle()
            .unwrap();
        tokio::time::timeout(
            Duration::from_secs(10),
            seeder_handle.wait_until_completed(),
        )
        .await
        .unwrap()
        .unwrap();
        let peer = seeder.listen_addr().unwrap();

        let client_dir = root.join("client");
        std::fs::create_dir_all(&client_dir).unwrap();
        let client = Session::new_with_opts(
            client_dir,
            SessionOptions {
                dht: None,
                persistence: None,
                ..SessionOptions::default()
            },
        )
        .await
        .unwrap();
        let client_handle = client
            .add_torrent(
                AddTorrent::from_bytes(torrent.as_bytes().unwrap()),
                Some(AddTorrentOptions {
                    paused: false,
                    initial_peers: Some(vec![peer]),
                    ..AddTorrentOptions::default()
                }),
            )
            .await
            .unwrap()
            .into_handle()
            .unwrap();
        client_handle.wait_until_initialized().await.unwrap();

        let server = StreamServer::start(
            client_handle,
            0,
            content.len() as u64,
            Path::new("video.mkv"),
            Arc::new(StopToken::default()),
        )
        .await
        .unwrap();
        let authority = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap()
            .0
            .to_owned();
        let path = format!("/{}", server.url.rsplit_once('/').unwrap().1);

        let response = tokio::time::timeout(Duration::from_secs(10), async {
            let mut socket = tokio::net::TcpStream::connect(&authority).await.unwrap();
            socket
                .write_all(
                    format!(
                        "GET {path} HTTP/1.1\r\nHost: {authority}\r\nRange: bytes=1000-1999\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let mut response = Vec::new();
            socket.read_to_end(&mut response).await.unwrap();
            response
        })
        .await
        .unwrap();

        let split = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8_lossy(&response[..split]).to_ascii_lowercase();
        let body = &response[split + 4..];
        assert!(head.starts_with("http/1.1 206"), "{head}");
        assert!(
            head.contains("content-range: bytes 1000-1999/300000"),
            "{head}"
        );
        assert_eq!(body, &content[1000..2000]);

        server.shutdown();
        client.stop().await;
        seeder.stop().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
