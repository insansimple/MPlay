//! Entitas tugas unduhan, segmen, kategori berkas, kebijakan konflik, dan pemformatan UI.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::domain::convert::ConflictPolicy;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DownloadError {
    #[error("URL unduhan tidak valid atau tidak didukung: {0}")]
    InvalidUrl(String),
    #[error("gagal menyiapkan berkas unduhan: {0}")]
    Io(String),
    #[error("koneksi jaringan gagal: {0}")]
    Network(String),
    #[error("proses unduhan dibatalkan atau dijeda")]
    Interrupted,
    #[error("sidecar yt-dlp/ffmpeg belum tersedia: {0}")]
    EngineMissing(String),
    #[error("protokol bridge tidak valid: {0}")]
    Bridge(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Probing,
    Downloading,
    Merging,
    Paused,
    Completed,
    Canceled,
    Failed,
}

impl DownloadStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Probing => "probing",
            Self::Downloading => "downloading",
            Self::Merging => "merging",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Canceled => "canceled",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "probing" => Self::Probing,
            "downloading" => Self::Downloading,
            "merging" => Self::Merging,
            "paused" => Self::Paused,
            "completed" => Self::Completed,
            "canceled" => Self::Canceled,
            "failed" => Self::Failed,
            _ => Self::Queued,
        }
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Probing | Self::Downloading | Self::Merging)
    }

    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Queued => "Antre",
            Self::Probing => "Memeriksa",
            Self::Downloading => "Mengunduh",
            Self::Merging => "Menggabung",
            Self::Paused => "Dijeda",
            Self::Completed => "Selesai",
            Self::Canceled => "Dibatalkan",
            Self::Failed => "Gagal",
        }
    }

    #[must_use]
    pub fn label_localized(self) -> &'static str {
        if !crate::domain::i18n::active_language().is_en() {
            return self.label_id();
        }
        match self {
            Self::Queued => "Queued",
            Self::Probing => "Probing",
            Self::Downloading => "Downloading",
            Self::Merging => "Merging",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Canceled => "Cancelled",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadEngineKind {
    HttpMulti,
    HttpSingle,
    YtDlp,
    StreamMux,
}

impl DownloadEngineKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HttpMulti => "http_multi",
            Self::HttpSingle => "http_single",
            Self::YtDlp => "yt_dlp",
            Self::StreamMux => "stream_mux",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "http_single" => Self::HttpSingle,
            "yt_dlp" => Self::YtDlp,
            "stream_mux" => Self::StreamMux,
            _ => Self::HttpMulti,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadCategory {
    Video,
    Audio,
    Image,
    Document,
    Archive,
    Other,
}

impl DownloadCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Image => "image",
            Self::Document => "document",
            Self::Archive => "archive",
            Self::Other => "other",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "video" => Self::Video,
            "audio" => Self::Audio,
            "image" => Self::Image,
            "document" => Self::Document,
            "archive" => Self::Archive,
            _ => Self::Other,
        }
    }

    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Image => "Gambar",
            Self::Document => "Dokumen",
            Self::Archive => "Arsip",
            Self::Other => "Lainnya",
        }
    }

    #[must_use]
    pub fn label_localized(self) -> &'static str {
        if !crate::domain::i18n::active_language().is_en() {
            return self.label_id();
        }
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Image => "Image",
            Self::Document => "Document",
            Self::Archive => "Archive",
            Self::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadSegment {
    pub index: u8,
    pub start_byte: u64,
    pub end_byte: u64,
    pub downloaded_bytes: u64,
    pub done: bool,
}

