//! Pengunduh media web & stream adaptif (.m3u8/.mpd/situs video) via `yt-dlp` dan fallback `ffmpeg`.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    domain::{
        convert::ConflictPolicy,
        downloader::{DownloadCategory, DownloadError, DownloadTask, resolve_unique_output_path},
        youtube::{
            parse_ytdlp_destination_line, parse_ytdlp_progress_line, sanitize_download_filename,
        },
    },
    infra::{
        ffmpeg::locate_ffmpeg_paths,
        youtube::ytdlp::{build_base_command, locate_ytdlp_binary},
    },
};

use super::DownloadProgressUpdate;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Mengunduh media/stream web memakai `yt-dlp` atau langsung `ffmpeg` untuk `.m3u8`/`.mpd`.
pub fn download_web_media(
    task: &DownloadTask,
    custom_ffmpeg_dir: Option<&Path>,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(DownloadProgressUpdate),
) -> Result<PathBuf, DownloadError> {
    fs::create_dir_all(&task.target_dir)
        .map_err(|e| DownloadError::Io(format!("gagal membuat folder target: {e}")))?;

    if let Some(bin) = locate_ytdlp_binary() {
        return run_ytdlp_download(&bin, task, custom_ffmpeg_dir, cancel, &mut on_progress);
    }

    let lower = task.url.to_ascii_lowercase();
    let clean = lower.split(['?', '#']).next().unwrap_or(&lower);
    if clean.ends_with(".m3u8") || clean.ends_with(".mpd") {
        return run_ffmpeg_stream_fallback(task, custom_ffmpeg_dir, cancel, &mut on_progress);
    }

    Err(DownloadError::EngineMissing(
        "yt-dlp belum terpasang (buka Unduh / Kelola Engine untuk memasang yt-dlp)".into(),
    ))
}

fn run_ytdlp_download(
    bin: &Path,
    task: &DownloadTask,
    custom_ffmpeg_dir: Option<&Path>,
    cancel: Arc<AtomicBool>,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<PathBuf, DownloadError> {
    let base_name = if !task.title.trim().is_empty() {
        sanitize_download_filename(&task.title)
    } else {
        sanitize_download_filename(
            Path::new(&task.filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("video"),
        )
    };
    let mut cmd = build_ytdlp_download_cmd(bin, task, &base_name, custom_ffmpeg_dir);
    let mut child = cmd
        .spawn()
        .map_err(|e| DownloadError::Network(format!("gagal menjalankan yt-dlp: {e}")))?;

    let last_dest = stream_ytdlp_progress(&mut child, task, &cancel, on_progress)?;
    let status = child
        .wait()
        .map_err(|e| DownloadError::Network(e.to_string()))?;
    if !status.success() {
        let mut err = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut stderr, &mut err);
        }
        return Err(DownloadError::Network(if err.trim().is_empty() {
            "proses yt-dlp gagal".into()
        } else {
            err.trim().to_string()
        }));
    }

    let final_path = resolve_ytdlp_output(last_dest, &task.target_dir, &base_name);
    let final_len = fs::metadata(&final_path)
        .map(|m| m.len())
        .unwrap_or(task.total_bytes);
    on_progress(DownloadProgressUpdate {
        task_id: task.id,
        total_bytes: final_len,
        downloaded_bytes: final_len,
        speed_bps: 0,
        active_connections: 0,
        supports_range: false,
        etag: None,
        resolved_filename: final_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string),
        resolved_category: Some(DownloadCategory::Video),
        segments: Vec::new(),
        progress_ratio: Some(1.0),
    });
    Ok(final_path)
}

