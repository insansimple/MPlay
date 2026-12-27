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
            ComputeBackend, DecodingMode, SubtitleCue, SubtitleFormat, SubtitleTask,
            TranslationStyle,
            cleanup::{DEFAULT_MAX_LINE_CHARS, clean_cues},
            engine::{
                BatchEvent, BatchTranscriptionRequest, ChunkInput, TranscriptionEngine,
                TranscriptionRequest,
            },
            format::serialize,
            planner::{ExecutionPlan, apply_segment_override, plan_execution},
            translate::detect_cues_language,
        },
    },
    infra::{
        audio_extract::{
            WAV_16K_MONO_BYTES_PER_SEC, extract_wav_16k_mono, split_wav_16k_mono_chunks_smart,
        },
        hardware_probe::detect_hardware_profile,
        llama_translate::{TranslateOptions, translate_cues},
        storage::{StorageWorker, subtitle_repo::NewSubtitleJob},
        whisper::locate_whisper_cli,
        whisper_vad::{SpeechEnvelope, is_pcm_wav_silent},
    },
};

pub struct SubtitlePipelineRequest {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub transcript_output_path: Option<PathBuf>,
    pub model_id: String,
    pub model_path: PathBuf,
    pub language: Option<String>,
    pub task: SubtitleTask,
    pub translate_source_lang: Option<String>,
    pub translate_target_lang: String,
    pub translation_style: TranslationStyle,
    pub translator_model_path: Option<PathBuf>,
    pub format: SubtitleFormat,
    pub audio_track_index: Option<u32>,
    pub backend: ComputeBackend,
    pub decoding_mode: DecodingMode,
    pub user_threads: u16,
    pub segment_secs: Option<u64>,
    pub execution_plan: Option<ExecutionPlan>,
    pub cancel: Arc<AtomicBool>,
}

/// Pipeline Auto Subtitle paralel + server keep-alive + VAD:
/// memuat model cukup sekali per worker, melewati segmen hening, & merakit preview berurutan.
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

    on_progress(0.14, "Menganalisis amplop dialog & menyesuaikan volume...");
    let envelope = SpeechEnvelope::from_wav(temp_wav.path());
    if let Some(ref env) = envelope {
        env.apply_gain_to_wav(temp_wav.path());
    }

    on_progress(0.18, "Menyesuaikan perangkat keras & segmen...");
    let plan = req
        .execution_plan
        .clone()
        .unwrap_or_else(|| resolve_dynamic_plan(req, temp_wav.path()));
    let needs_translate = req.task != SubtitleTask::Transcribe
        && req.translator_model_path.is_some()
        && req.language.as_deref() != Some(req.translate_target_lang.as_str());
    let mut raw_cues = transcribe_wav_with_envelope(
        req,
        engine,
        temp_wav.path(),
        &plan,
        None,
        envelope.as_ref(),
        &mut |p, stage| {
            let scaled = if needs_translate {
                0.18 + ((p - 0.18).max(0.0) / 0.74) * 0.52
            } else {
                p
            };
            on_progress(scaled.clamp(0.0, 0.90), stage);
        },
        &mut on_partial_cues,
    )?;

    if needs_translate && !raw_cues.is_empty() {
        raw_cues = run_pipeline_translation(
            req,
            raw_cues,
            plan.threads_per_worker.max(4),
            &mut on_progress,
            &mut on_partial_cues,
        )?;
    }

    on_progress(0.92, "Merapikan & menulis berkas subtitle...");
    let cleaned = clean_cues(raw_cues, DEFAULT_MAX_LINE_CHARS);
    let content = serialize(&cleaned, req.format);
    write_subtitle_no_overwrite(&req.output_path, content.as_bytes())?;
    persist_job_if_configured(req, storage);

    on_progress(1.0, "Selesai");
    // `temp_wav` otomatis dihapus saat keluar dari scope ini (RAII Drop).
    Ok(cleaned)
}

