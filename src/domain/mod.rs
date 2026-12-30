//! Lapisan domain murni: aturan bisnis tanpa ketergantungan pada `app`, `infra`, atau Slint.

pub mod app_update;
pub mod audio;
pub mod desktop_integration;
pub mod downloader;
// Modul domain konversi disiapkan di Plan 13 dan dipakai penuh oleh Plan 14–15.
#[allow(dead_code)]
pub mod convert;
pub mod document;
pub mod document_search;
pub mod document_tabs;
pub mod equalizer;
pub mod i18n;
// Beberapa utilitas domain gambar (clamp_pan, fit_zoom_ratio, with_interval) diuji di unit test & disiapkan untuk UI lanjutan.
#[allow(dead_code)]
pub mod image;
pub mod markdown;
pub mod media_kind;
// Varian perintah & model P1 (AbRepeat, visual adjustment, track, screenshot) dihubungkan di Plan 07–08.
#[allow(dead_code)]
pub mod playback;
pub mod print;
pub mod runtime_setup;
// Modul domain streaming disiapkan di Plan 10 dan dipakai penuh oleh Plan 11–12.
#[allow(dead_code)]
pub mod stream;
// Repository history & playlist disiapkan di Plan 04 dan dihubungkan penuh di Plan 07 dan 08.
#[allow(dead_code)]
pub mod storage;
// Modul domain Auto Subtitle disiapkan di Plan 16 untuk Plan 17–18.
#[allow(dead_code)]
pub mod subtitle;
pub mod youtube;
