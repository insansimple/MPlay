//! Pengunduh HTTP/HTTPS multi-segmen paralel dengan `Range`, resume `.mpart`, dan batas kecepatan.

use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use reqwest::{blocking::Client, header::RANGE};

use crate::domain::downloader::{
    DownloadCategory, DownloadError, DownloadSegment, DownloadTask, MIN_CHUNK_SIZE, merge_progress,
    plan_segments,
};

use super::{
    DownloadProgressUpdate,
    http_stream::{
        PROGRESS_EMIT_MS, ProbeInfo, STREAM_CHUNK_BYTES, build_client, finalize_part_file,
        prepare_http_paths, prepare_part_file, probe_url, run_single_stream, sleep_retry_backoff,
        throttle_if_needed,
    },
};

const MAX_SEGMENT_RETRIES: usize = 4;

enum SegMsg {
    Delta(u8, u64),
    Done(u8),
    Error(String),
}

pub fn execute_http_download(
    task: &DownloadTask,
    max_segments: u8,
    speed_limit_kbps: u32,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(DownloadProgressUpdate),
) -> Result<PathBuf, DownloadError> {
    fs::create_dir_all(&task.target_dir)
        .map_err(|e| DownloadError::Io(format!("gagal membuat folder target: {e}")))?;

    let client = build_client(task)?;
    let probe = probe_url(&client, &task.url)?;
    let (final_path, part_path, final_filename, resolved_cat) = prepare_http_paths(task, &probe);

    let mut segments = init_segments(task, &probe, &part_path, max_segments);
    let initial_done = if segments.is_empty() {
        task.downloaded_bytes
    } else {
        merge_progress(&segments, probe.total_bytes).0
    };
    on_progress(DownloadProgressUpdate {
        task_id: task.id,
        total_bytes: probe.total_bytes,
        downloaded_bytes: initial_done,
        speed_bps: 0,
        active_connections: segments.len().min(usize::from(u8::MAX)) as u8,
        supports_range: probe.supports_range,
        etag: probe.etag.clone(),
        resolved_filename: Some(final_filename.clone()),
        resolved_category: Some(resolved_cat),
        segments: segments.clone(),
        progress_ratio: None,
    });
    if segments.len() > 1 && probe.total_bytes > 0 {
        match run_multi_segment(
            &client,
            task,
            &probe,
            &part_path,
            &final_filename,
            resolved_cat,
            &mut segments,
            speed_limit_kbps,
            Arc::clone(&cancel),
            &mut on_progress,
        ) {
            Ok(()) => {}
            Err(DownloadError::Network(err))
                if !cancel.load(Ordering::Relaxed)
                    && (err.contains("HTTP 403")
                        || err.contains("HTTP 429")
                        || err.contains("HTTP 503"))
                    && merge_progress(&segments, probe.total_bytes).0 == 0 =>
            {
                let _ = fs::remove_file(&part_path);
                run_single_stream(
                    &client,
                    task,
                    &probe,
                    &part_path,
                    &final_filename,
                    resolved_cat,
                    speed_limit_kbps,
                    &cancel,
                    &mut on_progress,
                )?;
            }
            Err(err) => return Err(err),
        }
    } else {
        run_single_stream(
            &client,
            task,
            &probe,
            &part_path,
            &final_filename,
            resolved_cat,
            speed_limit_kbps,
            &cancel,
            &mut on_progress,
        )?;
    }

    finalize_part_file(&part_path, &final_path)?;
    Ok(final_path)
}

fn init_segments(
    task: &DownloadTask,
    probe: &ProbeInfo,
    part_path: &Path,
    max_segments: u8,
) -> Vec<DownloadSegment> {
    let etag_changed = task
        .etag
        .as_deref()
        .is_some_and(|prev| probe.etag.as_deref().is_some_and(|cur| cur != prev));
    if !etag_changed
        && probe.supports_range
        && probe.total_bytes > 0
        && !task.segments.is_empty()
        && part_path.is_file()
    {
        return task.segments.clone();
    }
    if part_path.exists() {
        let _ = fs::remove_file(part_path);
    }
    if probe.supports_range && probe.total_bytes > 0 {
        plan_segments(probe.total_bytes, max_segments, MIN_CHUNK_SIZE)
    } else {
        Vec::new()
    }
}

