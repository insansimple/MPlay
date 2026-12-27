//! Helper client HTTP, probe `HEAD`/`Range`, stream tunggal, throttle, dan manajemen berkas `.mpart`.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use reqwest::{
    blocking::Client,
    header::{
        ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderMap,
        HeaderName, HeaderValue, ORIGIN, RANGE, REFERER,
    },
};

use crate::domain::{
    convert::ConflictPolicy,
    downloader::{
        DownloadCategory, DownloadError, DownloadTask, classify_category_by_ext,
        infer_filename_from_headers_or_url, parse_content_range_total, resolve_unique_output_path,
    },
};

use super::DownloadProgressUpdate;

pub(super) const CONNECT_TIMEOUT_SECS: u64 = 15;
const PROBE_TIMEOUT_SECS: u64 = 20;
const MAX_STREAM_RETRIES: usize = 4;
pub(super) const STREAM_CHUNK_BYTES: usize = 32 * 1024;
pub(super) const PROGRESS_EMIT_MS: u64 = 180;
const DEFAULT_DL_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub(super) struct ProbeInfo {
    pub total_bytes: u64,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub content_disposition: Option<String>,
}

pub(super) fn build_client(task: &DownloadTask) -> Result<Client, DownloadError> {
    let mut headers = HeaderMap::new();
    if let Some(ref ref_url) = task.referer
        && let Ok(val) = HeaderValue::from_str(ref_url.trim())
    {
        headers.insert(REFERER, val);
    }
    if let Some(ref json) = task.custom_headers_json
        && let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
    {
        for (k, v) in map {
            if let Some(vs) = v.as_str()
                && let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(vs),
                )
            {
                let target = if hn == ORIGIN { ORIGIN } else { hn };
                headers.insert(target, hv);
            }
        }
    }
    let ua = task
        .user_agent
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_DL_UA);

    Client::builder()
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(None)
        .tcp_keepalive(Some(Duration::from_secs(20)))
        .user_agent(ua)
        .default_headers(headers)
        .build()
        .map_err(|e| DownloadError::Network(e.to_string()))
}

pub(super) fn probe_url(client: &Client, url: &str) -> Result<ProbeInfo, DownloadError> {
    if let Ok(resp) = client
        .head(url)
        .timeout(Duration::from_secs(PROBE_TIMEOUT_SECS))
        .send()
        && resp.status().is_success()
    {
        let headers = resp.headers();
        let total = header_u64(headers, CONTENT_LENGTH).unwrap_or(0);
        let range_ok = headers
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("bytes"))
            && total > 0;
        return Ok(ProbeInfo {
            total_bytes: total,
            supports_range: range_ok,
            etag: header_str(headers, ETAG),
            content_disposition: header_str(headers, CONTENT_DISPOSITION),
        });
    }

    let resp = client
        .get(url)
        .timeout(Duration::from_secs(PROBE_TIMEOUT_SECS))
        .header(RANGE, "bytes=0-0")
        .send()
        .map_err(|e| DownloadError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(DownloadError::Network(format!(
            "server menolak permintaan (HTTP {})",
            resp.status().as_u16()
        )));
    }
    let headers = resp.headers();
    let status_partial = resp.status().as_u16() == 206;
    let total = headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total)
        .or_else(|| header_u64(headers, CONTENT_LENGTH))
        .unwrap_or(0);
    Ok(ProbeInfo {
        total_bytes: total,
        supports_range: status_partial && total > 0,
        etag: header_str(headers, ETAG),
        content_disposition: header_str(headers, CONTENT_DISPOSITION),
    })
}

pub(super) fn prepare_http_paths(
    task: &DownloadTask,
    probe: &ProbeInfo,
) -> (PathBuf, PathBuf, String, DownloadCategory) {
    let resolved_name = resolve_filename_for_task(task, probe);
    let resolved_cat = classify_category_by_ext(&resolved_name);
    let mut final_path = task.target_dir.join(&resolved_name);
    if task.downloaded_bytes == 0 {
        final_path = resolve_unique_output_path(
            &task.target_dir,
            &resolved_name,
            ConflictPolicy::AutoSuffix,
        )
        .unwrap_or(final_path);
    }
    let final_filename = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&resolved_name)
        .to_string();
    let part_path = task.target_dir.join(format!("{final_filename}.mpart"));
    (final_path, part_path, final_filename, resolved_cat)
}

