//! Orkestrator pipeline Auto Subtitle offline (Plan 17):
//! ekstrak WAV 16 kHz → inferensi engine → cleanup → tulis `.srt`/`.vtt` atomik → simpan SQLite.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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
        audio_extract::{
            TRANSCRIPTION_CHUNK_SECS, extract_wav_16k_mono, split_wav_16k_mono_chunks,
        },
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

/// Pipeline Auto Subtitle dengan pemrosesan bertahap per 2 menit: setiap chunk 2 menit selesai,
/// `on_partial_cues` langsung dipanggil agar preview & timeline menampilkan subtitle seketika.
pub fn run_subtitle_pipeline_streaming(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    storage: Option<&StorageWorker>,
    mut on_progress: impl FnMut(f32, &str),
    mut on_partial_cues: impl FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    on_progress(0.05, "Mengekstrak audio 16 kHz...");
    let temp_wav = extract_wav_16k_mono(
        &req.input_path,
        req.audio_track_index,
        Arc::clone(&req.cancel),
        None,
    )
    .map_err(|e| e.to_string())?;

    on_progress(0.18, "Menyiapkan segmen transkripsi...");
    let raw_cues = transcribe_wav_in_chunks(
        req,
        engine,
        temp_wav.path(),
        &mut on_progress,
        &mut on_partial_cues,
    )?;

    on_progress(0.92, "Merapikan & menulis berkas subtitle...");
    let cleaned = clean_cues(raw_cues, DEFAULT_MAX_LINE_CHARS);
    let content = serialize(&cleaned, req.format);
    write_subtitle_atomic(&req.output_path, content.as_bytes())?;
    persist_job_if_configured(req, storage);

    on_progress(1.0, "Selesai");
    // `temp_wav` otomatis dihapus saat keluar dari scope ini (RAII Drop).
    Ok(cleaned)
}

fn transcribe_wav_in_chunks(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    wav_path: &Path,
    on_progress: &mut dyn FnMut(f32, &str),
    on_partial_cues: &mut dyn FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    let chunks = split_wav_16k_mono_chunks(wav_path, TRANSCRIPTION_CHUNK_SECS).unwrap_or_default();
    if chunks.is_empty() {
        on_progress(0.25, "Menjalankan transkripsi offline...");
        let tx_req = build_tx_request(req, wav_path.to_path_buf());
        let raw = engine
            .transcribe(&tx_req, &mut |p| {
                on_progress(0.25 + p.clamp(0.0, 1.0) * 0.65, "Mentranskripsi...");
            })
            .map_err(|e| e.to_string())?;
        let partial = clean_cues(raw.clone(), DEFAULT_MAX_LINE_CHARS);
        on_partial_cues(&partial);
        return Ok(raw);
    }

    let total = chunks.len();
    let mut accumulated = Vec::new();
    for (idx, chunk) in chunks.into_iter().enumerate() {
        if req.cancel.load(Ordering::SeqCst) {
            return Err("transkripsi dibatalkan oleh pengguna".into());
        }
        let start_s = chunk.offset_ms / 1_000;
        let end_s = chunk.offset_ms.saturating_add(chunk.duration_ms) / 1_000;
        let stage = format!(
            "Mentranskripsi {} - {} ({}/{total})...",
            fmt_mmss(start_s),
            fmt_mmss(end_s),
            idx + 1,
        );
        let tx_req = build_tx_request(req, chunk.file.path().to_path_buf());
        let chunk_cues = engine
            .transcribe(&tx_req, &mut |p| {
                let frac = (idx as f32 + p.clamp(0.0, 1.0)) / total as f32;
                on_progress(0.20 + frac * 0.70, &stage);
            })
            .map_err(|e| e.to_string())?;
        let offset_ms = chunk.offset_ms;
        drop(chunk);

        append_shifted_cues(&mut accumulated, chunk_cues, offset_ms);
        let partial = clean_cues(accumulated.clone(), DEFAULT_MAX_LINE_CHARS);
        on_partial_cues(&partial);
    }
    Ok(accumulated)
}

fn build_tx_request(req: &SubtitlePipelineRequest, wav_16k_path: PathBuf) -> TranscriptionRequest {
    TranscriptionRequest {
        wav_16k_path,
        model_path: req.model_path.clone(),
        language: req.language.clone(),
        task: req.task,
        backend: req.backend,
        cancel: Arc::clone(&req.cancel),
    }
}

fn append_shifted_cues(
    accumulated: &mut Vec<SubtitleCue>,
    chunk_cues: Vec<SubtitleCue>,
    offset_ms: u64,
) {
    let mut prev_end = accumulated.last().map_or(0, |c| c.end_ms);
    for mut cue in chunk_cues {
        cue.start_ms = cue.start_ms.saturating_add(offset_ms);
        cue.end_ms = cue.end_ms.saturating_add(offset_ms);
        if cue.start_ms < prev_end {
            cue.start_ms = prev_end;
        }
        if cue.end_ms <= cue.start_ms {
            continue;
        }
        prev_end = cue.end_ms;
        accumulated.push(cue);
    }
}