impl DownloadSegment {
    #[must_use]
    pub const fn total_len(&self) -> u64 {
        if self.end_byte >= self.start_byte {
            self.end_byte - self.start_byte + 1
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTask {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub filename: String,
    pub target_dir: PathBuf,
    pub category: DownloadCategory,
    pub engine_kind: DownloadEngineKind,
    pub status: DownloadStatus,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub eta_secs: u64,
    pub active_connections: u8,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub custom_headers_json: Option<String>,
    pub quality_preset: Option<String>,
    pub error_message: Option<String>,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    pub segments: Vec<DownloadSegment>,
}

impl DownloadTask {
    #[must_use]
    pub fn final_path(&self) -> PathBuf {
        self.target_dir.join(&self.filename)
    }

    #[must_use]
    pub fn part_path(&self) -> PathBuf {
        self.target_dir.join(format!("{}.mpart", self.filename))
    }

    #[must_use]
    pub fn progress_ratio(&self) -> f32 {
        if self.status == DownloadStatus::Completed {
            return 1.0;
        }
        if self.total_bytes == 0 {
            return 0.0;
        }
        ((self.downloaded_bytes as f64) / (self.total_bytes as f64)).clamp(0.0, 1.0) as f32
    }
}

#[must_use]
pub fn classify_category_by_ext(filename_or_url: &str) -> DownloadCategory {
    let clean = filename_or_url
        .split(['?', '#'])
        .next()
        .unwrap_or(filename_or_url);
    let ext = Path::new(clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "ts" | "m3u8" | "mpd" | "m4v" => {
            DownloadCategory::Video
        }
        "mp3" | "m4a" | "aac" | "flac" | "ogg" | "opus" | "wav" | "wma" => DownloadCategory::Audio,
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" | "avif" | "jxl" | "psd" => {
            DownloadCategory::Image
        }
        "pdf" | "md" | "markdown" | "txt" | "doc" | "docx" | "epub" | "srt" | "vtt" | "ass" => {
            DownloadCategory::Document
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "iso" => DownloadCategory::Archive,
        _ => DownloadCategory::Other,
    }
}

#[must_use]
pub fn compute_eta_secs(total_bytes: u64, downloaded_bytes: u64, speed_bps: u64) -> u64 {
    if total_bytes <= downloaded_bytes || speed_bps == 0 {
        return 0;
    }
    (total_bytes - downloaded_bytes).div_ceil(speed_bps)
}

#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[must_use]
pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        return "-".into();
    }
    format!("{}/d", format_bytes(bps))
}

#[must_use]
pub fn format_eta(secs: u64) -> String {
    if secs == 0 {
        return "-".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}j {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}d")
    } else {
        format!("{s}d")
    }
}

/// Menentukan jalur keluaran aman sesuai kebijakan konflik tanpa menimpa secara tak sengaja.
#[must_use]
pub fn resolve_unique_output_path(
    target_dir: &Path,
    filename: &str,
    policy: ConflictPolicy,
) -> Option<PathBuf> {
    let candidate = target_dir.join(filename);
    if !candidate.exists() || policy == ConflictPolicy::Overwrite {
        return Some(candidate);
    }
    if policy == ConflictPolicy::Skip {
        return None;
    }
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("unduhan");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    for idx in 1..=9999 {
        let next_name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next = target_dir.join(next_name);
        if !next.exists() {
            return Some(next);
        }
    }
    Some(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_extensions_and_formats_metrics() {
        assert_eq!(
            classify_category_by_ext("https://cdn.example.com/film.mp4?token=abc"),
            DownloadCategory::Video
        );
        assert_eq!(
            classify_category_by_ext("master.m3u8"),
            DownloadCategory::Video
        );
        assert_eq!(
            classify_category_by_ext("album.flac"),
            DownloadCategory::Audio
        );
        assert_eq!(
            classify_category_by_ext("laporan.pdf"),
            DownloadCategory::Document
        );
        assert_eq!(
            classify_category_by_ext("paket.7z"),
            DownloadCategory::Archive
        );
        assert_eq!(classify_category_by_ext("readme"), DownloadCategory::Other);
        assert_eq!(format_bytes(1_572_864), "1.5 MB");
        assert_eq!(format_eta(125), "2m 05d");
        assert_eq!(compute_eta_secs(1000, 200, 400), 2);
    }
}
