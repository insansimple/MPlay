use super::*;
use crate::domain::subtitle::{engine::EngineError, format::parse};
use crate::infra::ffmpeg::locate_ffmpeg_paths;
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn write_pcm_wav(path: &Path, secs: u32, sample_val: i16) {
    use std::io::{BufWriter, Write};
    let total_bytes = secs * 32_000;
    let mut f = BufWriter::new(fs::File::create(path).unwrap());
    f.write_all(b"RIFF").unwrap();
    f.write_all(&(total_bytes + 36).to_le_bytes()).unwrap();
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
    let sample_bytes = sample_val.to_le_bytes();
    let buf = sample_bytes.repeat(16_000);
    for _ in 0..secs {
        f.write_all(&buf).unwrap();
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
        transcript_output_path: None,
        model_id: "tiny".into(),
        model_path: dir.join("dummy.bin"),
        language: Some("id".into()),
        task: SubtitleTask::Transcribe,
        translate_source_lang: None,
        translate_target_lang: "id".into(),
        translation_style: TranslationStyle::default(),
        translator_model_path: None,
        format: SubtitleFormat::Srt,
        audio_track_index: None,
        backend: ComputeBackend::Auto,
        decoding_mode: DecodingMode::Fast,
        user_threads: 0,
        segment_secs: None,
        execution_plan: Some(ExecutionPlan {
            use_gpu: false,
            workers: 1,
            threads_per_worker: 2,
            chunk_secs: 120,
            prefer_server: false,
            device_summary: "Mock CPU".into(),
            fallback_warning: None,
        }),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let mut last_pct = 0.0f32;
    let mut emitted = Vec::new();
    let cues = run_subtitle_pipeline_streaming(
        &req,
        &MockEngine,
        None,
        |p, _| last_pct = p,
        |partial| emitted = partial.to_vec(),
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

    let wav = dir.join("long_250s.wav");
    write_pcm_wav(&wav, 250, 1_500);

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

    let plan = ExecutionPlan {
        use_gpu: false,
        workers: 1,
        threads_per_worker: 2,
        chunk_secs: 120,
        prefer_server: false,
        device_summary: "Mock CPU".into(),
        fallback_warning: None,
    };
    let req = SubtitlePipelineRequest {
        input_path: wav.clone(),
        output_path: dir.join("out.srt"),
        transcript_output_path: None,
        model_id: "tiny".into(),
        model_path: dir.join("dummy.bin"),
        language: None,
        task: SubtitleTask::Transcribe,
        translate_source_lang: None,
        translate_target_lang: "id".into(),
        translation_style: TranslationStyle::default(),
        translator_model_path: None,
        format: SubtitleFormat::Srt,
        audio_track_index: None,
        backend: ComputeBackend::Cpu { threads: 2 },
        decoding_mode: DecodingMode::Fast,
        user_threads: 2,
        segment_secs: None,
        execution_plan: Some(plan.clone()),
        cancel: Arc::new(AtomicBool::new(false)),
    };

    let mut snapshots = Vec::new();
    let mock = ChunkedMock {
        call: AtomicUsize::new(0),
    };
    let raw = transcribe_wav_in_chunks(
        &req,
        &mock,
        &wav,
        &plan,
        None,
        &mut |_, _| {},
        &mut |partial| snapshots.push(partial.to_vec()),
    )
    .unwrap();

    assert_eq!(snapshots.len(), 3);
    assert_eq!(snapshots[0][0].start_ms, 1_000);
    assert_eq!(snapshots[1][1].start_ms, 121_000);
    assert_eq!(snapshots[2][2].start_ms, 241_000);
    assert_eq!(raw.len(), 3);
    let _ = fs::remove_dir_all(&dir);
}

struct OutOfOrderMock;

impl TranscriptionEngine for OutOfOrderMock {
    fn backend_name(&self) -> &'static str {
        "ooo-mock"
    }
    fn transcribe(
        &self,
        _req: &TranscriptionRequest,
        _on_progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<SubtitleCue>, EngineError> {
        Ok(Vec::new())
    }
    fn transcribe_batch(
        &self,
        req: &BatchTranscriptionRequest,
        on_event: &mut dyn FnMut(BatchEvent),
    ) -> Result<(), EngineError> {
        let total = req.chunks.len();
        // Simulasikan worker menyelesaikan segmen secara terbalik (2, 1, 0).
        for idx in (0..total).rev() {
            on_event(BatchEvent::ChunkDone {
                index: idx,
                total,
                cues: vec![SubtitleCue {
                    index: 1,
                    start_ms: 500,
                    end_ms: 2_500,
                    text: format!("Segmen {idx}"),
                }],
            });
        }
        Ok(())
    }
}

#[test]
fn out_of_order_parallel_chunks_assemble_monotonically() {
    let dir = std::env::temp_dir().join(format!("mplay_sub_ooo_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("parallel_250s.wav");
    write_pcm_wav(&wav, 250, 1_200);

    let plan = ExecutionPlan {
        use_gpu: false,
        workers: 2,
        threads_per_worker: 2,
        chunk_secs: 120,
        prefer_server: true,
        device_summary: "Mock Paralel".into(),
        fallback_warning: None,
    };
    let req = SubtitlePipelineRequest {
        input_path: wav.clone(),
        output_path: dir.join("out.srt"),
        transcript_output_path: None,
        model_id: "tiny".into(),
        model_path: dir.join("dummy.bin"),
        language: Some("id".into()),
        task: SubtitleTask::Transcribe,
        translate_source_lang: None,
        translate_target_lang: "id".into(),
        translation_style: TranslationStyle::default(),
        translator_model_path: None,
        format: SubtitleFormat::Srt,
        audio_track_index: None,
        backend: ComputeBackend::Auto,
        decoding_mode: DecodingMode::Fast,
        user_threads: 0,
        segment_secs: None,
        execution_plan: Some(plan.clone()),
        cancel: Arc::new(AtomicBool::new(false)),
    };

    let mut snapshots = Vec::new();
    let raw = transcribe_wav_in_chunks(
        &req,
        &OutOfOrderMock,
        &wav,
        &plan,
        None,
        &mut |_, _| {},
        &mut |partial| snapshots.push(partial.to_vec()),
    )
    .unwrap();

    // Preview hanya maju ketika prefix berurutan (saat idx=0 selesai).
    assert_eq!(snapshots.len(), 1);
    assert_eq!(raw.len(), 3);
    assert_eq!(raw[0].text, "Segmen 0");
    assert_eq!(raw[1].start_ms, 120_500);
    assert_eq!(raw[2].start_ms, 240_500);
    let _ = fs::remove_dir_all(&dir);
}

fn extract_sample_wav_clip(ffmpeg: &Path, ss: &str, out: &Path) {
    let ok = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", ss])
        .args(["-t", "10", "-i", "video_samples/Video.mp4"])
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(out)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[test]
#[ignore = "menguji whisper-server.exe + reqwest nyata pada cuplikan Video.mp4"]
fn live_whisper_server_batch_smoke() {
    let Some(server_bin) = crate::infra::whisper_server::locate_whisper_server() else {
        panic!("whisper-server tidak ditemukan");
    };
    let Ok(paths) = locate_ffmpeg_paths(None) else {
        panic!("ffmpeg tidak ditemukan");
    };
    let model = PathBuf::from("models/ggml-small.bin");
    let vad = PathBuf::from("models/ggml-silero-v6.2.0.bin");
    assert!(model.is_file());

    let dir = std::env::temp_dir().join(format!("mplay_live_ws_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let wav0 = dir.join("c0.wav");
    let wav1 = dir.join("c1.wav");
    extract_sample_wav_clip(&paths.ffmpeg, "0", &wav0);
    extract_sample_wav_clip(&paths.ffmpeg, "10", &wav1);

    let req = BatchTranscriptionRequest {
        chunks: vec![
            ChunkInput {
                index: 0,
                wav_16k_path: wav0,
                offset_ms: 0,
                duration_ms: 10_000,
            },
            ChunkInput {
                index: 1,
                wav_16k_path: wav1,
                offset_ms: 10_000,
                duration_ms: 10_000,
            },
        ],
        model_path: model,
        language: Some("id".into()),
        task: SubtitleTask::Transcribe,
        decoding_mode: DecodingMode::Fast,
        vad_model_path: vad.is_file().then_some(vad),
        plan: ExecutionPlan {
            use_gpu: false,
            workers: 2,
            threads_per_worker: 2,
            chunk_secs: 300,
            prefer_server: true,
            device_summary: "Smoke".into(),
            fallback_warning: None,
        },
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let mut got = Vec::new();
    crate::infra::whisper_server::run_parallel_server_batch(&server_bin, &req, &mut |ev| {
        if let BatchEvent::ChunkDone { index, total, cues } = ev {
            got.push((index, total, cues.len()));
        }
    })
    .unwrap();
    assert_eq!(got.len(), 2);
    assert!(got.iter().any(|(_, _, n)| *n > 0));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unique_output_path_never_overwrites_existing_files() {
    let dir = std::env::temp_dir().join(format!("mplay_sub_uniq_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let base = dir.join("Film.srt");
    assert_eq!(resolve_unique_output_path(&base), base);
    fs::write(&base, "existing original").unwrap();

    let next_1 = resolve_unique_output_path(&base);
    assert_eq!(next_1, dir.join("Film (1).srt"));
    let written = write_subtitle_no_overwrite(&base, b"new copy").unwrap();
    assert_eq!(written, dir.join("Film (1).srt"));
    assert_eq!(fs::read_to_string(&base).unwrap(), "existing original");
    assert_eq!(fs::read_to_string(&written).unwrap(), "new copy");

    let tr_base = dir.join("Film.id.srt");
    fs::write(&tr_base, "existing translated").unwrap();
    let tr_next = write_subtitle_no_overwrite(&tr_base, b"new id copy").unwrap();
    assert_eq!(tr_next, dir.join("Film.id (1).srt"));
    assert_eq!(fs::read_to_string(&tr_base).unwrap(), "existing translated");

    let (out_dual, orig_dual) = super::super::subtitle_translate::resolve_generation_paths(
        &dir.join("Film.mp4"),
        SubtitleFormat::Srt,
        true,
        "id",
    );
    assert_eq!(orig_dual, Some(dir.join("Film (2).srt")));
    assert_eq!(out_dual, dir.join("Film.id (2).srt"));
    let _ = fs::remove_dir_all(&dir);
}
