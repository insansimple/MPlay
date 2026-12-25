//! Trait abstraksi engine transkripsi agar backend alternatif (`ort`/ONNX atau `candle`)
//! dapat ditambahkan tanpa mengubah lapisan UI (Plan 16 FR-SUB-10).

use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use thiserror::Error;

use super::{ComputeBackend, DecodingMode, SubtitleCue, SubtitleTask, planner::ExecutionPlan};

#[derive(Debug, Clone)]
pub struct TranscriptionRequest {
    pub wav_16k_path: PathBuf,
    pub model_path: PathBuf,
    pub language: Option<String>,
    pub task: SubtitleTask,
    pub backend: ComputeBackend,
    pub decoding_mode: DecodingMode,
    pub vad_model_path: Option<PathBuf>,
    pub use_gpu: bool,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
pub struct ChunkInput {
    pub index: usize,
    pub wav_16k_path: PathBuf,
    pub offset_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct BatchTranscriptionRequest {
    pub chunks: Vec<ChunkInput>,
    pub model_path: PathBuf,
    pub language: Option<String>,
    pub task: SubtitleTask,
    pub decoding_mode: DecodingMode,
    pub vad_model_path: Option<PathBuf>,
    pub plan: ExecutionPlan,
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

#[derive(Debug, Clone)]
pub enum BatchEvent {
    Stage(String),
    ChunkDone {
        index: usize,
        total: usize,
        cues: Vec<SubtitleCue>,
    },
}

pub trait TranscriptionEngine: Send + Sync {
    fn backend_name(&self) -> &'static str;

    fn transcribe(
        &self,
        req: &TranscriptionRequest,
        on_progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<SubtitleCue>, EngineError>;

    /// Memproses banyak segmen secara paralel / keep-alive; default memanggil `transcribe` berurutan.
    fn transcribe_batch(
        &self,
        req: &BatchTranscriptionRequest,
        on_event: &mut dyn FnMut(BatchEvent),
    ) -> Result<(), EngineError> {
        let total = req.chunks.len();
        for ch in &req.chunks {
            let single = TranscriptionRequest {
                wav_16k_path: ch.wav_16k_path.clone(),
                model_path: req.model_path.clone(),
                language: req.language.clone(),
                task: req.task,
                backend: if req.plan.use_gpu {
                    ComputeBackend::Gpu
                } else {
                    ComputeBackend::Cpu {
                        threads: req.plan.threads_per_worker,
                    }
                },
                decoding_mode: req.decoding_mode,
                vad_model_path: req.vad_model_path.clone(),
                use_gpu: req.plan.use_gpu,
                cancel: Arc::clone(&req.cancel),
            };
            let cues = self.transcribe(&single, &mut |_| {})?;
            on_event(BatchEvent::ChunkDone {
                index: ch.index,
                total,
                cues,
            });
        }
        Ok(())
    }
}