fn build_ytdlp_download_cmd(
    bin: &Path,
    task: &DownloadTask,
    base_name: &str,
    custom_ffmpeg_dir: Option<&Path>,
) -> Command {
    let template = task.target_dir.join(format!("{base_name}.%(ext)s"));
    let mut cmd = build_base_command(bin);
    cmd.args([
        "--newline",
        "--no-mtime",
        "--no-playlist",
        "--no-warnings",
        "--progress",
        "--continue",
        "--retries",
        "15",
        "--fragment-retries",
        "15",
        "--retry-sleep",
        "exp=1:10",
        "--socket-timeout",
        "20",
        "--merge-output-format",
        "mp4",
    ]);
    cmd.args(["-f", ytdlp_selector(task.quality_preset.as_deref())]);
    if let Some(ref ref_url) = task.referer
        && !ref_url.trim().is_empty()
    {
        cmd.arg("--referer").arg(ref_url.trim());
    }
    if let Some(ref ua) = task.user_agent
        && !ua.trim().is_empty()
    {
        cmd.arg("--user-agent").arg(ua.trim());
    }
    if let Some(ref json) = task.custom_headers_json
        && let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
    {
        for (k, v) in map {
            if let Some(val) = v.as_str()
                && !val.trim().is_empty()
            {
                cmd.arg("--add-header").arg(format!("{k}: {}", val.trim()));
            }
        }
    }
    if let Ok(ff) = locate_ffmpeg_paths(custom_ffmpeg_dir)
        && let Some(dir) = ff.ffmpeg.parent()
    {
        cmd.arg("--ffmpeg-location").arg(dir);
    }
    cmd.arg("-o").arg(&template).arg(&task.url);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

fn stream_ytdlp_progress(
    child: &mut std::process::Child,
    task: &DownloadTask,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<Option<PathBuf>, DownloadError> {
    let mut last_dest: Option<PathBuf> = None;
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(DownloadError::Interrupted);
            }
            if let Some(dest) = parse_ytdlp_destination_line(&line) {
                last_dest = Some(PathBuf::from(dest));
            }
            if let Some(prog) = parse_ytdlp_progress_line(&line) {
                let ratio = prog.ratio.clamp(0.0, 1.0);
                let probed_total = parse_ytdlp_total_bytes(&line).unwrap_or(task.total_bytes);
                let dl_bytes = if probed_total > 0 {
                    ((probed_total as f64) * f64::from(ratio)) as u64
                } else {
                    0
                };
                on_progress(DownloadProgressUpdate {
                    task_id: task.id,
                    total_bytes: probed_total,
                    downloaded_bytes: dl_bytes,
                    speed_bps: prog
                        .speed_label
                        .as_deref()
                        .map(parse_speed_bps)
                        .unwrap_or(0),
                    active_connections: 1,
                    supports_range: false,
                    etag: None,
                    resolved_filename: last_dest
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .map(str::to_string),
                    resolved_category: Some(DownloadCategory::Video),
                    segments: Vec::new(),
                    progress_ratio: Some(ratio),
                });
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(DownloadError::Interrupted);
    }
    Ok(last_dest)
}

fn run_ffmpeg_stream_fallback(
    task: &DownloadTask,
    custom_ffmpeg_dir: Option<&Path>,
    cancel: Arc<AtomicBool>,
    on_progress: &mut impl FnMut(DownloadProgressUpdate),
) -> Result<PathBuf, DownloadError> {
    let ff = locate_ffmpeg_paths(custom_ffmpeg_dir)
        .map_err(|e| DownloadError::EngineMissing(e.to_string()))?;
    let name_base = Path::new(&task.filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("stream_mplay");
    let target = resolve_unique_output_path(
        &task.target_dir,
        &format!("{name_base}.mp4"),
        ConflictPolicy::AutoSuffix,
    )
    .unwrap_or_else(|| task.target_dir.join(format!("{name_base}.mp4")));

    let mut cmd = build_ffmpeg_fallback_cmd(&ff.ffmpeg, task, &target);
    let mut child = cmd
        .spawn()
        .map_err(|e| DownloadError::Network(format!("gagal menjalankan ffmpeg: {e}")))?;

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&target);
            return Err(DownloadError::Interrupted);
        }
        match child.try_wait() {
            Ok(Some(st)) => {
                if !st.success() {
                    let _ = fs::remove_file(&target);
                    return Err(DownloadError::Network(
                        "ffmpeg gagal merekam stream HLS/DASH".into(),
                    ));
                }
                break;
            }
            Ok(None) => {
                let sz = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
                on_progress(DownloadProgressUpdate {
                    task_id: task.id,
                    total_bytes: 0,
                    downloaded_bytes: sz,
                    speed_bps: 0,
                    active_connections: 1,
                    supports_range: false,
                    etag: None,
                    resolved_filename: target
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string),
                    resolved_category: Some(DownloadCategory::Video),
                    segments: Vec::new(),
                    progress_ratio: None,
                });
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            Err(e) => return Err(DownloadError::Network(e.to_string())),
        }
    }
    Ok(target)
}

