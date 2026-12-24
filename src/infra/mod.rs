//! Lapisan infrastruktur: implementasi berkas, database, jaringan, sidecar, dan FFI.

pub mod audio_meta;
// Client HTTP & parser ICY disiapkan di Plan 10 dan dipakai penuh oleh Plan 11–12.
#[allow(dead_code)]
pub mod http;
pub mod image_decoder;
pub mod mpv;
// Repository history & playlist disiapkan di Plan 04 dan dihubungkan penuh di Plan 07 dan 08.
#[allow(dead_code)]
pub mod storage;
