//! Sinkronisasi sumber M3U/XMLTV dan health check batch dengan batas konkurensi + pembatalan (Plan 11).

use std::{
    collections::VecDeque,
    fs,
    io::Cursor,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use reqwest::blocking::Client;

use crate::domain::stream::{
    Channel, StreamError, StreamKind, StreamStatus,
    epg::{EpgGuide, parse_xmltv},
    m3u::{M3uParseReport, parse_m3u},
};

use super::http::{DEFAULT_USER_AGENT, HttpClient};

pub const DEFAULT_HEALTH_CONCURRENCY: usize = 6;
const HEALTH_TIMEOUT_SECS: u64 = 5;

pub fn fetch_and_parse_m3u(
    client: &HttpClient,
    url_or_path: &str,
    default_kind: Option<StreamKind>,
    user_agent: Option<&str>,
) -> Result<M3uParseReport, StreamError> {
    let text = if url_or_path.starts_with("http://") || url_or_path.starts_with("https://") {
        client.fetch_playlist_text(url_or_path, user_agent, &[])?
    } else {
        let path = Path::new(url_or_path);
        fs::read_to_string(path).map_err(|err| StreamError::Http(err.to_string()))?
    };
    parse_m3u(&text, default_kind)
}

pub fn fetch_and_parse_epg(
    client: &HttpClient,
    url_or_path: &str,
    user_agent: Option<&str>,
) -> Result<EpgGuide, StreamError> {
    let bytes = if url_or_path.starts_with("http://") || url_or_path.starts_with("https://") {
        client.fetch_epg_bytes(url_or_path, user_agent, &[])?
    } else {
        let path = Path::new(url_or_path);
        fs::read(path).map_err(|err| StreamError::Http(err.to_string()))?
    };
    parse_xmltv(Cursor::new(bytes))
}

/// Memeriksa status aktif/offline sekumpulan channel secara paralel dengan batas konkurensi
/// dan dukungan pembatalan instan via `AtomicBool`.
pub fn check_channels_batch(
    channels: &[Channel],
    max_concurrency: usize,
    cancel: Arc<AtomicBool>,
) -> Vec<(i64, StreamStatus)> {
    let (tx, rx) = mpsc::channel();
    check_channels_streaming(channels, max_concurrency, cancel, &tx);
    drop(tx);
    rx.into_iter().collect()
}

/// Memeriksa status saluran paralel sambil mengirim hasil `(id, StreamStatus)` satu per satu
/// ke `tx` segera setelah setiap saluran selesai diperiksa.
pub fn check_channels_streaming(
    channels: &[Channel],
    max_concurrency: usize,
    cancel: Arc<AtomicBool>,
    tx: &mpsc::Sender<(i64, StreamStatus)>,
) {
    let Ok(client) = Client::builder()
        .connect_timeout(Duration::from_secs(HEALTH_TIMEOUT_SECS))
        .timeout(Duration::from_secs(HEALTH_TIMEOUT_SECS))
        .user_agent(DEFAULT_USER_AGENT)
        .build()
    else {
        return;
    };

    let workers = max_concurrency.clamp(1, 8);
    let jobs: VecDeque<(i64, String)> = channels
        .iter()
        .map(|c| (c.id, c.stream_url.clone()))
        .collect();
    let queue = Arc::new(Mutex::new(jobs));

    thread::scope(|scope| {
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let cancel_flag = Arc::clone(&cancel);
            let cli = client.clone();
            let sender = tx.clone();
            scope.spawn(move || {
                loop {
                    if cancel_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    let next = q.lock().ok().and_then(|mut g| g.pop_front());
                    let Some((id, url)) = next else {
                        break;
                    };
                    let status = probe_stream_status(&cli, &url);
                    if sender.send((id, status)).is_err() {
                        break;
                    }
                }
            });
        }
    });
}