fn fmt_mmss(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn persist_job_if_configured(req: &SubtitlePipelineRequest, storage: Option<&StorageWorker>) {
    let Some(worker) = storage else {
        return;
    };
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

pub fn write_subtitle_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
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
        let mut emitted = Vec::new();
        let cues = run_subtitle_pipeline_streaming(
            &req,
            &MockEngine,
            None,
            |p, _| {
                last_pct = p;
            },
            |partial| {
                emitted = partial.to_vec();
            },
        )
        .unwrap();

        assert_eq!(last_pct, 1.0);
        assert_eq!(cues.len(), 1);
        assert_eq!(emitted, cues);
        assert_eq!(cues[0].text, "Halo dunia");
        assert!(out_srt.is_file());
        let saved = fs::read_to_string(&out_srt).unwrap();
        let reparsed = parse(&saved, SubtitleFormat::Srt).unwrap();
        assert_eq!(reparsed, cues);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_chunks_emit_partial_cues_with_two_minute_offsets() {
        let dir = std::env::temp_dir().join(format!("mplay_sub_stream_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Buat WAV PCM 16 kHz mono berdurasi 250 detik (3 chunk: 0-2m, 2-4m, 4-4m10s).
        let wav = dir.join("long_250s.wav");
        let total_bytes = 250 * 32_000u32;
        {
            use std::io::{BufWriter, Write};
            let mut f = BufWriter::new(fs::File::create(&wav).unwrap());
            let riff_sz = total_bytes + 36;
            f.write_all(b"RIFF").unwrap();
            f.write_all(&riff_sz.to_le_bytes()).unwrap();
            f.write_all(b"WAVEfmt ").unwrap();
            f.write_all(&16u32.to_le_bytes()).unwrap();
            f.write_all(&1u16.to_le_bytes()).unwrap();
            f.write_all(&1u16.to_le_bytes()).unwrap();
            f.write_all(&16_000u32.to_le_bytes()).unwrap();
            f.write_all(&32_000u32.to_le_bytes()).unwrap();
            f.write_all(&2u16.to_le_bytes()).unwrap();
            f.write_all(&16u16.to_le_bytes()).unwrap();
            f.write_all(b"data").unwrap();
            f.write_all(&total_bytes.to_le_bytes()).unwrap();
            f.write_all(&vec![0u8; total_bytes as usize]).unwrap();
        }

        use std::sync::atomic::AtomicUsize;
        struct ChunkedMock {
            call: AtomicUsize,
        }
        impl TranscriptionEngine for ChunkedMock {
            fn backend_name(&self) -> &'static str {
                "chunked-mock"
            }
            fn transcribe(
                &self,
                _req: &TranscriptionRequest,
                on_progress: &mut dyn FnMut(f32),
            ) -> Result<Vec<SubtitleCue>, EngineError> {
                let n = self.call.fetch_add(1, Ordering::SeqCst) + 1;
                on_progress(1.0);
                Ok(vec![SubtitleCue {
                    index: 1,
                    start_ms: 1_000,
                    end_ms: 4_000,
                    text: format!("Kalimat segmen ke-{n}"),
                }])
            }
        }

        let req = SubtitlePipelineRequest {
            input_path: wav.clone(),
            output_path: dir.join("out.srt"),
            model_id: "tiny".into(),
            model_path: dir.join("dummy.bin"),
            language: None,
            task: SubtitleTask::Transcribe,
            format: SubtitleFormat::Srt,
            audio_track_index: None,
            backend: ComputeBackend::Cpu { threads: 2 },
            cancel: Arc::new(AtomicBool::new(false)),
        };

        let mut snapshots = Vec::new();
        let mock = ChunkedMock {
            call: AtomicUsize::new(0),
        };
        let raw = transcribe_wav_in_chunks(&req, &mock, &wav, &mut |_, _| {}, &mut |partial| {
            snapshots.push(partial.to_vec())
        })
        .unwrap();

        assert_eq!(snapshots.len(), 3);
        assert_eq!(snapshots[0].len(), 1);
        assert_eq!(snapshots[0][0].start_ms, 1_000);
        // Chunk 2 tergeser +120.000 ms (2 menit) dan langsung tampil di snapshot ke-2.
        assert_eq!(snapshots[1].len(), 2);
        assert_eq!(snapshots[1][1].start_ms, 121_000);
        // Chunk 3 tergeser +240.000 ms (4 menit) dan langsung tampil di snapshot ke-3.
        assert_eq!(snapshots[2].len(), 3);
        assert_eq!(snapshots[2][2].start_ms, 241_000);
        assert_eq!(raw.len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }
}
