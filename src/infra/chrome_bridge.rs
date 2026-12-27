//! Jembatan komunikasi Chrome <-> MPlay: server HTTP loopback lokal bertoken & Native Messaging Host.

use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::domain::{
    desktop_integration::LaunchRequest,
    downloader::{
        BridgeAction, BridgeRequest, BridgeResponse, decode_native_message, encode_native_message,
    },
};

use super::win_single_instance;

const MAX_HTTP_BODY_BYTES: usize = 64 * 1024;
const READ_TIMEOUT_MS: u64 = 1500;
const SPAWN_WAIT_STEPS: usize = 50;
const SPAWN_WAIT_MS: u64 = 150;
#[cfg(windows)]
const DETACHED_NEW_GROUP_FLAGS: u32 = 0x0000_0008 | 0x0000_0200;

/// Mengetahui apakah proses diluncurkan Chrome sebagai Native Messaging Host.
#[must_use]
pub fn is_native_host_launch() -> bool {
    env::args_os().skip(1).any(|arg| {
        let s = arg.to_string_lossy();
        s == "--chrome-native-host" || s.starts_with("chrome-extension://")
    })
}

/// Server HTTP loopback `127.0.0.1` berautentikasi token untuk ekstensi Chrome mode unpacked.
pub struct ChromeLoopbackBridge {
    port: u16,
    token: Arc<std::sync::RwLock<String>>,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    active_count: Arc<AtomicUsize>,
    last_seen_unix: Arc<AtomicI64>,
    rx: mpsc::Receiver<BridgeRequest>,
    worker: Option<JoinHandle<()>>,
}

impl ChromeLoopbackBridge {
    pub fn start(port: u16, token: String, enabled: bool) -> Option<Self> {
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(err) => {
                tracing::warn!(port, error = %err, "gagal membuka HTTP bridge ekstensi Chrome");
                return None;
            }
        };
        let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let token_lock = Arc::new(std::sync::RwLock::new(token));
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let active_count = Arc::new(AtomicUsize::new(0));
        let last_seen_unix = Arc::new(AtomicI64::new(0));

        let stop_c = Arc::clone(&stop);
        let token_c = Arc::clone(&token_lock);
        let enabled_c = Arc::clone(&enabled_flag);
        let active_c = Arc::clone(&active_count);
        let seen_c = Arc::clone(&last_seen_unix);

        let worker = thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_c.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut conn) = stream else {
                    continue;
                };
                handle_http_connection(&mut conn, &token_c, &enabled_c, &active_c, &seen_c, &tx);
            }
        });

        Some(Self {
            port: actual_port,
            token: token_lock,
            enabled: enabled_flag,
            stop,
            active_count,
            last_seen_unix,
            rx,
            worker: Some(worker),
        })
    }

    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    #[must_use]
    pub fn last_seen_unix(&self) -> i64 {
        self.last_seen_unix.load(Ordering::Relaxed)
    }

    pub fn update_config(&self, enabled: bool, token: &str, active_downloads: usize) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.active_count.store(active_downloads, Ordering::Relaxed);
        if let Ok(mut g) = self.token.write() {
            *g = token.to_string();
        }
    }

    pub fn drain_requests(&self) -> Vec<BridgeRequest> {
        let mut out = Vec::new();
        while let Ok(req) = self.rx.try_recv() {
            out.push(req);
        }
        out
    }
}

