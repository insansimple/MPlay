//! Penerjemah subtitle lokal berbasis sidecar `llama-server.exe` (`ggml-org/llama.cpp`)
//! dengan akselerasi GPU Vulkan otomatis atau fallback CPU untuk model `.gguf`.

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use reqwest::{blocking::Client, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};

use crate::domain::subtitle::{
    SubtitleCue, TranslationStyle,
    model_catalog::{TRANSLATOR_MODEL_ID, find_model, translator_catalog},
    translate::{
        DEFAULT_BATCH_ITEMS, DEFAULT_BATCH_MAX_CHARS, build_translation_prompts, chunk_cue_batches,
        collapse_excessive_word_repeats, needs_cue_retry, parse_translated_batch,
    },
};

use super::hardware_probe::detect_hardware_profile;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(90);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

static MANAGED_LLAMA_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_managed_llama_dir(dir: PathBuf) {
    if let Ok(mut g) = MANAGED_LLAMA_DIR.write() {
        *g = Some(dir);
    }
}

#[must_use]
pub fn locate_llama_server() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("vendor").join("llama").join(exe_name));
        candidates.push(dir.join("llama").join(exe_name));
        candidates.push(dir.join(exe_name));
    }
    if let Ok(g) = MANAGED_LLAMA_DIR.read()
        && let Some(dir) = g.as_ref()
    {
        candidates.push(dir.join(exe_name));
    }
    candidates.push(PathBuf::from("vendor/llama").join(exe_name));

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
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.status().is_ok()
    })
}

/// Mencari berkas model `.gguf` penerjemah di `models_dir` (prioritas 7B -> Gemma 3 4B -> 3B -> `.gguf` lain).
#[must_use]
pub fn locate_translator_model(models_dir: &Path) -> Option<PathBuf> {
    for id in [
        "qwen2.5-7b-abliterated",
        TRANSLATOR_MODEL_ID,
        "qwen2.5-3b-abliterated",
    ] {
        if let Some(spec) = find_model(id) {
            let p = models_dir.join(spec.file_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for spec in translator_catalog() {
        let p = models_dir.join(spec.file_name);
        if p.is_file() {
            return Some(p);
        }
    }
    let Ok(entries) = fs::read_dir(models_dir) else {
        return None;
    };
    entries.filter_map(Result::ok).map(|e| e.path()).find(|p| {
        p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
    })
}

#[derive(Serialize)]
struct ChatRequest {
    model: &'static str,
    messages: Vec<ChatMessage>,
    temperature: f32,
    top_p: f32,
    repeat_penalty: f32,
    repeat_last_n: u32,
    presence_penalty: f32,
    frequency_penalty: f32,
    dry_multiplier: f32,
    max_tokens: u32,
}

struct SamplingConfig {
    temperature: f32,
    repeat_penalty: f32,
    dry_multiplier: f32,
}

impl SamplingConfig {
    const NORMAL: Self = Self {
        temperature: 0.2,
        repeat_penalty: 1.12,
        dry_multiplier: 0.75,
    };

    const RETRY: Self = Self {
        temperature: 0.35,
        repeat_penalty: 1.22,
        dry_multiplier: 0.95,
    };
}

#[derive(Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: String,
}

struct LlamaServerGuard {
    child: Child,
    port: u16,
    client: Client,
}

impl Drop for LlamaServerGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl LlamaServerGuard {
    fn spawn(
        bin: &Path,
        model_path: &Path,
        threads: u16,
        use_gpu: bool,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let port = allocate_port()?;
        let ngl = if use_gpu { "99" } else { "0" };
        let mut cmd = Command::new(bin);
        cmd.arg("-m")
            .arg(model_path)
            .args(["--host", "127.0.0.1", "--port"])
            .arg(port.to_string())
            .args([
                "-c",
                "4096",
                "-ngl",
                ngl,
                "--repeat-penalty",
                "1.12",
                "--repeat-last-n",
                "128",
                "--dry-multiplier",
                "0.75",
                "--dry-allowed-length",
                "3",
                "--dry-penalty-last-n",
                "128",
                "-t",
            ])
            .arg(threads.clamp(2, 8).to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let child = cmd
            .spawn()
            .map_err(|e| format!("gagal menjalankan llama-server: {e}"))?;
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| format!("gagal membuat client HTTP terjemahan: {e}"))?;
        let mut guard = Self {
            child,
            port,
            client,
        };
        guard.wait_ready(cancel)?;
        Ok(guard)
    }

    fn wait_ready(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        let probe = Client::builder()
            .timeout(Duration::from_millis(600))
            .build()
            .map_err(|e| e.to_string())?;
        let url = format!("http://127.0.0.1:{}/health", self.port);
        let deadline = Instant::now() + STARTUP_TIMEOUT;

        while Instant::now() < deadline {
            if cancel.load(Ordering::SeqCst) {
                return Err("terjemahan dibatalkan oleh pengguna".into());
            }
            if let Ok(Some(st)) = self.child.try_wait() {
                return Err(format!(
                    "llama-server berhenti lebih awal (kode {:?})",
                    st.code()
                ));
            }
            if probe
                .get(&url)
                .send()
                .is_ok_and(|r| r.status().is_success())
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(150));
        }
        Err("llama-server timeout saat memuat model terjemahan".into())
    }

    fn translate_batch(
        &self,
        style: TranslationStyle,
        source_lang: Option<&str>,
        batch: &[(usize, String)],
        sampling: SamplingConfig,
    ) -> Result<Vec<Option<String>>, String> {
        let (system, user) = build_translation_prompts(style, source_lang, batch);
        let input_chars: usize = batch.iter().map(|(_, t)| t.chars().count()).sum();
        let max_tokens = ((input_chars * 2 + batch.len() * 28 + 128) as u32).clamp(256, 1_024);
        let body = ChatRequest {
            model: "local",
            messages: vec![
                ChatMessage {
                    role: "system",
                    content: system,
                },
                ChatMessage {
                    role: "user",
                    content: user,
                },
            ],
            temperature: sampling.temperature,
            top_p: 0.9,
            repeat_penalty: sampling.repeat_penalty,
            repeat_last_n: 128,
            presence_penalty: 0.0,
            frequency_penalty: 0.1,
            dry_multiplier: sampling.dry_multiplier,
            max_tokens,
        };
        let payload = serde_json::to_string(&body)
            .map_err(|e| format!("gagal menyerialisasi request terjemahan: {e}"))?;
        let url = format!("http://127.0.0.1:{}/v1/chat/completions", self.port);
        let resp = self
            .client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .body(payload)
            .send()
            .map_err(|e| format!("gagal memanggil llama-server: {e}"))?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let msg = resp.text().unwrap_or_default();
            return Err(format!("llama-server HTTP {code}: {msg}"));
        }
        let resp_text = resp
            .text()
            .map_err(|e| format!("gagal membaca respon terjemahan: {e}"))?;
        let parsed: ChatResponse = serde_json::from_str(&resp_text)
            .map_err(|e| format!("gagal mengurai respon terjemahan: {e}"))?;
        let text = parsed
            .choices
            .first()
            .map(|c| c.message.content.as_str())
            .unwrap_or("");
        Ok(parse_translated_batch(text, batch.len()))
    }
}

