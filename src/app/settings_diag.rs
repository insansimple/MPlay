//! Diagnostik sistem, pengukuran cache disk, pembuka folder data, dan pemformat ukuran berkas.

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
};

use crate::{
    domain::i18n,
    infra::{
        ffmpeg::locate_ffmpeg_paths,
        hardware_probe::detect_hardware_profile,
        llama_translate::locate_llama_server,
        whisper::locate_whisper_cli,
        win_open_with::{is_context_menu_registered, is_open_with_registered},
        youtube::locate_ytdlp_binary,
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, shell};

pub struct DiagnosticsSnapshot {
    pub cache_bytes: u64,
    pub mpv_status: String,
    pub ffmpeg_status: String,
    pub whisper_status: String,
    pub llama_status: String,
    pub ytdlp_status: String,
    pub open_with_registered: bool,
    pub open_with_status: String,
    pub context_menu_registered: bool,
}

pub fn probe_diagnostics_async(
    cache_dir: PathBuf,
    ffmpeg_dir: Option<PathBuf>,
    slot: Arc<Mutex<Option<DiagnosticsSnapshot>>>,
    mpv_available: bool,
) {
    thread::spawn(move || {
        let cache_bytes = dir_size_bytes(&cache_dir);
        let mpv_status = if mpv_available {
            i18n::tr("Aktif (libmpv2 OpenGL)", "Active (libmpv2 OpenGL)").to_string()
        } else if let Some(p) = crate::infra::mpv::locate_libmpv_dll() {
            format!("{} ({})", i18n::tr("Tersedia", "Available"), p.display())
        } else {
            i18n::tr(
                "Belum tersedia (klik Unduh / Kelola Engine di bawah)",
                "Not available (click Download / Manage Engines below)",
            )
            .to_string()
        };
        let ffmpeg_status = match locate_ffmpeg_paths(ffmpeg_dir.as_deref()) {
            Ok(p) => format!(
                "{} ({})",
                i18n::tr("Tersedia", "Available"),
                p.ffmpeg.display()
            ),
            Err(e) => e.to_string(),
        };
        let whisper_status = format_gpu_engine_status(
            locate_whisper_cli(),
            i18n::tr(
                "whisper-cli.exe belum tersedia di vendor/whisper/Release",
                "whisper-cli.exe not found in vendor/whisper/Release",
            ),
        );
        let llama_status = format_gpu_engine_status(
            locate_llama_server(),
            i18n::tr(
                "llama-server.exe belum tersedia (klik Unduh / Kelola Engine di bawah)",
                "llama-server.exe not available (click Download / Manage Engines below)",
            ),
        );
        let ytdlp_status = match locate_ytdlp_binary() {
            Some(p) => format!("{} ({})", i18n::tr("Tersedia", "Available"), p.display()),
            None => i18n::tr(
                "Belum tersedia (klik Unduh / Kelola Engine di bawah)",
                "Not available (click Download / Manage Engines below)",
            )
            .to_string(),
        };
        let open_with_registered = is_open_with_registered();
        let context_menu_registered = is_context_menu_registered();
        let open_with_status = if open_with_registered {
            i18n::tr(
                "Terdaftar (HKCU Open With Windows)",
                "Registered (Windows HKCU Open With)",
            )
            .to_string()
        } else {
            i18n::tr(
                "Belum terdaftar untuk executable ini (klik Daftarkan ke Open With)",
                "Not registered for this executable (click Register Open With)",
            )
            .to_string()
        };
        if let Ok(mut g) = slot.lock() {
            *g = Some(DiagnosticsSnapshot {
                cache_bytes,
                mpv_status,
                ffmpeg_status,
                whisper_status,
                llama_status,
                ytdlp_status,
                open_with_registered,
                open_with_status,
                context_menu_registered,
            });
        }
    });
}

fn format_gpu_engine_status(bin: Option<PathBuf>, missing_msg: &str) -> String {
    let Some(p) = bin else {
        return missing_msg.to_string();
    };
    let hw = detect_hardware_profile(p.parent());
    match hw.sidecar_gpu_backend {
        Some(b) => match hw.gpu_name.as_deref() {
            Some(g) => format!(
                "GPU {} ({g}) {} ({})",
                b.label(),
                i18n::tr("siap", "ready"),
                p.display()
            ),
            None => format!(
                "GPU {} {} ({})",
                b.label(),
                i18n::tr("siap", "ready"),
                p.display()
            ),
        },
        None => format!(
            "{} ({})",
            i18n::tr(
                "CPU sidecar siap, tanpa DLL GPU",
                "CPU sidecar ready, no GPU DLL"
            ),
            p.display()
        ),
    }
}

pub fn open_data_folder(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let dir = state.borrow().paths.data_dir.clone();
    let res = if cfg!(windows) {
        Command::new("explorer").arg(&dir).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&dir).spawn()
    } else {
        Command::new("xdg-open").arg(&dir).spawn()
    };
    if let Err(err) = res {
        shell::set_status(
            win,
            &format!(
                "{}: {err}",
                i18n::tr("Gagal membuka folder data", "Failed to open data folder")
            ),
            StatusTone::Warn,
        );
    }
}

#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            sum = sum.saturating_add(dir_size_bytes(&p));
        } else if let Ok(meta) = entry.metadata() {
            sum = sum.saturating_add(meta.len());
        }
    }
    sum
}
