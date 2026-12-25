//! Runner unduhan video/audio YouTube via `yt-dlp` + `ffmpeg` dengan progres & pembatalan aman.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    domain::youtube::{
        YoutubeDownloadFormat, YoutubeDownloadProgress, YoutubeError, YoutubeQuality,
        parse_ytdlp_destination_line, parse_ytdlp_progress_line, sanitize_download_filename,
    },
    infra::ffmpeg::locate_ffmpeg_paths,
};

use super::ytdlp::{build_base_command, locate_ytdlp_binary};

pub struct YoutubeDownloadRequest {
    pub url: String,
    pub title: String,
    pub format: YoutubeDownloadFormat,
    pub quality: YoutubeQuality,
    pub output_dir: PathBuf,
    pub custom_ffmpeg_dir: Option<PathBuf>,
}

/// Mengunduh video atau audio YouTube ke `output_dir` dan melaporkan progres baris demi baris.
pub fn download_youtube_media(
    req: &YoutubeDownloadRequest,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(YoutubeDownloadProgress),
) -> Result<PathBuf, YoutubeError> {
    let bin = locate_ytdlp_binary().ok_or(YoutubeError::EngineMissing)?;
    fs::create_dir_all(&req.output_dir)
        .map_err(|e| YoutubeError::DownloadFailed(format!("gagal membuat folder output: {e}")))?;

    let safe_title = sanitize_download_filename(&req.title);
    let template = req
        .output_dir
        .join(format!("{safe_title} [%(id)s].%(ext)s"));

    let mut cmd = build_base_command(&bin);
    cmd.args([
        "--newline",
        "--no-mtime",
        "--no-playlist",
        "--no-warnings",
        "--progress",
    ]);
    cmd.args(req.format.ytdlp_format_args(req.quality));
    if let Ok(ff) = locate_ffmpeg_paths(req.custom_ffmpeg_dir.as_deref())
        && let Some(dir) = ff.ffmpeg.parent()
    {
        cmd.arg("--ffmpeg-location").arg(dir);
    }
    cmd.arg("-o").arg(&template).arg(&req.url);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| YoutubeError::DownloadFailed(format!("gagal menjalankan yt-dlp: {e}")))?;

    let mut last_dest: Option<PathBuf> = None;
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(YoutubeError::Canceled);
            }
            if let Some(dest) = parse_ytdlp_destination_line(&line) {
                last_dest = Some(PathBuf::from(dest));
            }
            if let Some(prog) = parse_ytdlp_progress_line(&line) {
                on_progress(prog);
            }
        }
    }

    if cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(YoutubeError::Canceled);
    }

    let status = child
        .wait()
        .map_err(|e| YoutubeError::DownloadFailed(e.to_string()))?;
    if !status.success() {
        let mut err_text = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut stderr, &mut err_text);
        }
        let clean = err_text.trim();
        return Err(YoutubeError::DownloadFailed(if clean.is_empty() {
            "proses unduhan yt-dlp gagal".into()
        } else {
            clean.to_string()
        }));
    }

    Ok(resolve_final_output_path(last_dest, &req.output_dir))
}

fn resolve_final_output_path(last_dest: Option<PathBuf>, output_dir: &Path) -> PathBuf {
    match last_dest {
        Some(p) if p.is_file() => p,
        Some(p) => p,
        None => output_dir.to_path_buf(),
    }
}