impl Drop for ChromeLoopbackBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn handle_http_connection(
    stream: &mut TcpStream,
    token_lock: &std::sync::RwLock<String>,
    enabled: &AtomicBool,
    active_count: &AtomicUsize,
    last_seen: &AtomicI64,
    tx: &mpsc::Sender<BridgeRequest>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(READ_TIMEOUT_MS)));
    let Ok((method, path, origin, req_token, body)) = read_http_request(stream) else {
        return;
    };

    if !enabled.load(Ordering::Relaxed) {
        write_http_json(
            stream,
            "503 Service Unavailable",
            origin.as_deref(),
            r#"{"ok":false,"error":"bridge nonaktif"}"#,
        );
        return;
    }
    if method == "OPTIONS" {
        write_http_preflight(stream, origin.as_deref());
        return;
    }
    if !origin_allowed(origin.as_deref()) {
        write_http_json(
            stream,
            "403 Forbidden",
            origin.as_deref(),
            r#"{"ok":false,"error":"origin ditolak"}"#,
        );
        return;
    }

    let expected_token = token_lock.read().map(|g| g.clone()).unwrap_or_default();
    if req_token.as_deref() != Some(expected_token.as_str()) {
        write_http_json(
            stream,
            "401 Unauthorized",
            origin.as_deref(),
            r#"{"ok":false,"error":"token tidak valid"}"#,
        );
        return;
    }

    dispatch_http_route(
        stream,
        &method,
        &path,
        origin.as_deref(),
        &body,
        active_count,
        last_seen,
        tx,
    );
}

#[allow(clippy::too_many_arguments)]
fn dispatch_http_route(
    stream: &mut TcpStream,
    method: &str,
    path: &str,
    origin: Option<&str>,
    body: &[u8],
    active_count: &AtomicUsize,
    last_seen: &AtomicI64,
    tx: &mpsc::Sender<BridgeRequest>,
) {
    if method == "GET" && path == "/health" {
        last_seen.store(now_unix_secs(), Ordering::Relaxed);
        let resp = BridgeResponse {
            ok: true,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            active_count: active_count.load(Ordering::Relaxed),
            message: "siap".into(),
            error: None,
        };
        let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
        write_http_json(stream, "200 OK", origin, &json);
        return;
    }

    if method == "POST" && path == "/api/bridge" {
        let Ok(req) = serde_json::from_slice::<BridgeRequest>(body) else {
            write_http_json(
                stream,
                "400 Bad Request",
                origin,
                r#"{"ok":false,"error":"payload JSON tidak valid"}"#,
            );
            return;
        };
        last_seen.store(now_unix_secs(), Ordering::Relaxed);
        let is_ping = req.action == BridgeAction::Ping;
        if !is_ping {
            let _ = tx.send(req);
        }
        let resp = BridgeResponse {
            ok: true,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            active_count: active_count.load(Ordering::Relaxed),
            message: if is_ping {
                "pong".into()
            } else {
                "diterima".into()
            },
            error: None,
        };
        let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
        write_http_json(stream, "200 OK", origin, &json);
        return;
    }

    write_http_json(
        stream,
        "404 Not Found",
        origin,
        r#"{"ok":false,"error":"endpoint tidak ditemukan"}"#,
    );
}

#[allow(clippy::type_complexity)]
fn read_http_request(
    stream: &TcpStream,
) -> Result<(String, String, Option<String>, Option<String>, Vec<u8>), ()> {
    let mut reader = BufReader::new(stream);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).map_err(|_| ())? == 0 {
        return Err(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();

    let mut origin = None;
    let mut token = None;
    let mut content_len = 0usize;

    for _ in 0..64 {
        let mut line = String::new();
        if reader.read_line(&mut line).map_err(|_| ())? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "origin" {
                origin = Some(val.to_string());
            } else if key == "x-mplay-token" {
                token = Some(val.to_string());
            } else if key == "content-length" {
                content_len = val.parse::<usize>().unwrap_or(0);
            }
        }
    }

    if content_len > MAX_HTTP_BODY_BYTES {
        return Err(());
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).map_err(|_| ())?;
    }
    Ok((method, path, origin, token, body))
}

fn origin_allowed(origin: Option<&str>) -> bool {
    match origin {
        None | Some("") => true,
        Some(o) => o.starts_with("chrome-extension://") || o.starts_with("moz-extension://"),
    }
}

