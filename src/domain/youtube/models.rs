//! Model data dan aturan preset pemutaran/unduhan domain YouTube.

use thiserror::Error;

/// Metadata satu video YouTube untuk hasil pencarian, URL langsung, atau feed RSS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeVideoItem {
    pub video_id: String,
    pub title: String,
    pub watch_url: String,
    pub channel_id: String,
    pub channel_name: String,
    pub duration_secs: u64,
    pub duration_label: String,
    pub published_label: String,
    pub view_count_label: String,
    pub thumbnail_url: String,
    pub is_live: bool,
}

/// Pilihan resolusi streaming atau mode audio-only untuk `libmpv2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum YoutubeQuality {
    #[default]
    Auto1080,
    P1080,
    P720,
    P480,
    P360,
    AudioOnly,
}

const QUALITY_PRESETS: &[YoutubeQuality] = &[
    YoutubeQuality::Auto1080,
    YoutubeQuality::P1080,
    YoutubeQuality::P720,
    YoutubeQuality::P480,
    YoutubeQuality::P360,
    YoutubeQuality::AudioOnly,
];

impl YoutubeQuality {
    /// Daftar berurutan seluruh preset kualitas untuk UI ComboBox.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        QUALITY_PRESETS
    }

    #[must_use]
    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "1080p" | "1080" => Self::P1080,
            "720p" | "720" => Self::P720,
            "480p" | "480" => Self::P480,
            "360p" | "360" => Self::P360,
            "audio-only" | "audio" => Self::AudioOnly,
            _ => Self::Auto1080,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto1080 => "Otomatis (maks 1080p)",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
            Self::AudioOnly => "Audio saja",
        }
    }

    #[must_use]
    pub const fn is_audio_only(self) -> bool {
        matches!(self, Self::AudioOnly)
    }

    #[must_use]
    pub const fn max_height(self) -> Option<u32> {
        match self {
            Self::Auto1080 | Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
            Self::P360 => Some(360),
            Self::AudioOnly => None,
        }
    }

    /// Pemetaan selector format `yt-dlp` yang kompatibel dengan DASH `libmpv2`.
    #[must_use]
    pub const fn ytdl_format(self) -> &'static str {
        match self {
            Self::Auto1080 | Self::P1080 => {
                "bestvideo[height<=1080]+bestaudio/best[height<=1080]/best"
            }
            Self::P720 => "bestvideo[height<=720]+bestaudio/best[height<=720]/best",
            Self::P480 => "bestvideo[height<=480]+bestaudio/best[height<=480]/best",
            Self::P360 => "bestvideo[height<=360]+bestaudio/best[height<=360]/best",
            Self::AudioOnly => "bestaudio/best",
        }
    }
}

/// Format output untuk penyimpanan video/audio lokal via `yt-dlp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YoutubeDownloadFormat {
    VideoMp4,
    AudioM4a,
    AudioMp3,
}

impl YoutubeDownloadFormat {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::VideoMp4 => "mp4",
            Self::AudioM4a => "m4a",
            Self::AudioMp3 => "mp3",
        }
    }

    #[must_use]
    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "m4a" => Self::AudioM4a,
            "mp3" => Self::AudioMp3,
            _ => Self::VideoMp4,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VideoMp4 => "Video MP4",
            Self::AudioM4a => "Audio M4A",
            Self::AudioMp3 => "Audio MP3",
        }
    }

    /// Membangun argumen format aman untuk CLI `yt-dlp` tanpa interpolasi shell.
    #[must_use]
    pub fn ytdlp_format_args(self, quality: YoutubeQuality) -> Vec<String> {
        match self {
            Self::VideoMp4 => {
                let h = quality.max_height().unwrap_or(1080);
                vec![
                    "-f".into(),
                    format!("bestvideo[height<={h}]+bestaudio/best[height<={h}]/best"),
                    "--merge-output-format".into(),
                    "mp4".into(),
                ]
            }
            Self::AudioM4a => vec![
                "-f".into(),
                "bestaudio/best".into(),
                "-x".into(),
                "--audio-format".into(),
                "m4a".into(),
            ],
            Self::AudioMp3 => vec![
                "-f".into(),
                "bestaudio/best".into(),
                "-x".into(),
                "--audio-format".into(),
                "mp3".into(),
                "--audio-quality".into(),
                "0".into(),
            ],
        }
    }
}

/// Status satu tugas pengunduhan video/audio YouTube.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YoutubeDownloadStatus {
    Downloading,
    Merging,
    Completed,
    Canceled,
    Failed(String),
}

/// State tugas unduhan video/audio YouTube untuk panel antrean.
#[derive(Debug, Clone, PartialEq)]
pub struct YoutubeDownloadTask {
    pub id: String,
    pub video_id: String,
    pub title: String,
    pub format: YoutubeDownloadFormat,
    pub quality: YoutubeQuality,
    pub output_dir: String,
    pub status: YoutubeDownloadStatus,
    pub progress: f32,
    pub speed_label: String,
    pub eta_label: String,
    pub output_path: Option<String>,
}

/// Channel YouTube favorit yang disimpan lokal via feed RSS Atom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeChannelSub {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_url: String,
    pub feed_url: String,
    pub added_at: i64,
    pub last_refreshed_at: i64,
}

/// Kategori galat domain YouTube Explorer, streaming, RSS, dan unduhan.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum YoutubeError {
    #[error("engine yt-dlp belum terpasang; pasang atau perbarui melalui Pengaturan")]
    EngineMissing,
    #[error("tautan atau masukan YouTube tidak valid: {0}")]
    InvalidUrl(String),
    #[error("gagal menghubungi layanan YouTube: {0}")]
    Network(String),
    #[error("gagal membaca metadata atau feed YouTube: {0}")]
    ParseFailed(String),
    #[error("unduhan YouTube gagal: {0}")]
    DownloadFailed(String),
    #[error("operasi YouTube dibatalkan")]
    Canceled,
}