fn build_ffmpeg_fallback_cmd(ffmpeg_bin: &Path, task: &DownloadTask, target: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if let Some(ref ua) = task.user_agent
        && !ua.trim().is_empty()
    {
        cmd.arg("-user_agent").arg(ua.trim());
    }
    if let Some(ref r) = task.referer
        && !r.trim().is_empty()
    {
        cmd.arg("-headers")
            .arg(format!("Referer: {}\r\n", r.trim()));
    }
    cmd.args([
        "-y",
        "-i",
        &task.url,
        "-c",
        "copy",
        "-bsf:a",
        "aac_adtstoasc",
    ])
    .arg(target)
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    cmd
}

fn ytdlp_selector(quality: Option<&str>) -> &'static str {
    let q = quality.unwrap_or("").trim().to_ascii_lowercase();
    if q.contains("audio") || q.contains("mp3") || q.contains("m4a") {
        "bestaudio/best"
    } else if q.contains("2160") || q.contains("4k") {
        "bestvideo[height<=2160]+bestaudio/best[height<=2160]/best"
    } else if q.contains("1080") {
        "bestvideo[height<=1080]+bestaudio/best[height<=1080]/best"
    } else if q.contains("720") {
        "bestvideo[height<=720]+bestaudio/best[height<=720]/best"
    } else if q.contains("480") {
        "bestvideo[height<=480]+bestaudio/best[height<=480]/best"
    } else if q.contains("360") {
        "bestvideo[height<=360]+bestaudio/best[height<=360]/best"
    } else {
        "bestvideo+bestaudio/best"
    }
}

fn parse_ytdlp_total_bytes(line: &str) -> Option<u64> {
    let (_, after_of) = line.split_once("% of ")?;
    let token = after_of
        .split_whitespace()
        .next()?
        .trim()
        .trim_start_matches('~');
    let parsed = parse_speed_bps(token);
    (parsed > 0).then_some(parsed)
}

fn parse_speed_bps(raw: &str) -> u64 {
    let clean = raw.trim().trim_end_matches("/s").trim();
    if clean.is_empty() || clean == "~" {
        return 0;
    }
    let idx = clean
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(clean.len());
    let num: f64 = clean[..idx].parse().unwrap_or(0.0);
    let unit = clean[idx..].trim().to_ascii_lowercase();
    let mult = if unit.starts_with("gi") || unit.starts_with('g') {
        1024.0 * 1024.0 * 1024.0
    } else if unit.starts_with("mi") || unit.starts_with('m') {
        1024.0 * 1024.0
    } else if unit.starts_with("ki") || unit.starts_with('k') {
        1024.0
    } else {
        1.0
    };
    (num * mult).max(0.0) as u64
}

fn resolve_ytdlp_output(last_dest: Option<PathBuf>, dir: &Path, stem: &str) -> PathBuf {
    if let Some(p) = last_dest {
        if p.is_file() {
            return p;
        }
        let mp4 = p.with_extension("mp4");
        if mp4.is_file() {
            return mp4;
        }
    }
    dir.join(format!("{stem}.mp4"))
}
