//! Orkestrator pipeline Auto Subtitle offline (Plan 17):
//! ekstrak WAV 16 kHz → inferensi engine → cleanup → tulis `.srt`/`.vtt` atomik → simpan SQLite.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use crate::{
    domain::{
        convert::JobStatus,
        subtitle::{
            ComputeBackend, SubtitleCue, SubtitleFormat, SubtitleTask,
            cleanup::{DEFAULT_MAX_LINE_CHARS, clean_cues},
            engine::{TranscriptionEngine, TranscriptionRequest},
            format::serialize,
        },
    },
    infra::{
        audio_extract::extract_wav_16k_mono,
        storage::{StorageWorker, subtitle_repo::NewSubtitleJob},
    },
};

pub struct SubtitlePipelineRequest {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub model_id: String,
    pub model_path: PathBuf,
    pub language: Option<String>,
    pub task: SubtitleTask,
    pub format: SubtitleFormat,
    pub audio_track_index: Option<u32>,
    pub backend: ComputeBackend,
    pub cancel: Arc<AtomicBool>,
}

/// Menjalankan seluruh pipeline Auto Subtitle dan memastikan file WAV sementara selalu terhapus.
pub fn run_subtitle_pipeline(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    storage: Option<&StorageWorker>,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<Vec<SubtitleCue>, String> {
    on_progress(0.05, "Mengekstrak audio 16 kHz...");
    let temp_wav = extract_wav_16k_mono(
        &req.input_path,
        req.audio_track_index,
        Arc::clone(&req.cancel),
        None,
    )
    .map_err(|e| e.to_string())?;

    on_progress(0.25, "Menjalankan transkripsi offline...");
    let tx_req = TranscriptionRequest {
        wav_16k_path: temp_wav.path().to_path_buf(),
        model_path: req.model_path.clone(),
        language: req.language.clone(),
        task: req.task,
        backend: req.backend,
        cancel: Arc::clone(&req.cancel),
    };
    let raw_cues = engine
        .transcribe(&tx_req, &mut |p| {
            on_progress(0.25 + p.clamp(0.0, 1.0) * 0.65, "Mentranskripsi...");
        })
        .map_err(|e| e.to_string())?;

    on_progress(0.92, "Merapikan & menulis berkas subtitle...");
    let cleaned = clean_cues(raw_cues, DEFAULT_MAX_LINE_CHARS);
    let content = serialize(&cleaned, req.format);
    write_atomic(&req.output_path, content.as_bytes())?;

    if let Some(worker) = storage {
        let in_s = req.input_path.to_string_lossy().into_owned();
        let out_s = req.output_path.to_string_lossy().into_owned();
        let mid = req.model_id.clone();
        let lang = req.language.clone().unwrap_or_else(|| "auto".into());
        let task = req.task;
        let _ = worker.submit(Box::new(move |db| {
            if let Ok(jid) = db.insert_subtitle_job(&NewSubtitleJob {
                input_path: &in_s,
                output_path: &out_s,
                model_id: &mid,
                language: &lang,
                task,
            }) {
                let _ = db.update_subtitle_job_state(jid, JobStatus::Completed, 1.0, None);
            }
        }));
    }

    on_progress(1.0, "Selesai");
    // `temp_wav` otomatis dihapus saat keluar dari scope ini (RAII Drop).
    Ok(cleaned)
}

fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut part_name = target
        .file_name()
        .map(|n| n.to_os_string())
        .ok_or_else(|| "path output subtitle tidak valid".to_string())?;
    part_name.push(".part");
    let part = target.with_file_name(part_name);
    fs::write(&part, bytes).map_err(|e| format!("gagal menulis subtitle sementara: {e}"))?;
    fs::rename(&part, target).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("gagal menyimpan subtitle akhir: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::subtitle::{engine::EngineError, format::parse};
    use crate::infra::ffmpeg::locate_ffmpeg_paths;

    struct MockEngine;

    impl TranscriptionEngine for MockEngine {
        fn backend_name(&self) -> &'static str {
            "mock"
        }

        fn transcribe(
            &self,
            req: &TranscriptionRequest,
            on_progress: &mut dyn FnMut(f32),
        ) -> Result<Vec<SubtitleCue>, EngineError> {
            assert!(req.wav_16k_path.is_file());
            on_progress(0.5);
            on_progress(1.0);
            Ok(vec![
                SubtitleCue {
                    index: 1,
                    start_ms: 0,
                    end_ms: 1_500,
                    text: "[Music]".into(),
                },
                SubtitleCue {
                    index: 2,
                    start_ms: 1_500,
                    end_ms: 3_000,
                    text: "Halo dunia".into(),
                },
                SubtitleCue {
                    index: 3,
                    start_ms: 3_000,
                    end_ms: 4_500,
                    text: "halo dunia".into(),
                },
            ])
        }
    }

    #[test]
    fn pipeline_extracts_cleans_writes_srt_atomically() {
        let Ok(paths) = locate_ffmpeg_paths(None) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("mplay_sub_pipe_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("clip.mkv");
        let gen_ok = std::process::Command::new(&paths.ffmpeg)
            .args([
                "-hide_banner",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .unwrap()
            .success();
        assert!(gen_ok);

        let out_srt = dir.join("clip.srt");
        let req = SubtitlePipelineRequest {
            input_path: src,
            output_path: out_srt.clone(),
            model_id: "tiny".into(),
            model_path: dir.join("dummy.bin"),
            language: Some("id".into()),
            task: SubtitleTask::Transcribe,
            format: SubtitleFormat::Srt,
            audio_track_index: None,
            backend: ComputeBackend::Auto,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let mut last_pct = 0.0f32;
        let cues = run_subtitle_pipeline(&req, &MockEngine, None, |p, _| {
            last_pct = p;
        })
        .unwrap();

        assert_eq!(last_pct, 1.0);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Halo dunia");
        assert!(out_srt.is_file());
        let saved = fs::read_to_string(&out_srt).unwrap();
        let reparsed = parse(&saved, SubtitleFormat::Srt).unwrap();
        assert_eq!(reparsed, cues);
        let _ = fs::remove_dir_all(&dir);
    }
}