pub struct TranslateOptions<'a> {
    pub model_path: &'a Path,
    pub style: TranslationStyle,
    pub source_lang: Option<&'a str>,
    pub threads: u16,
    pub prefer_gpu: bool,
}

/// Menerjemahkan daftar cue subtitle ke Bahasa Indonesia secara lokal menggunakan `llama-server`.
pub fn translate_cues_to_indonesian(
    cues: Vec<SubtitleCue>,
    opts: &TranslateOptions<'_>,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(usize, usize, &[SubtitleCue]),
) -> Result<Vec<SubtitleCue>, String> {
    if cues.is_empty() {
        return Ok(cues);
    }
    let bin = locate_llama_server().ok_or_else(|| {
        "Engine terjemahan llama-server.exe belum tersedia. Unduh lewat Unduh / Kelola Engine."
            .to_string()
    })?;
    if !opts.model_path.is_file() {
        return Err(format!(
            "Model terjemahan GGUF belum ditemukan: {}",
            opts.model_path.display()
        ));
    }

    let hw = detect_hardware_profile(bin.parent());
    let use_gpu = opts.prefer_gpu && hw.sidecar_gpu_backend.is_some();
    let server = LlamaServerGuard::spawn(&bin, opts.model_path, opts.threads, use_gpu, cancel)?;

    let batches = chunk_cue_batches(&cues, DEFAULT_BATCH_ITEMS, DEFAULT_BATCH_MAX_CHARS);
    let total = batches.len().max(1);
    let mut translated = cues;

    for (bi, batch) in batches.into_iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err("terjemahan dibatalkan oleh pengguna".into());
        }
        let outputs =
            translate_batch_with_retry(&server, opts.style, opts.source_lang, &batch, cancel)?;
        for ((cue_idx, src_text), maybe_text) in batch.into_iter().zip(outputs) {
            if let Some(id_text) = maybe_text.filter(|s| !s.trim().is_empty())
                && let Some(slot) = translated.get_mut(cue_idx)
            {
                let safe_text = collapse_excessive_word_repeats(&src_text, &id_text);
                if !safe_text.is_empty() {
                    slot.text = safe_text;
                }
            }
        }
        on_progress(bi + 1, total, &translated);
    }

    Ok(translated)
}

fn translate_batch_with_retry(
    server: &LlamaServerGuard,
    style: TranslationStyle,
    source_lang: Option<&str>,
    batch: &[(usize, String)],
    cancel: &AtomicBool,
) -> Result<Vec<Option<String>>, String> {
    let mut outputs = server.translate_batch(style, source_lang, batch, SamplingConfig::NORMAL)?;
    if outputs.len() < batch.len() {
        outputs.resize(batch.len(), None);
    }
    for (local_idx, (cue_idx, src_text)) in batch.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err("terjemahan dibatalkan oleh pengguna".into());
        }
        if !needs_cue_retry(src_text, outputs[local_idx].as_deref()) {
            continue;
        }
        let single = [(*cue_idx, src_text.clone())];
        if let Ok(mut retried) =
            server.translate_batch(style, source_lang, &single, SamplingConfig::RETRY)
            && let Some(candidate) = retried.pop().flatten()
            && !candidate.trim().is_empty()
            && !needs_cue_retry(src_text, Some(&candidate))
        {
            outputs[local_idx] = Some(candidate);
        } else if outputs[local_idx]
            .as_deref()
            .is_some_and(|t| needs_cue_retry(src_text, Some(t)))
        {
            // Jika retry tetap meloop, pangkas pengulangan agar berkas SRT tidak rusak.
            outputs[local_idx] = outputs[local_idx]
                .take()
                .map(|t| collapse_excessive_word_repeats(src_text, &t));
        }
    }
    Ok(outputs)
}

fn allocate_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("gagal mengalokasikan port llama-server: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}
