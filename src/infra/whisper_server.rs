//! Worker pool paralel `whisper-server.exe` (keep-alive model di RAM/VRAM) dan fallback
//! paralel `whisper-cli.exe` agar transkripsi video panjang tidak memuat ulang model puluhan kali.

use std::{
    collections::VecDeque,
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use reqwest::{blocking::Client, header::CONTENT_TYPE};

use crate::domain::subtitle::{
    ComputeBackend, DecodingMode, SubtitleCue, SubtitleTask,
    engine::{
        BatchEvent, BatchTranscriptionRequest, ChunkInput, EngineError, TranscriptionEngine,
        TranscriptionRequest,
    },
};

use super::{
    whisper::{locate_whisper_cli, parse_whisper_srt},
    whisper_vad::is_pcm_wav_silent,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SERVER_STARTUP_TIMEOUT: Duration = Duration::from_secs(45);
const CHUNK_HTTP_TIMEOUT: Duration = Duration::from_secs(1_500);

#[must_use]
pub fn locate_whisper_server() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "whisper-server.exe"
    } else {
        "whisper-server"
    };
    locate_whisper_cli()
        .and_then(|cli| cli.parent().map(|d| d.join(exe_name)))
        .filter(|p| p.is_file())
}

type ChildRegistry = Arc<Mutex<Vec<Arc<Mutex<Option<Child>>>>>>;

struct ServerWorker {
    child: Arc<Mutex<Option<Child>>>,
    port: u16,
    client: Client,
}

impl Drop for ServerWorker {
    fn drop(&mut self) {
        kill_child_slot(&self.child);
    }
}

impl ServerWorker {
    fn spawn(
        bin: &Path,
        req: &BatchTranscriptionRequest,
        registry: &ChildRegistry,
    ) -> Result<Self, EngineError> {
        let port = allocate_loopback_port()?;
        let mut cmd = build_server_command(bin, req, port);
        let child = cmd
            .spawn()
            .map_err(|e| EngineError::Failed(format!("gagal menjalankan whisper-server: {e}")))?;
        let slot = Arc::new(Mutex::new(Some(child)));
        if let Ok(mut reg) = registry.lock() {
            reg.push(Arc::clone(&slot));
        }

        let client = Client::builder()
            .timeout(CHUNK_HTTP_TIMEOUT)
            .build()
            .map_err(|e| EngineError::Failed(format!("gagal membuat client HTTP: {e}")))?;

        let worker = Self {
            child: slot,
            port,
            client,
        };
        worker.wait_ready(&req.cancel)?;
        Ok(worker)
    }

    fn wait_ready(&self, cancel: &AtomicBool) -> Result<(), EngineError> {
        let probe_client = Client::builder()
            .timeout(Duration::from_millis(500))
            .build()
            .map_err(|e| EngineError::Failed(e.to_string()))?;
        let url = format!("http://127.0.0.1:{}/", self.port);
        let deadline = Instant::now() + SERVER_STARTUP_TIMEOUT;

        while Instant::now() < deadline {
            if cancel.load(Ordering::SeqCst) {
                return Err(EngineError::Canceled);
            }
            if let Ok(mut g) = self.child.lock()
                && let Some(ch) = g.as_mut()
                && let Ok(Some(st)) = ch.try_wait()
            {
                return Err(EngineError::Failed(format!(
                    "whisper-server berhenti lebih awal (kode {:?})",
                    st.code()
                )));
            }
            if probe_client
                .get(&url)
                .send()
                .is_ok_and(|r| r.status().is_success())
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(EngineError::Failed(
            "whisper-server timeout saat memuat model ke memori".into(),
        ))
    }

    fn transcribe_chunk(
        &self,
        wav_path: &Path,
        req: &BatchTranscriptionRequest,
    ) -> Result<Vec<SubtitleCue>, EngineError> {
        if req.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Canceled);
        }
        let wav_bytes = fs::read(wav_path)
            .map_err(|e| EngineError::AudioInvalid(format!("gagal membaca chunk WAV: {e}")))?;
        let boundary = format!("----mplayWhisperBoundary{}", self.port);
        let body = build_multipart_body(&boundary, &wav_bytes, req);
        let url = format!("http://127.0.0.1:{}/inference", self.port);

        let resp = self
            .client
            .post(&url)
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()
            .map_err(|e| {
                if req.cancel.load(Ordering::SeqCst) {
                    EngineError::Canceled
                } else {
                    EngineError::Failed(format!("gagal memanggil whisper-server: {e}"))
                }
            })?;

        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let msg = resp.text().unwrap_or_default();
            return Err(EngineError::Failed(format!(
                "whisper-server HTTP {code}: {msg}"
            )));
        }
        let srt = resp
            .text()
            .map_err(|e| EngineError::Failed(format!("gagal membaca respon server: {e}")))?;
        Ok(parse_whisper_srt(&srt))
    }
}

