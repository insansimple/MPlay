//! Mesin eksekusi Download Manager: HTTP/HTTPS multi-segmen paralel dan `yt-dlp`/`ffmpeg` (Plan 29).

pub mod http_multi;
mod http_stream;
pub mod media_grabber;

use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use crate::domain::downloader::{
    DownloadCategory, DownloadEngineKind, DownloadError, DownloadSegment, DownloadTask,
    should_use_ytdlp_for_url,
};

#[derive(Debug, Clone)]
pub struct DownloadProgressUpdate {
    pub task_id: i64,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub active_connections: u8,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub resolved_filename: Option<String>,
    pub resolved_category: Option<DownloadCategory>,
    pub segments: Vec<DownloadSegment>,
    pub progress_ratio: Option<f32>,
}

/// Menjalankan satu tugas unduhan hingga selesai, dijeda/dibatalkan, atau gagal.
pub fn run_download_task(
    task: &DownloadTask,
    max_segments: u8,
    speed_limit_kbps: u32,
    custom_ffmpeg_dir: Option<&std::path::Path>,
    cancel: Arc<AtomicBool>,
    on_progress: impl FnMut(DownloadProgressUpdate) + Send,
) -> Result<PathBuf, DownloadError> {
    let use_media_grabber =
        matches!(
            task.engine_kind,
            DownloadEngineKind::YtDlp | DownloadEngineKind::StreamMux
        ) || should_use_ytdlp_for_url(&task.url, task.quality_preset.as_deref());

    if use_media_grabber {
        media_grabber::download_web_media(task, custom_ffmpeg_dir, cancel, on_progress)
    } else {
        http_multi::execute_http_download(task, max_segments, speed_limit_kbps, cancel, on_progress)
    }
}
