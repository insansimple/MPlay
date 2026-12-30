//! Model domain murni untuk modul Auto Subtitle (Plan 16): tanpa `whisper-rs`, `reqwest`, SQLite, atau Slint.

pub mod cleanup;
pub mod editor;
pub mod engine;
pub mod format;
pub mod languages;
pub mod model_catalog;
pub mod planner;
pub mod timeline;
pub mod translate;
pub mod waveform;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleDocument {
    pub cues: Vec<SubtitleCue>,
}

impl SubtitleDocument {
    #[must_use]
    pub fn new(mut cues: Vec<SubtitleCue>) -> Self {
        editor::reindex_cues(&mut cues);
        Self { cues }
    }

    pub fn validate(&self) -> Result<(), SubtitleError> {
        format::validate_monotonic(&self.cues)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Txt,
    Ass,
}

impl SubtitleFormat {
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Txt => "txt",
            Self::Ass => "ass",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SubtitleTask {
    #[default]
    Transcribe,
    TranslateToEnglish,
    TranslateToIndonesian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TranslationStyle {
    #[default]
    Casual,
    Slang,
    Formal,
    Uncensored,
}

impl TranslationStyle {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Casual => "Kasual (aku/kamu)",
            Self::Slang => "Santai (gue/lo)",
            Self::Formal => "Formal (saya/Anda)",
            Self::Uncensored => "Apa adanya (tanpa filter)",
        }
    }

    #[must_use]
    pub fn label_localized(self) -> &'static str {
        if !super::i18n::active_language().is_en() {
            return self.label();
        }
        match self {
            Self::Casual => "Casual (friendly)",
            Self::Slang => "Colloquial (relaxed)",
            Self::Formal => "Formal (polite)",
            Self::Uncensored => "Literal (unfiltered)",
        }
    }

    #[must_use]
    pub fn from_label(raw: &str) -> Self {
        match raw.trim() {
            "Santai (gue/lo)" | "Colloquial (relaxed)" => Self::Slang,
            "Formal (saya/Anda)" | "Formal (polite)" => Self::Formal,
            "Apa adanya (tanpa filter)" | "Literal (unfiltered)" => Self::Uncensored,
            _ => Self::Casual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ComputeBackend {
    #[default]
    Auto,
    Gpu,
    Cpu {
        threads: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DecodingMode {
    #[default]
    Fast,
    Accurate,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SubtitleError {
    #[error("format timestamp subtitle tidak valid: {0}")]
    InvalidTimestamp(String),
    #[error("rentang waktu segmen tidak valid pada cue #{index}: {start_ms}ms >= {end_ms}ms")]
    InvalidRange {
        index: usize,
        start_ms: u64,
        end_ms: u64,
    },
    #[error(
        "urutan timestamp tidak monotonik pada cue #{index}: mulai {start_ms}ms < akhir sebelumnya {prev_end_ms}ms"
    )]
    NonMonotonic {
        index: usize,
        start_ms: u64,
        prev_end_ms: u64,
    },
    #[error("indeks segmen di luar batas: {0}")]
    InvalidIndex(usize),
    #[error("format subtitle rusak: {0}")]
    Malformed(String),
    #[error("operasi edit segmen tidak valid: {0}")]
    InvalidEdit(String),
}
