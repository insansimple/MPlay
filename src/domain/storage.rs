//! Tipe data murni, validasi, galat, dan kontrak repository untuk penyimpanan lokal.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{desktop_integration::DesktopIntegrationSettings, downloader::DownloaderSettings};

pub const DEFAULT_VOLUME: u8 = 80;
pub const MAX_VOLUME: u8 = 100;
pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 720;
pub const MIN_WINDOW_WIDTH: u32 = 960;
pub const MIN_WINDOW_HEIGHT: u32 = 600;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("galat basis data lokal: {0}")]
    Database(String),
    #[error("galat migrasi skema basis data: {0}")]
    Migration(String),
    #[error("galat serialisasi konfigurasi: {0}")]
    Serialization(String),
    #[error("galat akses berkas/direktori penyimpanan: {0}")]
    Io(String),
    #[error("data tidak ditemukan: {0}")]
    NotFound(String),
    #[error("data tidak valid: {0}")]
    InvalidData(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    Dark,
    #[default]
    Light,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActivePageKind {
    #[default]
    NowPlaying,
    Library,
    ImageViewer,
    RadioTv,
    Youtube,
    Downloader,
    Converter,
    AutoSubtitle,
    DocumentViewer,
    MarkdownViewer,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl WindowGeometry {
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            width: self.width.max(MIN_WINDOW_WIDTH),
            height: self.height.max(MIN_WINDOW_HEIGHT),
            ..self
        }
    }
}

pub const DEFAULT_SUBTITLE_SEGMENT_SECS: u64 = 90;

fn default_subtitle_segment_secs() -> u64 {
    DEFAULT_SUBTITLE_SEGMENT_SECS
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemePreference,
    pub volume: u8,
    pub active_page: ActivePageKind,
    pub window: WindowGeometry,
    pub convert_output_dir: Option<String>,
    pub cache_dir: Option<String>,
    pub models_dir: Option<String>,
    pub ffmpeg_dir: Option<String>,
    pub default_hwdec: Option<String>,
    pub worker_threads: u16,
    #[serde(default = "default_subtitle_segment_secs")]
    pub subtitle_segment_secs: u64,
    pub ui_language: String,
    pub pip_enabled: bool,
    #[serde(default)]
    pub desktop: DesktopIntegrationSettings,
    #[serde(default)]
    pub downloader: DownloaderSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::Light,
            volume: DEFAULT_VOLUME,
            active_page: ActivePageKind::NowPlaying,
            window: WindowGeometry::default(),
            convert_output_dir: None,
            cache_dir: None,
            models_dir: None,
            ffmpeg_dir: None,
            default_hwdec: Some("auto-safe".into()),
            worker_threads: 0,
            subtitle_segment_secs: DEFAULT_SUBTITLE_SEGMENT_SECS,
            ui_language: "id".into(),
            pip_enabled: true,
            desktop: DesktopIntegrationSettings::default(),
            downloader: DownloaderSettings::default(),
        }
    }
}

impl AppSettings {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.volume = clamp_volume(self.volume);
        self.window = self.window.clamped();
        self.worker_threads = self.worker_threads.min(64);
        self.convert_output_dir = clean_opt_path(self.convert_output_dir);
        self.cache_dir = clean_opt_path(self.cache_dir);
        self.models_dir = clean_opt_path(self.models_dir);
        self.ffmpeg_dir = clean_opt_path(self.ffmpeg_dir);
        self.downloader.default_dir = clean_opt_path(self.downloader.default_dir);
        self.downloader.max_concurrent = self.downloader.max_concurrent.clamp(1, 8);
        self.downloader.segments_per_file = self.downloader.segments_per_file.clamp(1, 16);
        self.downloader.extension_id = self.downloader.extension_id.trim().to_string();
        if self.downloader.extension_id.is_empty() {
            self.downloader.extension_id = super::downloader::DEFAULT_EXTENSION_ID.into();
        }
        if self.downloader.bridge_port == 0 {
            self.downloader.bridge_port = super::downloader::DEFAULT_BRIDGE_PORT;
        }
        if self.downloader.bridge_token.trim().is_empty() {
            self.downloader.bridge_token = super::downloader::default_bridge_token();
        }
        if self.ui_language.trim().is_empty() {
            self.ui_language = "id".into();
        }
        self
    }
}