#[allow(clippy::too_many_arguments)]
fn run_multi_segment(
    client: &Client,
    task: &DownloadTask,
    probe: &ProbeInfo,
    part_path: &Path,
    final_filename: &str,
    resolved_cat: DownloadCategory,
    segments: &mut [DownloadSegment],
    speed_limit_kbps: u32,
    cancel: Arc<AtomicBool>,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<(), DownloadError> {
    prepare_part_file(part_path, probe.total_bytes)?;
    let (tx, rx) = mpsc::channel::<SegMsg>();
    let budget = Arc::new(AtomicU64::new(0));
    let active_workers = Arc::new(AtomicU64::new(0));
    let handles = spawn_segment_workers(
        client,
        &task.url,
        part_path,
        segments,
        speed_limit_kbps,
        &budget,
        &cancel,
        &active_workers,
        tx,
    );

    let pending_left = segments.iter().filter(|s| !s.done).count();
    let (first_err, speed_bps) = collect_segment_loop(
        &rx,
        pending_left,
        segments,
        speed_limit_kbps,
        &budget,
        &cancel,
        &active_workers,
        task.id,
        probe,
        final_filename,
        resolved_cat,
        on_progress,
    );

    for h in handles {
        let _ = h.join();
    }
    let interrupted = cancel.load(Ordering::Relaxed);
    let done_bytes = if first_err.is_some() || interrupted {
        merge_progress(segments, probe.total_bytes).0
    } else {
        probe.total_bytes
    };
    on_progress(DownloadProgressUpdate {
        task_id: task.id,
        total_bytes: probe.total_bytes,
        downloaded_bytes: done_bytes,
        speed_bps: if first_err.is_some() || interrupted {
            0
        } else {
            speed_bps
        },
        active_connections: 0,
        supports_range: true,
        etag: probe.etag.clone(),
        resolved_filename: Some(final_filename.to_string()),
        resolved_category: Some(resolved_cat),
        segments: segments.to_vec(),
        progress_ratio: None,
    });
    if let Some(err) = first_err {
        return Err(DownloadError::Network(err));
    }
    if interrupted {
        return Err(DownloadError::Interrupted);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn spawn_segment_workers(
    client: &Client,
    url: &str,
    part_path: &Path,
    segments: &[DownloadSegment],
    speed_limit_kbps: u32,
    budget: &Arc<AtomicU64>,
    cancel: &Arc<AtomicBool>,
    active_workers: &Arc<AtomicU64>,
    tx: mpsc::Sender<SegMsg>,
) -> Vec<thread::JoinHandle<()>> {
    let mut handles = Vec::new();
    for seg in segments.iter().filter(|s| !s.done) {
        let seg_c = seg.clone();
        let c = client.clone();
        let u = url.to_string();
        let pp = part_path.to_path_buf();
        let tx_c = tx.clone();
        let cancel_c = Arc::clone(cancel);
        let active_c = Arc::clone(active_workers);
        let budget_c = Arc::clone(budget);
        active_c.fetch_add(1, Ordering::Relaxed);
        handles.push(thread::spawn(move || {
            let res = download_segment_worker(
                &c,
                &u,
                &pp,
                &seg_c,
                speed_limit_kbps,
                &budget_c,
                &cancel_c,
                &tx_c,
            );
            active_c.fetch_sub(1, Ordering::Relaxed);
            match res {
                Ok(()) => {
                    let _ = tx_c.send(SegMsg::Done(seg_c.index));
                }
                Err(DownloadError::Interrupted) => {}
                Err(e) => {
                    let _ = tx_c.send(SegMsg::Error(e.to_string()));
                }
            }
        }));
    }
    handles
}

#[allow(clippy::too_many_arguments)]
fn collect_segment_loop(
    rx: &mpsc::Receiver<SegMsg>,
    pending_left: usize,
    segments: &mut [DownloadSegment],
    speed_limit_kbps: u32,
    budget: &AtomicU64,
    cancel: &AtomicBool,
    active_workers: &AtomicU64,
    task_id: i64,
    probe: &ProbeInfo,
    final_filename: &str,
    resolved_cat: DownloadCategory,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> (Option<String>, u64) {
    let mut finished = 0usize;
    let mut first_err: Option<String> = None;
    let mut last_emit = Instant::now();
    let mut win_start = Instant::now();
    let mut win_bytes = 0u64;
    let mut speed_bps = 0u64;
    let bytes_per_sec = u64::from(speed_limit_kbps) * 1024;
    let mut last_refill = Instant::now();

    while finished < pending_left && !cancel.load(Ordering::Relaxed) {
        if bytes_per_sec > 0 && last_refill.elapsed() >= Duration::from_millis(50) {
            budget.store(
                (bytes_per_sec / 20).max(STREAM_CHUNK_BYTES as u64),
                Ordering::Relaxed,
            );
            last_refill = Instant::now();
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(SegMsg::Delta(idx, n)) => {
                win_bytes = win_bytes.saturating_add(n);
                if let Some(s) = segments.iter_mut().find(|s| s.index == idx) {
                    s.downloaded_bytes = s.downloaded_bytes.saturating_add(n).min(s.total_len());
                }
            }
            Ok(SegMsg::Done(idx)) => {
                finished += 1;
                if let Some(s) = segments.iter_mut().find(|s| s.index == idx) {
                    s.downloaded_bytes = s.total_len();
                    s.done = true;
                }
            }
            Ok(SegMsg::Error(err)) => {
                if first_err.is_none() {
                    first_err = Some(err);
                }
                cancel.store(true, Ordering::Relaxed);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if last_emit.elapsed() >= Duration::from_millis(PROGRESS_EMIT_MS) {
            let ms = win_start.elapsed().as_millis().max(1) as u64;
            speed_bps = win_bytes.saturating_mul(1000) / ms;
            if ms >= 1000 {
                win_bytes = 0;
                win_start = Instant::now();
            }
            let (done_bytes, _) = merge_progress(segments, probe.total_bytes);
            on_progress(DownloadProgressUpdate {
                task_id,
                total_bytes: probe.total_bytes,
                downloaded_bytes: done_bytes,
                speed_bps,
                active_connections: active_workers.load(Ordering::Relaxed) as u8,
                supports_range: true,
                etag: probe.etag.clone(),
                resolved_filename: Some(final_filename.to_string()),
                resolved_category: Some(resolved_cat),
                segments: segments.to_vec(),
                progress_ratio: None,
            });
            last_emit = Instant::now();
        }
    }
    (first_err, speed_bps)
}

#[allow(clippy::too_many_arguments)]
fn download_segment_worker(
    client: &Client,
    url: &str,
    part_path: &Path,
    seg: &DownloadSegment,
    speed_limit_kbps: u32,
    budget: &AtomicU64,
    cancel: &AtomicBool,
    tx: &mpsc::Sender<SegMsg>,
) -> Result<(), DownloadError> {
    let mut local_done = seg.downloaded_bytes;
    let total_len = seg.total_len();
    for attempt in 0..=MAX_SEGMENT_RETRIES {
        if local_done >= total_len {
            return Ok(());
        }
        match download_segment_once(
            client,
            url,
            part_path,
            seg.index,
            seg.start_byte,
            seg.end_byte,
            &mut local_done,
            speed_limit_kbps,
            budget,
            cancel,
            tx,
        ) {
            Ok(()) => return Ok(()),
            Err(DownloadError::Interrupted) => return Err(DownloadError::Interrupted),
            Err(err) => {
                let is_hard_403 = err.to_string().contains("HTTP 403")
                    || err.to_string().contains("HTTP 401")
                    || err.to_string().contains("HTTP 404");
                if is_hard_403 || attempt >= MAX_SEGMENT_RETRIES {
                    return Err(err);
                }
                sleep_retry_backoff(attempt, cancel)?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn download_segment_once(
    client: &Client,
    url: &str,
    part_path: &Path,
    seg_index: u8,
    start_byte: u64,
    end_byte: u64,
    local_done: &mut u64,
    speed_limit_kbps: u32,
    budget: &AtomicU64,
    cancel: &AtomicBool,
    tx: &mpsc::Sender<SegMsg>,
) -> Result<(), DownloadError> {
    let start = start_byte.saturating_add(*local_done);
    if start > end_byte {
        return Ok(());
    }
    let mut resp = client
        .get(url)
        .header(RANGE, format!("bytes={start}-{end_byte}"))
        .send()
        .map_err(|e| DownloadError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(DownloadError::Network(format!(
            "HTTP {} saat mengunduh segmen {seg_index}",
            resp.status().as_u16()
        )));
    }
    let mut file = OpenOptions::new()
        .write(true)
        .open(part_path)
        .map_err(|e| DownloadError::Io(e.to_string()))?;
    file.seek(SeekFrom::Start(start))
        .map_err(|e| DownloadError::Io(e.to_string()))?;

    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    let mut remaining = end_byte - start + 1;
    while remaining > 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Interrupted);
        }
        throttle_if_needed(speed_limit_kbps, budget, cancel)?;
        let cap = (remaining as usize).min(buf.len());
        let n = resp
            .read(&mut buf[..cap])
            .map_err(|e| DownloadError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| DownloadError::Io(e.to_string()))?;
        *local_done = local_done.saturating_add(n as u64);
        remaining = remaining.saturating_sub(n as u64);
        let _ = tx.send(SegMsg::Delta(seg_index, n as u64));
    }
    file.flush().map_err(|e| DownloadError::Io(e.to_string()))?;
    if remaining > 0 {
        return Err(DownloadError::Network(format!(
            "koneksi terputus pada segmen {seg_index}"
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "http_multi_tests.rs"]
mod tests;