fn run_pipeline_translation(
    req: &SubtitlePipelineRequest,
    raw_cues: Vec<SubtitleCue>,
    threads: u16,
    on_progress: &mut dyn FnMut(f32, &str),
    on_partial_cues: &mut dyn FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    let gguf = req
        .translator_model_path
        .as_deref()
        .ok_or_else(|| "Model terjemahan GGUF belum dipilih untuk mode Translasi".to_string())?;
    let raw_cues = clean_cues(raw_cues, DEFAULT_MAX_LINE_CHARS);
    if let Some(ref transcript_path) = req.transcript_output_path {
        let orig_bytes = serialize(&raw_cues, req.format);
        write_subtitle_no_overwrite(transcript_path, orig_bytes.as_bytes())?;
    }
    let detected_lang = req
        .translate_source_lang
        .as_deref()
        .or(req.language.as_deref())
        .or_else(|| detect_cues_language(&raw_cues));
    let target_upper = req.translate_target_lang.to_ascii_uppercase();
    on_progress(
        0.72,
        &format!("Memuat model translasi ke {target_upper}..."),
    );
    translate_cues(
        raw_cues,
        &TranslateOptions {
            model_path: gguf,
            style: req.translation_style,
            source_lang: detected_lang,
            target_lang: &req.translate_target_lang,
            threads,
            prefer_gpu: req.backend != ComputeBackend::Cpu { threads: 0 },
        },
        &req.cancel,
        |done, total, partial| {
            let frac = (done as f32) / (total.max(1) as f32);
            on_progress(
                0.72 + frac * 0.20,
                &format!("Menerjemahkan ke {target_upper} ({done}/{total} batch)..."),
            );
            let cleaned_partial = clean_cues(partial.to_vec(), DEFAULT_MAX_LINE_CHARS);
            on_partial_cues(&cleaned_partial);
        },
    )
}

fn resolve_dynamic_plan(req: &SubtitlePipelineRequest, wav_path: &Path) -> ExecutionPlan {
    let audio_bytes = fs::metadata(wav_path).map(|m| m.len()).unwrap_or(0);
    let audio_secs = audio_bytes.saturating_sub(44) / WAV_16K_MONO_BYTES_PER_SEC;
    let model_mb = fs::metadata(&req.model_path)
        .map(|m| (m.len() / (1024 * 1024)).max(1))
        .unwrap_or(150);
    let cli_dir = locate_whisper_cli().and_then(|p| p.parent().map(Path::to_path_buf));
    let profile = detect_hardware_profile(cli_dir.as_deref());
    let plan = plan_execution(
        &profile,
        req.backend,
        req.user_threads,
        model_mb,
        audio_secs,
    );
    apply_segment_override(plan, req.segment_secs)
}

#[cfg(test)]
fn transcribe_wav_in_chunks(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    wav_path: &Path,
    plan: &ExecutionPlan,
    vad_model_path: Option<&Path>,
    on_progress: &mut dyn FnMut(f32, &str),
    on_partial_cues: &mut dyn FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    transcribe_wav_with_envelope(
        req,
        engine,
        wav_path,
        plan,
        vad_model_path,
        None,
        on_progress,
        on_partial_cues,
    )
}

#[allow(clippy::too_many_arguments)]
fn transcribe_wav_with_envelope(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    wav_path: &Path,
    plan: &ExecutionPlan,
    vad_model_path: Option<&Path>,
    envelope: Option<&SpeechEnvelope>,
    on_progress: &mut dyn FnMut(f32, &str),
    on_partial_cues: &mut dyn FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    let chunks =
        split_wav_16k_mono_chunks_smart(wav_path, plan.chunk_secs, envelope).unwrap_or_default();
    if !chunks.is_empty() {
        return transcribe_parallel_chunks(
            req,
            engine,
            chunks,
            plan,
            vad_model_path,
            envelope,
            on_progress,
            on_partial_cues,
        );
    }
    if is_pcm_wav_silent(wav_path) {
        on_partial_cues(&[]);
        return Ok(Vec::new());
    }
    let stage = format!("Mentranskripsi ({})...", plan.device_summary);
    on_progress(0.25, &stage);
    let tx_req = build_tx_request(req, wav_path.to_path_buf(), plan, vad_model_path);
    let mut raw = engine
        .transcribe(&tx_req, &mut |p| {
            on_progress(0.25 + p.clamp(0.0, 1.0) * 0.65, &stage);
        })
        .map_err(|e| e.to_string())?;
    if let Some(env) = envelope {
        raw = env.trim_cues(raw);
    }
    let partial = clean_cues(raw.clone(), DEFAULT_MAX_LINE_CHARS);
    on_partial_cues(&partial);
    Ok(raw)
}

