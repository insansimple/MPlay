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
            "Aktif (libmpv2 OpenGL)".to_string()
        } else if let Some(p) = crate::infra::mpv::locate_libmpv_dll() {
            format!("Tersedia ({})", p.display())
        } else {
            "Belum tersedia (klik Unduh / Kelola Engine di bawah)".to_string()
        };
        let ffmpeg_status = match locate_ffmpeg_paths(ffmpeg_dir.as_deref()) {
            Ok(p) => format!("Tersedia ({})", p.ffmpeg.display()),
            Err(e) => e.to_string(),
        };
        let whisper_status = format_gpu_engine_status(
            locate_whisper_cli(),
            "whisper-cli.exe belum tersedia di vendor/whisper/Release",
        );
        let llama_status = format_gpu_engine_status(
            locate_llama_server(),
            "llama-server.exe belum tersedia (klik Unduh / Kelola Engine di bawah)",
        );
        let ytdlp_status = match locate_ytdlp_binary() {
            Some(p) => format!("Tersedia ({})", p.display()),
            None => "Belum tersedia (klik Unduh / Kelola Engine di bawah)".to_string(),
        };
        let open_with_registered = is_open_with_registered();
        let context_menu_registered = is_context_menu_registered();
        let open_with_status = if open_with_registered {
            "Terdaftar (HKCU Open With Windows)".to_string()
        } else {
            "Belum terdaftar untuk executable ini (klik Daftarkan ke Open With)".to_string()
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
            Some(g) => format!("GPU {} ({g}) siap ({})", b.label(), p.display()),
            None => format!("GPU {} siap ({})", b.label(), p.display()),
        },
        None => format!("CPU sidecar siap, tanpa DLL GPU ({})", p.display()),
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
            &format!("Gagal membuka folder data: {err}"),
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
