//! Lapisan infrastruktur: implementasi berkas, database, jaringan, sidecar, dan FFI.

pub mod app_updater;
// Modul ekstraksi audio, model manager, dan whisper disiapkan di Plan 17 untuk UI Plan 18.
#[allow(dead_code)]
pub mod audio_extract;
pub mod audio_meta;
pub mod chrome_bridge;
pub mod chrome_host_reg;
pub mod downloader;
pub mod engine_installer;
// Sidecar FFmpeg disiapkan di Plan 14 untuk UI Media Converter Plan 15.
#[allow(dead_code)]
pub mod ffmpeg;
pub mod hardware_probe;
// Client HTTP, cache logo, & sinkronisasi stream disiapkan di Plan 10–11 untuk UI Plan 12.
#[allow(dead_code)]
pub mod http;
pub mod image_decoder;
pub mod llama_translate;
#[allow(dead_code)]
pub mod logo_cache;
pub mod markdown_renderer;
#[allow(dead_code)]
pub mod model_manager;
pub mod mpv;
pub mod pdf_renderer;
pub mod pdf_search;
pub mod pdf_worker;
pub mod print;
// Repository history & playlist disiapkan di Plan 04 dan dihubungkan penuh di Plan 07 dan 08.
#[allow(dead_code)]
pub mod storage;
#[allow(dead_code)]
pub mod stream_sync;
#[allow(dead_code)]
pub mod waveform;
#[allow(dead_code)]
pub mod whisper;
pub mod whisper_server;
pub mod whisper_vad;
pub mod win_media_controls;
pub mod win_open_with;
pub mod win_power;
pub mod win_single_instance;
pub mod win_taskbar;
pub mod win_tray;
pub mod youtube;