#[allow(clippy::too_many_arguments)]
fn transcribe_parallel_chunks(
    req: &SubtitlePipelineRequest,
    engine: &dyn TranscriptionEngine,
    chunks: Vec<crate::infra::audio_extract::WavChunk>,
    plan: &ExecutionPlan,
    vad_model_path: Option<&Path>,
    envelope: Option<&SpeechEnvelope>,
    on_progress: &mut dyn FnMut(f32, &str),
    on_partial_cues: &mut dyn FnMut(&[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    let total = chunks.len();
    let offsets: Vec<u64> = chunks.iter().map(|c| c.offset_ms).collect();
    let batch_req = build_batch_request(req, &chunks, plan, vad_model_path);

    on_progress(
        0.20,
        &format!(
            "{} · memuat model ({} worker)...",
            plan.device_summary,
            plan.workers.min(total)
        ),
    );
    let mut accumulated = Vec::new();
    let mut slots: Vec<Option<Vec<SubtitleCue>>> = vec![None; total];
    let mut next_emit = 0usize;
    let mut done_count = 0usize;

    engine
        .transcribe_batch(&batch_req, &mut |ev| match ev {
            BatchEvent::Stage(msg) => {
                let frac = done_count as f32 / total.max(1) as f32;
                on_progress(0.20 + frac * 0.70, &msg);
            }
            BatchEvent::ChunkDone {
                index: idx,
                total: total_chunks,
                cues: chunk_cues,
            } => {
                done_count += 1;
                if idx < slots.len() {
                    slots[idx] = Some(chunk_cues);
                }
                let frac = done_count as f32 / total_chunks.max(1) as f32;
                on_progress(
                    0.20 + frac * 0.70,
                    &format!(
                        "{} · selesai {done_count}/{total_chunks} segmen",
                        plan.device_summary
                    ),
                );
                if flush_ready_slots(
                    &mut slots,
                    &offsets,
                    &mut next_emit,
                    &mut accumulated,
                    envelope,
                ) {
                    let partial = clean_cues(accumulated.clone(), DEFAULT_MAX_LINE_CHARS);
                    on_partial_cues(&partial);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    drop(chunks);
    Ok(accumulated)
}

fn build_batch_request(
    req: &SubtitlePipelineRequest,
    chunks: &[crate::infra::audio_extract::WavChunk],
    plan: &ExecutionPlan,
    vad_model_path: Option<&Path>,
) -> BatchTranscriptionRequest {
    let batch_inputs = chunks
        .iter()
        .enumerate()
        .map(|(index, c)| ChunkInput {
            index,
            wav_16k_path: c.file.path().to_path_buf(),
            offset_ms: c.offset_ms,
            duration_ms: c.duration_ms,
        })
        .collect();
    BatchTranscriptionRequest {
        chunks: batch_inputs,
        model_path: req.model_path.clone(),
        language: req.language.clone(),
        task: SubtitleTask::Transcribe,
        decoding_mode: req.decoding_mode,
        vad_model_path: vad_model_path.map(Path::to_path_buf),
        plan: plan.clone(),
        cancel: Arc::clone(&req.cancel),
    }
}

fn flush_ready_slots(
    slots: &mut [Option<Vec<SubtitleCue>>],
    offsets: &[u64],
    next_emit: &mut usize,
    accumulated: &mut Vec<SubtitleCue>,
    envelope: Option<&SpeechEnvelope>,
) -> bool {
    let mut advanced = false;
    while *next_emit < slots.len()
        && let Some(cues) = slots[*next_emit].take()
    {
        if let Some(env) = envelope {
            let mut shifted_raw = Vec::new();
            append_shifted_cues(&mut shifted_raw, cues, offsets[*next_emit]);
            let trimmed = env.trim_cues(shifted_raw);
            append_shifted_cues(accumulated, trimmed, 0);
        } else {
            append_shifted_cues(accumulated, cues, offsets[*next_emit]);
        }
        *next_emit += 1;
        advanced = true;
    }
    advanced
}

fn build_tx_request(
    req: &SubtitlePipelineRequest,
    wav_16k_path: PathBuf,
    plan: &ExecutionPlan,
    vad_model_path: Option<&Path>,
) -> TranscriptionRequest {
    TranscriptionRequest {
        wav_16k_path,
        model_path: req.model_path.clone(),
        language: req.language.clone(),
        task: SubtitleTask::Transcribe,
        backend: if plan.use_gpu {
            ComputeBackend::Gpu
        } else {
            ComputeBackend::Cpu {
                threads: plan.threads_per_worker,
            }
        },
        decoding_mode: req.decoding_mode,
        vad_model_path: vad_model_path.map(Path::to_path_buf),
        use_gpu: plan.use_gpu,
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

/// Memastikan path baru tidak menimpa berkas yang sudah ada (`nama.srt` -> `nama (1).srt`, dst.).
#[must_use]
pub fn resolve_unique_output_path(candidate: &Path) -> PathBuf {
    if !candidate.exists() {
        return candidate.to_path_buf();
    }
    let stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("subtitle");
    let ext = candidate.extension().and_then(|e| e.to_str());
    for n in 1..10_000 {
        let name = match ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let next = candidate.with_file_name(name);
        if !next.exists() {
            return next;
        }
    }
    candidate.to_path_buf()
}

/// Menulis berkas subtitle baru tanpa pernah menimpa berkas yang sudah ada di folder.
pub fn write_subtitle_no_overwrite(target: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let dest = resolve_unique_output_path(target);
    write_subtitle_atomic(&dest, bytes)?;
    Ok(dest)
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
#[path = "subtitle_service_tests.rs"]
mod tests;
