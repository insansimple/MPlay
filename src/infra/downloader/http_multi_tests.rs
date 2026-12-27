use std::net::TcpListener;

use crate::domain::downloader::{DownloadEngineKind, DownloadStatus};

use super::*;

#[test]
fn downloads_multi_segment_with_pause_and_resume_preserving_bytes() {
    let payload: Vec<u8> = (0..1_200_000usize).map(|i| (i % 251) as u8).collect();
    let data = Arc::new(payload.clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop_srv = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop_srv);
    let data_c = Arc::clone(&data);
    let throttle_mock = Arc::new(AtomicBool::new(true));
    let throttle_c = Arc::clone(&throttle_mock);
    let srv = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !stop_c.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let d = Arc::clone(&data_c);
                    let t = Arc::clone(&throttle_c);
                    thread::spawn(move || handle_mock_http(&mut s, &d, &t));
                }
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
    });

    let dir = std::env::temp_dir().join(format!("mplay_http_dl_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut task = DownloadTask {
        id: 1,
        url: format!("http://127.0.0.1:{port}/test_asset.bin"),
        title: "test_asset.bin".into(),
        filename: "test_asset.bin".into(),
        target_dir: dir.clone(),
        category: DownloadCategory::Other,
        engine_kind: DownloadEngineKind::HttpMulti,
        status: DownloadStatus::Downloading,
        total_bytes: 0,
        downloaded_bytes: 0,
        speed_bps: 0,
        eta_secs: 0,
        active_connections: 0,
        supports_range: false,
        etag: None,
        referer: None,
        user_agent: None,
        custom_headers_json: None,
        quality_preset: None,
        error_message: None,
        created_at: 1,
        completed_at: None,
        segments: Vec::new(),
    };

    let cancel_first = Arc::new(AtomicBool::new(false));
    let cancel_c = Arc::clone(&cancel_first);
    let mut paused_snap: Option<DownloadProgressUpdate> = None;
    let first_res = execute_http_download(&task, 4, 0, cancel_first, |upd| {
        paused_snap = Some(upd.clone());
        if upd.downloaded_bytes >= 200_000 {
            cancel_c.store(true, Ordering::Relaxed);
        }
    });
    assert!(matches!(first_res, Err(DownloadError::Interrupted)));
    let snap = paused_snap.unwrap();
    task.total_bytes = snap.total_bytes;
    task.downloaded_bytes = snap.downloaded_bytes;
    task.supports_range = snap.supports_range;
    task.etag = snap.etag;
    task.segments = snap.segments;

    throttle_mock.store(false, Ordering::Relaxed);
    let out_path =
        execute_http_download(&task, 4, 0, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    let disk_bytes = fs::read(&out_path).unwrap();
    assert_eq!(disk_bytes, payload);

    stop_srv.store(true, Ordering::Relaxed);
    let _ = srv.join();
    let _ = fs::remove_dir_all(&dir);
}

fn handle_mock_http(stream: &mut std::net::TcpStream, data: &[u8], throttle: &AtomicBool) {
    let mut req_buf = [0u8; 4096];
    let n = stream.read(&mut req_buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&req_buf[..n]);
    let is_head = req.starts_with("HEAD ");
    let range_line = req
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string());

    if let Some(rv) = range_line
        && let Some(spec) = rv.strip_prefix("bytes=")
        && let Some((s_str, e_str)) = spec.split_once('-')
    {
        let s: usize = s_str.trim().parse().unwrap_or(0);
        let e: usize = e_str.trim().parse().unwrap_or(data.len().saturating_sub(1));
        let end = e.min(data.len().saturating_sub(1));
        let slice = &data[s..=end];
        let hdr = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {s}-{end}/{}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
            slice.len(),
            data.len()
        );
        let _ = stream.write_all(hdr.as_bytes());
        if !is_head {
            if throttle.load(Ordering::Relaxed) {
                for chunk in slice.chunks(32 * 1024) {
                    if stream.write_all(chunk).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(30));
                }
            } else {
                let _ = stream.write_all(slice);
            }
        }
        return;
    }

    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
        data.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    if !is_head {
        let _ = stream.write_all(data);
    }
}

#[test]
fn retries_transient_503_and_partial_drop_automatically() {
    use std::sync::atomic::AtomicUsize;

    let payload: Vec<u8> = (0..700_000usize).map(|i| (i % 199) as u8).collect();
    let data = Arc::new(payload.clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop_srv = Arc::new(AtomicBool::new(false));
    let get_hits = Arc::new(AtomicUsize::new(0));
    let stop_c = Arc::clone(&stop_srv);
    let data_c = Arc::clone(&data);
    let hits_c = Arc::clone(&get_hits);

    let srv = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !stop_c.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let d = Arc::clone(&data_c);
                    let h = Arc::clone(&hits_c);
                    thread::spawn(move || handle_flaky_http(&mut s, &d, &h));
                }
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
    });

    let dir = std::env::temp_dir().join(format!("mplay_http_retry_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let task = DownloadTask {
        id: 2,
        url: format!("http://127.0.0.1:{port}/flaky.bin"),
        title: "flaky.bin".into(),
        filename: "flaky.bin".into(),
        target_dir: dir.clone(),
        category: DownloadCategory::Other,
        engine_kind: DownloadEngineKind::HttpMulti,
        status: DownloadStatus::Downloading,
        total_bytes: 0,
        downloaded_bytes: 0,
        speed_bps: 0,
        eta_secs: 0,
        active_connections: 0,
        supports_range: false,
        etag: None,
        referer: None,
        user_agent: None,
        custom_headers_json: None,
        quality_preset: None,
        error_message: None,
        created_at: 1,
        completed_at: None,
        segments: Vec::new(),
    };

    let out = execute_http_download(&task, 2, 0, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
    assert_eq!(fs::read(&out).unwrap(), payload);
    assert!(get_hits.load(Ordering::Relaxed) >= 2);

    stop_srv.store(true, Ordering::Relaxed);
    let _ = srv.join();
    let _ = fs::remove_dir_all(&dir);
}

fn handle_flaky_http(
    stream: &mut std::net::TcpStream,
    data: &[u8],
    hits: &std::sync::atomic::AtomicUsize,
) {
    let mut req_buf = [0u8; 4096];
    let n = stream.read(&mut req_buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&req_buf[..n]);
    if req.starts_with("HEAD ") {
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            data.len()
        );
        let _ = stream.write_all(hdr.as_bytes());
        return;
    }
    let hit = hits.fetch_add(1, Ordering::Relaxed);
    if hit == 0 {
        let _ = stream.write_all(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    if let Some(rv) = req
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        && let Some(spec) = rv.strip_prefix("bytes=")
        && let Some((s_str, e_str)) = spec.split_once('-')
    {
        let s: usize = s_str.trim().parse().unwrap_or(0);
        let e: usize = e_str
            .trim()
            .parse()
            .unwrap_or(data.len().saturating_sub(1))
            .min(data.len().saturating_sub(1));
        let slice = &data[s..=e];
        let hdr = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {s}-{e}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            slice.len(),
            data.len()
        );
        let _ = stream.write_all(hdr.as_bytes());
        let send_slice = if hit == 1 && slice.len() > 64_000 {
            &slice[..32_000]
        } else {
            slice
        };
        let _ = stream.write_all(send_slice);
    }
}
