//! Implementasi trait `TranscriptionEngine` (Plan 17) memakai sidecar resmi `whisper-cli.exe`
//! (`whisper.cpp`) agar build Windows tetap ringan tanpa memerlukan LLVM/libclang.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{RwLock, atomic::Ordering, mpsc},
    thread,
    time::Duration,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::domain::subtitle::{
    ComputeBackend, DecodingMode, SubtitleCue, SubtitleTask,
    engine::{
        BatchEvent, BatchTranscriptionRequest, EngineError, TranscriptionEngine,
        TranscriptionRequest,
    },
    format::parse_timestamp,
    planner::{ExecutionPlan, plan_execution},
};

use super::{
    hardware_probe::detect_hardware_profile,
    whisper_server::{locate_whisper_server, run_parallel_cli_batch, run_parallel_server_batch},
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
static MANAGED_WHISPER_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_managed_whisper_dir(dir: PathBuf) {
    if let Ok(mut g) = MANAGED_WHISPER_DIR.write() {
        *g = Some(dir);
    }
}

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
        let plan = self.resolve_execution_plan(requested, 0, 150, 0);
        if plan.use_gpu {
            ComputeBackend::Gpu
        } else {
            ComputeBackend::Cpu {
                threads: plan.threads_per_worker,
            }
        }
    }

    /// Menyusun rencana eksekusi dinamis sesuai CPU, RAM, dan sidecar GPU/server yang terpasang.
    #[must_use]
    pub fn resolve_execution_plan(
        &mut self,
        requested: ComputeBackend,
        user_threads: u16,
        model_size_mb: u64,
        audio_duration_secs: u64,
    ) -> ExecutionPlan {
        let cli_dir = locate_whisper_cli().and_then(|p| p.parent().map(Path::to_path_buf));
        let profile = detect_hardware_profile(cli_dir.as_deref());
        let plan = plan_execution(
            &profile,
            requested,
            user_threads,
            model_size_mb,
            audio_duration_secs,
        );
        self.fallback_warning = plan.fallback_warning.clone();
        plan
    }
}

fn default_threads() -> u16 {
    thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8) as u16)
        .unwrap_or(4)
}

#[must_use]
pub fn locate_whisper_cli() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(
            dir.join("vendor")
                .join("whisper")
                .join("Release")
                .join(exe_name),
        );
        candidates.push(dir.join("whisper").join("Release").join(exe_name));
        candidates.push(dir.join("whisper").join(exe_name));
        candidates.push(dir.join(exe_name));
    }
    if let Ok(g) = MANAGED_WHISPER_DIR.read()
        && let Some(dir) = g.as_ref()
    {
        candidates.push(dir.join(exe_name));
    }
    candidates.push(PathBuf::from("vendor/whisper/Release").join(exe_name));
    candidates.push(PathBuf::from("vendor/whisper").join(exe_name));

    for c in candidates {
        if c.is_file() {
            return Some(c);
        }
    }
    Some(PathBuf::from(exe_name)).filter(|p| {
        let mut cmd = Command::new(p);
        cmd.arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.status().is_ok()
    })
}

#[must_use]
pub fn parse_whisper_progress(line: &str) -> Option<f32> {
    let (_, rest) = line.split_once("progress =")?;
    let pct_str = rest.trim().strip_suffix('%')?.trim();
    let val: f32 = pct_str.parse().ok()?;
    Some((val / 100.0).clamp(0.0, 1.0))
}