fn write_http_preflight(stream: &mut TcpStream, origin: Option<&str>) {
    let allow_origin = origin
        .filter(|o| origin_allowed(Some(o)))
        .unwrap_or("chrome-extension://*");
    let hdr = format!(
        "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {allow_origin}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, X-MPlay-Token\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(hdr.as_bytes());
}

fn write_http_json(stream: &mut TcpStream, status: &str, origin: Option<&str>, body: &str) {
    let allow_origin = origin.filter(|o| origin_allowed(Some(o))).unwrap_or("null");
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: {allow_origin}\r\nAccess-Control-Allow-Headers: Content-Type, X-MPlay-Token\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
}

/// Menjalankan mode Chrome Native Messaging Host (stdin/stdout 4-byte framing).
pub fn run_native_messaging_host(data_dir: &Path) -> anyhow::Result<()> {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();

    while let Some(raw_bytes) = decode_native_message(&mut stdin)? {
        let req = serde_json::from_slice::<BridgeRequest>(&raw_bytes);
        let resp = match req {
            Ok(parsed) if parsed.action == BridgeAction::Ping => BridgeResponse {
                ok: true,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                active_count: 0,
                message: "pong".into(),
                error: None,
            },
            Ok(parsed) => {
                let launch = LaunchRequest {
                    bridge_payload: Some(parsed),
                    ..Default::default()
                };
                if forward_or_spawn_mplay(data_dir, &launch) {
                    BridgeResponse {
                        ok: true,
                        app_version: env!("CARGO_PKG_VERSION").to_string(),
                        active_count: 1,
                        message: "dikirim ke MPlay".into(),
                        error: None,
                    }
                } else {
                    BridgeResponse {
                        ok: false,
                        app_version: env!("CARGO_PKG_VERSION").to_string(),
                        active_count: 0,
                        message: String::new(),
                        error: Some("gagal menghubungi atau menjalankan MPlay".into()),
                    }
                }
            }
            Err(err) => BridgeResponse {
                ok: false,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                active_count: 0,
                message: String::new(),
                error: Some(format!("permintaan tidak valid: {err}")),
            },
        };
        let out_bytes = serde_json::to_vec(&resp)?;
        encode_native_message(&mut stdout, &out_bytes)?;
    }
    Ok(())
}

fn forward_or_spawn_mplay(data_dir: &Path, req: &LaunchRequest) -> bool {
    let port_path = data_dir.join("mplay_instance.port");
    if win_single_instance::try_forward_once(&port_path, req) {
        return true;
    }
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--tab=downloader")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(DETACHED_NEW_GROUP_FLAGS);
    }
    if cmd.spawn().is_err() {
        return false;
    }
    for _ in 0..SPAWN_WAIT_STEPS {
        thread::sleep(Duration::from_millis(SPAWN_WAIT_MS));
        if win_single_instance::try_forward_once(&port_path, req) {
            return true;
        }
    }
    false
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::downloader::BridgeDownloadPayload;

    #[test]
    fn loopback_bridge_rejects_bad_token_and_forwards_valid_request() {
        let bridge = ChromeLoopbackBridge::start(0, "secret-token".into(), true).unwrap();
        let addr = format!("127.0.0.1:{}", bridge.port());

        let mut bad = TcpStream::connect(&addr).unwrap();
        let bad_req = "POST /api/bridge HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abcdef\r\nX-MPlay-Token: wrong\r\nContent-Length: 17\r\n\r\n{\"action\":\"ping\"}";
        bad.write_all(bad_req.as_bytes()).unwrap();
        let mut bad_resp = String::new();
        bad.read_to_string(&mut bad_resp).unwrap();
        assert!(bad_resp.contains("401 Unauthorized"));

        let body = serde_json::to_string(&BridgeRequest {
            action: BridgeAction::EnqueueDownload,
            payload: Some(BridgeDownloadPayload {
                url: "https://cdn.example.com/video.mp4".into(),
                title: "Video Uji".into(),
                auto_start: true,
                ..Default::default()
            }),
        })
        .unwrap();
        let mut good = TcpStream::connect(&addr).unwrap();
        let good_req = format!(
            "POST /api/bridge HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abcdef\r\nX-MPlay-Token: secret-token\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        good.write_all(good_req.as_bytes()).unwrap();
        let mut good_resp = String::new();
        good.read_to_string(&mut good_resp).unwrap();
        assert!(good_resp.contains("200 OK"));

        let items = bridge.drain_requests();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].action, BridgeAction::EnqueueDownload);
        assert!(bridge.last_seen_unix() > 0);
    }
}
