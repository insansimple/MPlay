//! Lapisan infrastruktur: implementasi berkas, database, jaringan, sidecar, dan FFI.

pub mod audio_meta;
// Sidecar FFmpeg disiapkan di Plan 14 untuk UI Media Converter Plan 15.
#[allow(dead_code)]
pub mod ffmpeg;
// Client HTTP, cache logo, & sinkronisasi stream disiapkan di Plan 10–11 untuk UI Plan 12.
#[allow(dead_code)]
pub mod http;
pub mod image_decoder;
#[allow(dead_code)]
pub mod logo_cache;
pub mod mpv;
// Repository history & playlist disiapkan di Plan 04 dan dihubungkan penuh di Plan 07 dan 08.
#[allow(dead_code)]
pub mod storage;
#[allow(dead_code)]
pub mod stream_sync;