impl TranscriptionEngine for WhisperEngine {
    fn backend_name(&self) -> &'static str {
        "whisper-cpp-cli"
    }

    fn transcribe(
        &self,
        req: &TranscriptionRequest,
        on_progress: &mut dyn FnMut(f32),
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
        let bin = locate_whisper_cli().ok_or_else(|| {
            EngineError::Failed("whisper-cli.exe belum tersedia di vendor/whisper/Release".into())
        })?;

        let threads = match req.backend {
            ComputeBackend::Cpu { threads } => usize::from(threads.max(1)),
            ComputeBackend::Auto | ComputeBackend::Gpu => usize::from(default_threads()),
        };
        let prefix = temp_output_prefix();
        let srt_path = prefix.with_extension("srt");
        let mut cmd = build_whisper_command(&bin, req, &prefix, threads);
        let mut child = cmd
            .spawn()
            .map_err(|e| EngineError::Failed(format!("gagal menjalankan whisper-cli: {e}")))?;
        let status = wait_for_whisper(&mut child, &req.cancel, &srt_path, on_progress)?;
        if !status.0.success() {
            cleanup_temp(&srt_path);
            let detail = status
                .1
                .unwrap_or_else(|| format!("kode keluar {:?}", status.0.code()));
            return Err(EngineError::Failed(format!("whisper-cli gagal: {detail}")));
        }

        let content = fs::read_to_string(&srt_path).map_err(|e| {
            cleanup_temp(&srt_path);
            EngineError::Failed(format!("gagal membaca output SRT whisper: {e}"))
        })?;
        cleanup_temp(&srt_path);
        Ok(parse_whisper_srt(&content))
    }

    fn transcribe_batch(
        &self,
        req: &BatchTranscriptionRequest,
        on_event: &mut dyn FnMut(BatchEvent),
    ) -> Result<(), EngineError> {
        if req.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Canceled);
        }
        if !req.model_path.is_file() {
            return Err(EngineError::ModelMissing(
                req.model_path.display().to_string(),
            ));
        }
        if req.plan.prefer_server
            && let Some(server_bin) = locate_whisper_server()
        {
            return run_parallel_server_batch(&server_bin, req, on_event);
        }
        run_parallel_cli_batch(self, req, on_event)
    }
}

fn build_whisper_command(
    bin: &Path,
    req: &TranscriptionRequest,
    prefix: &Path,
    threads: usize,
) -> Command {
    let lang = req.language.as_deref().unwrap_or("auto");
    let mut cmd = Command::new(bin);
    cmd.arg("-m")
        .arg(&req.model_path)
        .arg("-f")
        .arg(&req.wav_16k_path)
        .arg("-l")
        .arg(lang)
        .arg("-t")
        .arg(threads.to_string())
        .arg("-osrt")
        .arg("-of")
        .arg(prefix)
        .arg("-pp")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match req.decoding_mode {
        DecodingMode::Fast => {
            cmd.args(["-bs", "3", "-bo", "3", "-et", "2.2", "-nth", "0.55"]);
        }
        DecodingMode::Accurate => {
            cmd.args(["-bs", "5", "-bo", "5", "-et", "2.2", "-nth", "0.55"]);
        }
    }
    if req.task == SubtitleTask::TranslateToEnglish {
        cmd.arg("-tr");
    }
    if lang == "ja" {
        cmd.args(["-mc", "0", "-sns"]);
    }
    if !req.use_gpu {
        cmd.arg("-ng");
    }
    // Sengaja tidak meneruskan `--vad` ke `whisper.cpp b5907` karena pemetaan timestamp VAD internal
    // sering meregangkan cue hingga puluhan detik; deteksi jeda ditangani oleh `SpeechEnvelope`.
    let _ = &req.vad_model_path;
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn wait_for_whisper(
    child: &mut std::process::Child,
    cancel: &std::sync::atomic::AtomicBool,
    srt_path: &Path,
    on_progress: &mut dyn FnMut(f32),
) -> Result<(std::process::ExitStatus, Option<String>), EngineError> {
    let (tx, rx) = mpsc::channel::<(Option<f32>, Option<String>)>();
    let reader = child.stderr.take().map(|stderr| {
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(p) = parse_whisper_progress(&line) {
                    let _ = tx.send((Some(p), None));
                } else if line.to_ascii_lowercase().contains("error") {
                    let _ = tx.send((None, Some(line)));
                }
            }
        })
    });

    let mut last_err = None;
    let status = loop {
        drain_whisper_events(&rx, on_progress, &mut last_err);
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = reader {
                let _ = h.join();
            }
            cleanup_temp(srt_path);
            return Err(EngineError::Canceled);
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => thread::sleep(Duration::from_millis(80)),
            Err(e) => {
                let _ = child.kill();
                cleanup_temp(srt_path);
                return Err(EngineError::Failed(e.to_string()));
            }
        }
    };
    if let Some(h) = reader {
        let _ = h.join();
    }
    drain_whisper_events(&rx, on_progress, &mut last_err);
    Ok((status, last_err))
}