pub fn run_parallel_server_batch(
    server_bin: &Path,
    req: &BatchTranscriptionRequest,
    on_event: &mut dyn FnMut(BatchEvent),
) -> Result<(), EngineError> {
    if req.chunks.is_empty() {
        return Ok(());
    }
    let total = req.chunks.len();
    let workers = req.plan.workers.min(total).max(1);
    let queue: Mutex<VecDeque<ChunkInput>> = Mutex::new(req.chunks.iter().cloned().collect());
    let first_err: Mutex<Option<EngineError>> = Mutex::new(None);
    let registry: ChildRegistry = Arc::new(Mutex::new(Vec::new()));
    let finished = Arc::new(AtomicBool::new(false));
    let announced = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<BatchEvent>();

    thread::scope(|scope| {
        let cancel_ref = &req.cancel;
        let reg_watch = Arc::clone(&registry);
        let done_watch = Arc::clone(&finished);
        scope.spawn(move || {
            while !done_watch.load(Ordering::SeqCst) {
                if cancel_ref.load(Ordering::SeqCst) {
                    if let Ok(list) = reg_watch.lock() {
                        for slot in list.iter() {
                            kill_child_slot(slot);
                        }
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        });

        let queue_ref = &queue;
        let err_ref = &first_err;
        let reg_ref = &registry;
        for _ in 0..workers {
            let tx_w = tx.clone();
            let ann_ref = Arc::clone(&announced);
            scope.spawn(move || {
                let server = match ServerWorker::spawn(server_bin, req, reg_ref) {
                    Ok(s) => s,
                    Err(e) => {
                        record_first_err(err_ref, e);
                        return;
                    }
                };
                if !ann_ref.swap(true, Ordering::SeqCst) {
                    let _ = tx_w.send(BatchEvent::Stage(format!(
                        "{workers} worker aktif (Fast+VAD) · memproses segmen 1/{total}..."
                    )));
                }
                run_worker_queue(&req.cancel, queue_ref, err_ref, &tx_w, total, |wav_path| {
                    server.transcribe_chunk(wav_path, req)
                });
            });
        }
        drop(tx);
        for ev in rx {
            on_event(ev);
        }
        finished.store(true, Ordering::SeqCst);
    });
    finished.store(true, Ordering::SeqCst);

    finish_batch_result(&req.cancel, &first_err)
}

pub fn run_parallel_cli_batch(
    engine: &dyn TranscriptionEngine,
    req: &BatchTranscriptionRequest,
    on_event: &mut dyn FnMut(BatchEvent),
) -> Result<(), EngineError> {
    if req.chunks.is_empty() {
        return Ok(());
    }
    let total = req.chunks.len();
    let workers = req.plan.workers.min(total).max(1);
    let queue: Mutex<VecDeque<ChunkInput>> = Mutex::new(req.chunks.iter().cloned().collect());
    let first_err: Mutex<Option<EngineError>> = Mutex::new(None);
    let (tx, rx) = mpsc::channel::<BatchEvent>();

    thread::scope(|scope| {
        let queue_ref = &queue;
        let err_ref = &first_err;
        for _ in 0..workers {
            let tx_w = tx.clone();
            scope.spawn(move || {
                run_worker_queue(&req.cancel, queue_ref, err_ref, &tx_w, total, |wav| {
                    let single = single_request_from_batch(req, wav.to_path_buf());
                    engine.transcribe(&single, &mut |_| {})
                });
            });
        }
        drop(tx);
        for ev in rx {
            on_event(ev);
        }
    });

    finish_batch_result(&req.cancel, &first_err)
}

fn run_worker_queue<F>(
    cancel: &AtomicBool,
    queue: &Mutex<VecDeque<ChunkInput>>,
    first_err: &Mutex<Option<EngineError>>,
    tx: &mpsc::Sender<BatchEvent>,
    total: usize,
    mut run_chunk: F,
) where
    F: FnMut(&Path) -> Result<Vec<SubtitleCue>, EngineError>,
{
    loop {
        let failed = first_err.lock().map(|g| g.is_some()).unwrap_or(false);
        if cancel.load(Ordering::SeqCst) || failed {
            break;
        }
        let Some(chunk) = queue.lock().ok().and_then(|mut g| g.pop_front()) else {
            break;
        };
        let cues = if is_pcm_wav_silent(&chunk.wav_16k_path) {
            Vec::new()
        } else {
            match run_chunk(&chunk.wav_16k_path) {
                Ok(c) => c,
                Err(e) => {
                    record_first_err(first_err, e);
                    break;
                }
            }
        };
        let _ = tx.send(BatchEvent::ChunkDone {
            index: chunk.index,
            total,
            cues,
        });
    }
}

fn single_request_from_batch(
    req: &BatchTranscriptionRequest,
    wav_16k_path: PathBuf,
) -> TranscriptionRequest {
    let backend = if req.plan.use_gpu {
        ComputeBackend::Gpu
    } else {
        ComputeBackend::Cpu {
            threads: req.plan.threads_per_worker,
        }
    };
    TranscriptionRequest {
        wav_16k_path,
        model_path: req.model_path.clone(),
        language: req.language.clone(),
        task: req.task,
        backend,
        decoding_mode: req.decoding_mode,
        vad_model_path: req.vad_model_path.clone(),
        use_gpu: req.plan.use_gpu,
        cancel: Arc::clone(&req.cancel),
    }
}

fn finish_batch_result(
    cancel: &AtomicBool,
    first_err: &Mutex<Option<EngineError>>,
) -> Result<(), EngineError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(EngineError::Canceled);
    }
    if let Ok(mut g) = first_err.lock()
        && let Some(err) = g.take()
    {
        return Err(err);
    }
    Ok(())
}

fn build_server_command(bin: &Path, req: &BatchTranscriptionRequest, port: u16) -> Command {
    let lang = req.language.as_deref().unwrap_or("auto");
    let mut cmd = Command::new(bin);
    let threads = req.plan.threads_per_worker.max(1).to_string();
    cmd.arg("-m").arg(&req.model_path);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    cmd.args(["-t", &threads, "-l", lang]);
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
    if !req.plan.use_gpu {
        cmd.arg("-ng");
    }
    // Pemotongan jeda hening & cue ditangani oleh `SpeechEnvelope` untuk menghindari bug remap `--vad`.
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[must_use]
pub fn build_multipart_body(
    boundary: &str,
    wav_bytes: &[u8],
    req: &BatchTranscriptionRequest,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav_bytes.len() + 512);
    push_text_field(&mut body, boundary, "response_format", "srt");
    push_text_field(&mut body, boundary, "temperature", "0.0");
    if req.decoding_mode == DecodingMode::Fast {
        push_text_field(&mut body, boundary, "temperature_inc", "0.0");
    } else {
        push_text_field(&mut body, boundary, "temperature_inc", "0.2");
    }
    if let Some(lang) = req.language.as_deref() {
        push_text_field(&mut body, boundary, "language", lang);
        if lang == "ja" {
            push_text_field(
                &mut body,
                boundary,
                "prompt",
                "自然な日本語の会話です。句読点を含めて正確に書き起こします。",
            );
        }
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"chunk.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn push_text_field(buf: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    buf.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    buf.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
    );
}

fn allocate_loopback_port() -> Result<u16, EngineError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| EngineError::Failed(format!("gagal mengalokasikan port server: {e}")))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| EngineError::Failed(e.to_string()))
}