fn clean_opt_path(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaType {
    Video,
    Audio,
    Image,
    Stream,
    Document,
    Markdown,
}

impl MediaType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Image => "image",
            Self::Stream => "stream",
            Self::Document => "document",
            Self::Markdown => "markdown",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StorageError> {
        match raw {
            "video" => Ok(Self::Video),
            "audio" => Ok(Self::Audio),
            "image" => Ok(Self::Image),
            "stream" => Ok(Self::Stream),
            "document" => Ok(Self::Document),
            "markdown" => Ok(Self::Markdown),
            other => Err(StorageError::InvalidData(format!(
                "tipe media tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaHistoryEntry {
    pub path_or_url: String,
    pub media_type: MediaType,
    pub title: String,
    pub last_position_ms: i64,
    pub duration_ms: i64,
    pub play_count: i64,
    pub last_played_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKind {
    Video,
    Audio,
    Mixed,
}

impl PlaylistKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Mixed => "mixed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StorageError> {
        match raw {
            "video" => Ok(Self::Video),
            "audio" => Ok(Self::Audio),
            "mixed" => Ok(Self::Mixed),
            other => Err(StorageError::InvalidData(format!(
                "jenis playlist tidak dikenal: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub kind: PlaylistKind,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistItem {
    pub id: i64,
    pub playlist_id: i64,
    pub uri: String,
    pub title: String,
    pub order_index: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPlaylistItem<'a> {
    pub playlist_id: i64,
    pub uri: &'a str,
    pub title: &'a str,
    pub duration_ms: i64,
}

#[must_use]
pub fn clamp_volume(volume: u8) -> u8 {
    volume.min(MAX_VOLUME)
}

#[must_use]
pub fn clamp_position_ms(position_ms: i64, duration_ms: i64) -> i64 {
    let non_negative = position_ms.max(0);
    if duration_ms > 0 {
        non_negative.min(duration_ms)
    } else {
        non_negative
    }
}

pub trait SettingsRepository {
    fn load_settings(&self) -> Result<AppSettings, StorageError>;
    fn save_settings(&self, settings: &AppSettings) -> Result<(), StorageError>;
}

pub trait HistoryRepository {
    fn upsert_entry(&self, entry: &MediaHistoryEntry) -> Result<(), StorageError>;
    fn get_resume_position(&self, path_or_url: &str) -> Result<Option<i64>, StorageError>;
    fn list_recent(&self, limit: usize) -> Result<Vec<MediaHistoryEntry>, StorageError>;
    fn delete_entry(&self, path_or_url: &str) -> Result<bool, StorageError>;
    fn clear_history(&self) -> Result<(), StorageError>;
}

pub trait PlaylistRepository {
    fn create_playlist(&self, name: &str, kind: PlaylistKind) -> Result<Playlist, StorageError>;
    fn list_playlists(&self) -> Result<Vec<Playlist>, StorageError>;
    fn rename_playlist(&self, id: i64, new_name: &str) -> Result<(), StorageError>;
    fn delete_playlist(&self, id: i64) -> Result<bool, StorageError>;
    fn add_item(&self, item: &NewPlaylistItem<'_>) -> Result<PlaylistItem, StorageError>;
    fn list_items(&self, playlist_id: i64) -> Result<Vec<PlaylistItem>, StorageError>;
    fn remove_item(&self, item_id: i64) -> Result<bool, StorageError>;
    fn reorder_items(&self, playlist_id: i64, ordered_ids: &[i64]) -> Result<(), StorageError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_volume_and_position_boundaries() {
        assert_eq!(clamp_volume(150), MAX_VOLUME);
        assert_eq!(clamp_volume(42), 42);
        assert_eq!(clamp_position_ms(-500, 10_000), 0);
        assert_eq!(clamp_position_ms(12_000, 10_000), 10_000);
        assert_eq!(clamp_position_ms(5_000, 0), 5_000);
        assert_eq!(clamp_position_ms(-5, 0), 0);
    }

    #[test]
    fn normalizes_settings_window_and_volume() {
        let raw = AppSettings {
            volume: 200,
            window: WindowGeometry {
                width: 300,
                height: 200,
                x: Some(10),
                y: Some(20),
                maximized: true,
            },
            ..AppSettings::default()
        };
        let norm = raw.normalized();
        assert_eq!(norm.volume, 100);
        assert_eq!(norm.window.width, MIN_WINDOW_WIDTH);
        assert_eq!(norm.window.height, MIN_WINDOW_HEIGHT);
        assert!(norm.window.maximized);
    }

    #[test]
    fn rejects_unknown_media_type_and_playlist_kind() {
        assert!(matches!(
            MediaType::parse("unknown"),
            Err(StorageError::InvalidData(_))
        ));
        assert!(matches!(
            PlaylistKind::parse("unknown"),
            Err(StorageError::InvalidData(_))
        ));
    }
}
