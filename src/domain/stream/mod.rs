//! Model domain murni untuk streaming Radio & TV, playlist M3U/M3U8, dan EPG XMLTV (Plan 10).

pub mod epg;
pub mod filter;
pub mod m3u;
pub mod presets;
pub mod reconnect;

use thiserror::Error;

pub const MAX_PLAYLIST_BYTES: usize = 50 * 1024 * 1024;
pub const MAX_EPG_BYTES: usize = 200 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Tv,
    Radio,
}

impl StreamKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tv => "tv",
            Self::Radio => "radio",
        }
    }

    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Tv => "TV",
            Self::Radio => "Radio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StreamStatus {
    #[default]
    Unknown,
    Checking,
    Live,
    Buffering,
    Offline,
    Error,
}

impl StreamStatus {
    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Unknown => "Belum dicek",
            Self::Checking => "Memeriksa",
            Self::Live => "Aktif",
            Self::Buffering => "Buffering",
            Self::Offline => "Offline",
            Self::Error => "Gagal",
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StreamError {
    #[error("input playlist melebihi batas ukuran maksimum ({actual} > {limit} byte)")]
    InputTooLarge { actual: usize, limit: usize },
    #[error("format URL tidak valid atau skema tidak diizinkan: {0}")]
    InvalidUrl(String),
    #[error("gagal mem-parsing XMLTV EPG: {0}")]
    EpgParse(String),
    #[error("gagal mengakses sumber HTTP: {0}")]
    Http(String),
    #[error("permintaan HTTP melebihi batas waktu")]
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: i64,
    pub source_id: Option<i64>,
    pub kind: StreamKind,
    pub name: String,
    pub tvg_id: Option<String>,
    pub tvg_name: Option<String>,
    pub group_title: String,
    pub country: Option<String>,
    pub logo_url: Option<String>,
    pub stream_url: String,
    pub is_favorite: bool,
    pub status: StreamStatus,
    pub last_watched_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSource {
    pub id: i64,
    pub name: String,
    pub kind: StreamKind,
    pub location: String,
    pub user_agent: Option<String>,
    pub extra_headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpgProgram {
    pub channel_tvg_id: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub title: String,
    pub description: Option<String>,
}
