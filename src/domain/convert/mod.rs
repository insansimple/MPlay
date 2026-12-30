//! Model domain murni untuk modul Media Converter (Plan 13): tanpa I/O, `Command`, SQLite, atau Slint.

pub mod command_builder;
pub mod preset;
pub mod probe;
pub mod progress;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConvertMode {
    Remux,
    Transcode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Canceled,
}

impl JobStatus {
    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Queued => "Antri",
            Self::Running => "Berjalan",
            Self::Paused => "Dijeda",
            Self::Completed => "Selesai",
            Self::Failed => "Gagal",
            Self::Canceled => "Dibatalkan",
        }
    }

    #[must_use]
    pub fn label_localized(self) -> &'static str {
        if !super::i18n::active_language().is_en() {
            return self.label_id();
        }
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Canceled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConflictPolicy {
    #[default]
    AutoSuffix,
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HwEncoder {
    #[default]
    None,
    Nvenc,
    Amf,
    Qsv,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SubtitleHandling {
    #[default]
    None,
    Copy,
    MuxExternal(PathBuf),
    BurnIn(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetCategory {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConvertError {
    #[error(
        "rentang trim tidak valid: waktu mulai ({start_secs}s) harus kurang dari selesai ({end_secs}s)"
    )]
    InvalidTrimRange {
        start_secs: String,
        end_secs: String,
    },
    #[error("path input atau output tidak boleh kosong")]
    EmptyPath,
    #[error("berkas output sudah ada dan kebijakan adalah lewati: {0}")]
    OutputExistsSkip(String),
    #[error("gagal mem-parsing output ffprobe: {0}")]
    ProbeParse(String),
    #[error("parameter preset tidak valid: {0}")]
    InvalidParams(String),
}