fn drain_whisper_events(
    rx: &mpsc::Receiver<(Option<f32>, Option<String>)>,
    on_progress: &mut dyn FnMut(f32),
    last_err: &mut Option<String>,
) {
    while let Ok((prog, err_line)) = rx.try_recv() {
        if let Some(p) = prog {
            on_progress(p);
        }
        if let Some(e) = err_line {
            *last_err = Some(e);
        }
    }
}

pub fn parse_whisper_srt(content: &str) -> Vec<SubtitleCue> {
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    let normalized = cleaned.replace("\r\n", "\n");
    let mut cues = Vec::new();
    let mut prev_end = 0u64;

    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(ts_pos) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let Some((raw_start, raw_end)) = lines[ts_pos].split_once("-->") else {
            continue;
        };
        let (Ok(mut start_ms), Ok(end_ms)) = (
            parse_timestamp(raw_start),
            parse_timestamp(raw_end.split_whitespace().next().unwrap_or("")),
        ) else {
            continue;
        };
        let text = lines[ts_pos + 1..].join("\n").trim().to_string();
        if text.is_empty() || end_ms <= start_ms {
            continue;
        }
        if start_ms < prev_end {
            start_ms = prev_end;
            if end_ms <= start_ms {
                continue;
            }
        }
        prev_end = end_ms;
        cues.push(SubtitleCue {
            index: cues.len() + 1,
            start_ms,
            end_ms,
            text,
        });
    }
    cues
}

fn temp_output_prefix() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("mplay_whisper_{}_{stamp}", std::process::id()))
}

fn cleanup_temp(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::AtomicBool};

    #[test]
    fn falls_back_from_auto_to_cpu_and_validates_paths() {
        let mut engine = WhisperEngine::new();
        assert!(matches!(
            engine.resolve_backend(ComputeBackend::Auto),
            ComputeBackend::Cpu { .. }
        ));
        assert!(engine.last_fallback_warning().is_some());

        let req = TranscriptionRequest {
            wav_16k_path: PathBuf::from("tidak_ada.wav"),
            model_path: PathBuf::from("tidak_ada.bin"),
            language: Some("id".into()),
            task: SubtitleTask::Transcribe,
            backend: ComputeBackend::Auto,
            decoding_mode: DecodingMode::Fast,
            vad_model_path: None,
            use_gpu: false,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        assert!(matches!(
            engine.transcribe(&req, &mut |_| {}),
            Err(EngineError::ModelMissing(_))
        ));
    }

    #[test]
    fn parses_whisper_progress_lines() {
        assert_eq!(
            parse_whisper_progress("whisper_print_progress_callback: progress =  35%"),
            Some(0.35)
        );
        assert_eq!(
            parse_whisper_progress("whisper_print_progress_callback: progress = 100%"),
            Some(1.0)
        );
        assert_eq!(parse_whisper_progress("info: unrelated line"), None);
    }

    #[test]
    fn parses_whisper_srt_tolerating_degenerate_and_overlapping_cues() {
        let raw = "\u{feff}1\n00:00:01,000 --> 00:00:01,000\nNol\n\n\
                   2\n00:00:02,000 --> 00:00:05,000\nHalo dunia\n\n\
                   3\n00:00:04,500 --> 00:00:07,000\nLanjut\n\n\
                   4\n00:00:09,000 --> 00:00:08,000\nTerbalik\n";
        let cues = parse_whisper_srt(raw);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].index, 1);
        assert_eq!(cues[0].start_ms, 2_000);
        assert_eq!(cues[0].end_ms, 5_000);
        assert_eq!(cues[0].text, "Halo dunia");
        assert_eq!(cues[1].index, 2);
        assert_eq!(cues[1].start_ms, 5_000);
        assert_eq!(cues[1].end_ms, 7_000);
        assert_eq!(cues[1].text, "Lanjut");
    }
}
