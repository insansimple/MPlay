//! Implementasi trait `TranscriptionEngine` (Plan 17) untuk backend Whisper lokal.
//!
//! Secara default build Windows tetap ringan tanpa mewajibkan `libclang`/`whisper-rs-sys`.
//! Adapter ini menyiapkan validasi model/audio, kebijakan fallback GPU → CPU, dan batas thread
//! sehingga backend native (`whisper-rs` / `ort` / `candle`) dapat dipasang lewat feature flag.

use std::sync::atomic::Ordering;

use crate::domain::subtitle::{
    ComputeBackend, SubtitleCue,
    engine::{EngineError, TranscriptionEngine, TranscriptionRequest},
};

pub struct WhisperEngine {
    fallback_warning: Option<String>,
}

impl Default for WhisperEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WhisperEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            fallback_warning: None,
        }
    }

    #[must_use]
    pub fn last_fallback_warning(&self) -> Option<&str> {
        self.fallback_warning.as_deref()
    }

    #[must_use]
    pub fn resolve_backend(&mut self, requested: ComputeBackend) -> ComputeBackend {
        match requested {
            ComputeBackend::Auto => {
                // Jika backend GPU belum tersedia pada build CPU-only, fallback otomatis ke CPU.
                self.fallback_warning =
                    Some("Akselerasi GPU tidak tersedia; beralih otomatis ke mode CPU".into());
                ComputeBackend::Cpu { threads: 4 }
            }
            ComputeBackend::Gpu => {
                self.fallback_warning =
                    Some("Build ini belum mengaktifkan backend GPU; gunakan mode CPU".into());
                ComputeBackend::Cpu { threads: 4 }
            }
            cpu @ ComputeBackend::Cpu { .. } => {
                self.fallback_warning = None;
                cpu
            }
        }
    }
}

impl TranscriptionEngine for WhisperEngine {
    fn backend_name(&self) -> &'static str {
        "whisper-cpp"
    }

    fn transcribe(
        &self,
        req: &TranscriptionRequest,
        _on_progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<SubtitleCue>, EngineError> {
        if req.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Canceled);
        }
        if !req.model_path.is_file() {
            return Err(EngineError::ModelMissing(
                req.model_path.display().to_string(),
            ));
        }
        if !req.wav_16k_path.is_file() {
            return Err(EngineError::AudioInvalid(
                req.wav_16k_path.display().to_string(),
            ));
        }
        Err(EngineError::Failed(
            "engine native whisper-rs belum dikompilasi pada build ini (memerlukan LLVM/libclang dan feature flag whisper)".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::subtitle::SubtitleTask;
    use std::path::PathBuf;
    use std::sync::{Arc, atomic::AtomicBool};

    #[test]
    fn falls_back_from_auto_to_cpu_and_validates_paths() {
        let mut engine = WhisperEngine::new();
        assert_eq!(
            engine.resolve_backend(ComputeBackend::Auto),
            ComputeBackend::Cpu { threads: 4 }
        );
        assert!(engine.last_fallback_warning().is_some());

        let req = TranscriptionRequest {
            wav_16k_path: PathBuf::from("tidak_ada.wav"),
            model_path: PathBuf::from("tidak_ada.bin"),
            language: Some("id".into()),
            task: SubtitleTask::Transcribe,
            backend: ComputeBackend::Auto,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        assert!(matches!(
            engine.transcribe(&req, &mut |_| {}),
            Err(EngineError::ModelMissing(_))
        ));
    }
}