fn resolve_filename_for_task(task: &DownloadTask, probe: &ProbeInfo) -> String {
    let cur = task.filename.trim();
    if !cur.is_empty() && cur != "unduhan_mplay" && cur.contains('.') {
        return cur.to_string();
    }
    infer_filename_from_headers_or_url(&task.url, probe.content_disposition.as_deref(), None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_single_stream(
    client: &Client,
    task: &DownloadTask,
    probe: &ProbeInfo,
    part_path: &Path,
    final_filename: &str,
    resolved_cat: DownloadCategory,
    speed_limit_kbps: u32,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<(), DownloadError> {
    let mut done = if probe.supports_range && part_path.is_file() {
        fs::metadata(part_path)
            .map(|m| m.len())
            .unwrap_or(0)
            .min(probe.total_bytes.saturating_sub(1))
    } else {
        0
    };
    let mut total = probe.total_bytes;

    for attempt in 0..=MAX_STREAM_RETRIES {
        match stream_once(
            client,
            task,
            probe,
            part_path,
            final_filename,
            resolved_cat,
            speed_limit_kbps,
            cancel,
            &mut done,
            &mut total,
            on_progress,
        ) {
            Ok(()) => {
                emit_single_progress(
                    on_progress,
                    task.id,
                    total.max(done),
                    done,
                    0,
                    0,
                    probe,
                    final_filename,
                    resolved_cat,
                );
                return Ok(());
            }
            Err(DownloadError::Interrupted) => return Err(DownloadError::Interrupted),
            Err(err) => {
                let can_retry = probe.supports_range && attempt < MAX_STREAM_RETRIES && done > 0;
                if !can_retry {
                    emit_single_progress(
                        on_progress,
                        task.id,
                        total.max(done),
                        done,
                        0,
                        0,
                        probe,
                        final_filename,
                        resolved_cat,
                    );
                    return Err(err);
                }
                sleep_retry_backoff(attempt, cancel)?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stream_once(
    client: &Client,
    task: &DownloadTask,
    probe: &ProbeInfo,
    part_path: &Path,
    final_filename: &str,
    resolved_cat: DownloadCategory,
    speed_limit_kbps: u32,
    cancel: &AtomicBool,
    done: &mut u64,
    total: &mut u64,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<(), DownloadError> {
    let mut req = client.get(&task.url);
    let resume_requested = probe.supports_range && *done > 0;
    if resume_requested {
        req = req.header(RANGE, format!("bytes={}-", *done));
    }
    let mut resp = req
        .send()
        .map_err(|e| DownloadError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(DownloadError::Network(format!(
            "server mengembalikan HTTP {}",
            resp.status().as_u16()
        )));
    }
    let is_partial = resp.status().as_u16() == 206;
    if !is_partial {
        *done = 0;
    }
    *total = (*total).max(header_u64(resp.headers(), CONTENT_LENGTH).unwrap_or(0) + *done);

    let mut file = if is_partial && resume_requested {
        OpenOptions::new().create(true).append(true).open(part_path)
    } else {
        File::create(part_path)
    }
    .map_err(|e| DownloadError::Io(e.to_string()))?;

    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    let mut last_emit = Instant::now();
    let mut win_start = Instant::now();
    let mut win_bytes = 0u64;
    let budget = AtomicU64::new(u64::from(speed_limit_kbps) * 1024);

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Interrupted);
        }
        throttle_if_needed(speed_limit_kbps, &budget, cancel)?;
        let n = resp
            .read(&mut buf)
            .map_err(|e| DownloadError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| DownloadError::Io(e.to_string()))?;
        *done = done.saturating_add(n as u64);
        win_bytes = win_bytes.saturating_add(n as u64);
        if speed_limit_kbps > 0 && win_start.elapsed() >= Duration::from_millis(50) {
            budget.store((u64::from(speed_limit_kbps) * 1024) / 20, Ordering::Relaxed);
        }
        if last_emit.elapsed() >= Duration::from_millis(PROGRESS_EMIT_MS) {
            let ms = win_start.elapsed().as_millis().max(1) as u64;
            let spd = win_bytes.saturating_mul(1000) / ms;
            if ms >= 1000 {
                win_bytes = 0;
                win_start = Instant::now();
            }
            emit_single_progress(
                on_progress,
                task.id,
                (*total).max(*done),
                *done,
                spd,
                1,
                probe,
                final_filename,
                resolved_cat,
            );
            last_emit = Instant::now();
        }
    }
    file.flush().map_err(|e| DownloadError::Io(e.to_string()))?;
    if *total > 0 && *done < *total {
        return Err(DownloadError::Network(
            "koneksi terputus sebelum berkas selesai".into(),
        ));
    }
    Ok(())
}

pub(super) fn sleep_retry_backoff(
    attempt: usize,
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    let wait_ms = (1000u64 << attempt.min(3)).min(8_000);
    let steps = wait_ms / 100;
    for _ in 0..steps {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Interrupted);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_single_progress(
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
    task_id: i64,
    total_bytes: u64,
    downloaded_bytes: u64,
    speed_bps: u64,
    active_connections: u8,
    probe: &ProbeInfo,
    final_filename: &str,
    resolved_cat: DownloadCategory,
) {
    on_progress(DownloadProgressUpdate {
        task_id,
        total_bytes,
        downloaded_bytes,
        speed_bps,
        active_connections,
        supports_range: false,
        etag: probe.etag.clone(),
        resolved_filename: Some(final_filename.to_string()),
        resolved_category: Some(resolved_cat),
        segments: Vec::new(),
        progress_ratio: None,
    });
}

pub(super) fn throttle_if_needed(
    speed_limit_kbps: u32,
    budget: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<(), DownloadError> {
    if speed_limit_kbps == 0 {
        return Ok(());
    }
    let chunk = STREAM_CHUNK_BYTES as u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Interrupted);
        }
        let cur = budget.load(Ordering::Relaxed);
        if cur >= chunk {
            let _ = budget.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_sub(chunk))
            });
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn prepare_part_file(part_path: &Path, total_bytes: u64) -> Result<(), DownloadError> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(part_path)
        .map_err(|e| DownloadError::Io(e.to_string()))?;
    if file
        .metadata()
        .map(|m| m.len() != total_bytes)
        .unwrap_or(true)
    {
        file.set_len(total_bytes)
            .map_err(|e| DownloadError::Io(e.to_string()))?;
    }
    Ok(())
}

pub(super) fn finalize_part_file(part_path: &Path, final_path: &Path) -> Result<(), DownloadError> {
    if final_path.exists() {
        let _ = fs::remove_file(final_path);
    }
    fs::rename(part_path, final_path)
        .map_err(|e| DownloadError::Io(format!("gagal menyelesaikan rename berkas: {e}")))
}

fn header_u64(headers: &HeaderMap, name: HeaderName) -> Option<u64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn header_str(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