fn probe_stream_status(client: &Client, url: &str) -> StreamStatus {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return StreamStatus::Unknown;
    }
    match client.head(url).send() {
        Ok(resp) if resp.status().is_success() || resp.status().is_redirection() => {
            StreamStatus::Live
        }
        Ok(resp) if matches!(resp.status().as_u16(), 400 | 403 | 405 | 501) => {
            // Banyak server IPTV/HLS/Icecast menolak HEAD; cukup baca header GET dengan Range ringan.
            match client
                .get(url)
                .header(reqwest::header::RANGE, "bytes=0-1023")
                .send()
            {
                Ok(g) if g.status().is_success() || g.status().is_redirection() => {
                    StreamStatus::Live
                }
                Ok(_) => StreamStatus::Offline,
                Err(_) => StreamStatus::Error,
            }
        }
        Ok(_) => StreamStatus::Offline,
        Err(_) => StreamStatus::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::stream::reconnect::{ReconnectDecision, ReconnectPolicy};
    use std::time::Instant;

    fn sample_channel(id: i64, kind: StreamKind, url: &str) -> Channel {
        Channel {
            id,
            source_id: None,
            kind,
            name: format!("test-{id}"),
            tvg_id: None,
            tvg_name: None,
            group_title: "Uji".into(),
            country: None,
            logo_url: None,
            stream_url: url.into(),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        }
    }

    #[test]
    fn batch_check_respects_cancel_and_reconnect_stops_on_stop() {
        let cancel = Arc::new(AtomicBool::new(true));
        let channels = vec![sample_channel(
            1,
            StreamKind::Tv,
            "http://127.0.0.1:1/dead.m3u8",
        )];
        let results = check_channels_batch(&channels, 4, cancel);
        assert!(results.is_empty());

        let mut policy = ReconnectPolicy::default();
        assert!(matches!(
            policy.on_disconnect(),
            ReconnectDecision::RetryAfter(_)
        ));
        policy.cancel();
        assert_eq!(policy.on_disconnect(), ReconnectDecision::Cancelled);
    }

    #[test]
    fn streaming_probe_handles_get_fallback_and_emits_incrementally() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            for _ in 0..3 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 512];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req.starts_with("HEAD /fallback") {
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n"
                    } else if req.starts_with("GET /fallback") || req.starts_with("HEAD /ok") {
                        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"
                    } else {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"
                    };
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let channels = vec![
            sample_channel(1, StreamKind::Tv, &format!("http://{addr}/ok.m3u8")),
            sample_channel(2, StreamKind::Tv, &format!("http://{addr}/fallback.m3u8")),
        ];
        let (tx, rx) = mpsc::channel();
        check_channels_streaming(&channels, 2, Arc::new(AtomicBool::new(false)), &tx);
        drop(tx);
        let got: Vec<(i64, StreamStatus)> = rx.into_iter().collect();
        let _ = srv.join();

        assert_eq!(got.len(), 2);
        assert!(got.contains(&(1, StreamStatus::Live)));
        assert!(got.contains(&(2, StreamStatus::Live)));
    }

    #[test]
    #[ignore = "membutuhkan koneksi internet untuk menguji HLS & Icecast live"]
    fn live_smoke_hls_icecast_and_dead_url() {
        let start = Instant::now();
        let channels = vec![
            sample_channel(
                1,
                StreamKind::Tv,
                "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
            ),
            sample_channel(
                2,
                StreamKind::Radio,
                "https://ice1.somafm.com/groovesalad-128-mp3",
            ),
            sample_channel(3, StreamKind::Tv, "http://127.0.0.1:1/dead.m3u8"),
        ];

        let cancel = Arc::new(AtomicBool::new(false));
        let results = check_channels_batch(&channels, 3, cancel);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(12),
            "terlalu lama: {elapsed:?}"
        );
        assert_eq!(results.len(), 3);

        let by_id = |target: i64| {
            results
                .iter()
                .find(|(id, _)| *id == target)
                .map(|(_, s)| *s)
        };
        let hls = by_id(1).unwrap();
        let radio = by_id(2).unwrap();
        let dead = by_id(3).unwrap();

        assert_eq!(hls, StreamStatus::Live, "HLS harus Live, dapat {hls:?}");
        assert_eq!(
            radio,
            StreamStatus::Live,
            "Icecast harus Live, dapat {radio:?}"
        );
        assert!(
            matches!(dead, StreamStatus::Error | StreamStatus::Offline),
            "URL mati harus Error/Offline, dapat {dead:?}"
        );

        let client = HttpClient::new().unwrap();
        let hls_text = client
            .fetch_playlist_text(
                "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8",
                None,
                &[],
            )
            .unwrap();
        assert!(hls_text.starts_with("#EXTM3U"));
    }

    #[test]
    #[ignore = "menguji berkas lokal di m3u_samples/"]
    fn local_m3u_samples_parse_filter_and_sync_sqlite() {
        use crate::domain::stream::filter::{
            ChannelFilter, collect_groups, filter_channel_indices,
        };
        use crate::infra::storage::{Database, stream_repo::NewStreamSource};

        let samples = ["m3u_samples/dhanytv.m3u", "m3u_samples/playlist.m3u8"];
        let client = HttpClient::new().unwrap();
        let db = Database::open_in_memory().unwrap();

        for path in samples {
            let t0 = Instant::now();
            let report = fetch_and_parse_m3u(&client, path, None, None).unwrap();
            let parse_ms = t0.elapsed().as_millis();

            let t1 = Instant::now();
            let groups = collect_groups(&report.channels);
            let idx = filter_channel_indices(
                &report.channels,
                &ChannelFilter {
                    query: "tv".into(),
                    ..ChannelFilter::default()
                },
            );
            let filter_ms = t1.elapsed().as_millis();

            let t2 = Instant::now();
            let src = db
                .upsert_stream_source(&NewStreamSource {
                    name: path,
                    source_type: "m3u",
                    url_or_path: path,
                    user_agent: None,
                    auto_refresh: false,
                })
                .unwrap();
            let synced = db
                .sync_channels_for_source(src.id, &report.channels)
                .unwrap();
            let sync_ms = t2.elapsed().as_millis();

            let tv_count = report
                .channels
                .iter()
                .filter(|c| c.kind == StreamKind::Tv)
                .count();
            let radio_count = report.channels.len() - tv_count;

            assert!(!report.channels.is_empty(), "{path} tidak boleh kosong");
            assert_eq!(synced, report.channels.len());
            eprintln!(
                "[OK] {path}: total={} (tv={tv_count}, radio={radio_count}) skipped_invalid={} skipped_dup={} groups={} match_tv={} parse={parse_ms}ms filter={filter_ms}ms sync={sync_ms}ms",
                report.channels.len(),
                report.skipped_invalid_urls,
                report.skipped_duplicates,
                groups.len(),
                idx.len()
            );
        }
    }

    #[test]
    fn deque_pops_channels_from_top_to_bottom() {
        let mut queue: VecDeque<i64> = [10, 20, 30, 40].into_iter().collect();
        let mut popped = Vec::new();
        while let Some(id) = queue.pop_front() {
            popped.push(id);
        }
        assert_eq!(popped, vec![10, 20, 30, 40]);
    }
}
