//! Trait abstraksi engine transkripsi agar backend alternatif (`ort`/ONNX atau `candle`)
//! dapat ditambahkan tanpa mengubah lapisan UI (Plan 16 FR-SUB-10).

use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use thiserror::Error;

use super::{ComputeBackend, SubtitleCue, SubtitleTask};

#[derive(Debug, Clone)]
pub struct TranscriptionRequest {
    pub wav_16k_path: PathBuf,
    pub model_path: PathBuf,
    pub language: Option<String>,
    pub task: SubtitleTask,
    pub backend: ComputeBackend,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EngineError {
    #[error("berkas model tidak ditemukan: {0}")]
    ModelMissing(String),
    #[error("berkas audio input tidak valid: {0}")]
    AudioInvalid(String),
    #[error("transkripsi dibatalkan oleh pengguna")]
    Canceled,
    #[error("engine transkripsi gagal: {0}")]
    Failed(String),
}

pub trait TranscriptionEngine: Send + Sync {
    fn backend_name(&self) -> &'static str;

    fn transcribe(
        &self,
        req: &TranscriptionRequest,
        on_progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<SubtitleCue>, EngineError>;
}