fn kill_child_slot(slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut g) = slot.lock()
        && let Some(mut ch) = g.take()
    {
        let _ = ch.kill();
        let _ = ch.wait();
    }
}

fn record_first_err(slot: &Mutex<Option<EngineError>>, err: EngineError) {
    if let Ok(mut g) = slot.lock()
        && g.is_none()
    {
        *g = Some(err);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::subtitle::planner::ExecutionPlan;

    #[test]
    fn builds_valid_multipart_payload_with_fast_and_ja_params() {
        let mut req = BatchTranscriptionRequest {
            chunks: Vec::new(),
            model_path: PathBuf::from("m.bin"),
            language: Some("id".into()),
            task: SubtitleTask::Transcribe,
            decoding_mode: DecodingMode::Fast,
            vad_model_path: None,
            plan: ExecutionPlan {
                use_gpu: false,
                workers: 2,
                threads_per_worker: 2,
                chunk_secs: 300,
                prefer_server: true,
                device_summary: "CPU".into(),
                fallback_warning: None,
            },
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let txt =
            String::from_utf8_lossy(&build_multipart_body("B123", b"RIFF", &req)).into_owned();
        assert!(txt.contains("name=\"response_format\"\r\n\r\nsrt\r\n"));
        assert!(txt.contains("name=\"temperature_inc\"\r\n\r\n0.0\r\n"));
        assert!(txt.contains("name=\"language\"\r\n\r\nid\r\n"));
        assert!(txt.contains("filename=\"chunk.wav\""));
        req.language = Some("ja".into());
        let ja_txt =
            String::from_utf8_lossy(&build_multipart_body("B123", b"RIFF", &req)).into_owned();
        assert!(ja_txt.contains("name=\"prompt\""));
    }
}
