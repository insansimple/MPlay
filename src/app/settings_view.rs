//! Kontroler layar Pengaturan & Diagnostik (Plan 19 FR-SYS-04/05).

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
};

use slint::ComponentHandle;

use crate::{
    domain::playback::{HwDecMode, PlaybackCommand, PlaybackEngine},
    infra::{ffmpeg::locate_ffmpeg_paths, whisper::locate_whisper_cli},
    ui::{MainWindow, SettingsData, StatusTone},
};

use super::{AppState, shell};

pub struct DiagnosticsSnapshot {
    pub cache_bytes: u64,
    pub mpv_status: String,
    pub ffmpeg_status: String,
    pub whisper_status: String,
}

type DirPickSlot = Arc<Mutex<Option<(String, Option<PathBuf>)>>>;

pub struct SettingsUiState {
    pending_diag: Arc<Mutex<Option<DiagnosticsSnapshot>>>,
    pending_dir_pick: DirPickSlot,
    pending_cache_cleared: Arc<Mutex<Option<Result<u64, String>>>>,
    picking_dir: bool,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            pending_diag: Arc::new(Mutex::new(None)),
            pending_dir_pick: Arc::new(Mutex::new(None)),
            pending_cache_cleared: Arc::new(Mutex::new(None)),
            picking_dir: false,
        }
    }
}

pub fn wire_settings_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    _set_ui: &Rc<RefCell<SettingsUiState>>,
) {
    sync_settings_to_ui(ui, state);

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_settings_action(move |act, param| {
        if let Some(win) = weak.upgrade() {
            handle_settings_action(&win, &st, act.as_str(), param.as_str());
        }
    });

    refresh_diagnostics_async(state);
}

pub fn refresh_diagnostics_async(state: &Rc<RefCell<AppState>>) {
    let (cache_dir, ffmpeg_dir, slot, mpv_available) = {
        let st = state.borrow();
        let cache = st
            .settings
            .cache_dir
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| st.paths.cache_dir.clone());
        let ff = st.settings.ffmpeg_dir.as_deref().map(PathBuf::from);
        let slot = Arc::clone(&st.settings_ui.borrow().pending_diag);
        let mpv_ok = st.playback.borrow().engine.is_available();
        (cache, ff, slot, mpv_ok)
    };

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
        let whisper_status = match locate_whisper_cli() {
            Some(p) => format!("CPU / sidecar siap ({})", p.display()),
            None => "whisper-cli.exe belum tersedia di vendor/whisper/Release".to_string(),
        };
        if let Ok(mut g) = slot.lock() {
            *g = Some(DiagnosticsSnapshot {
                cache_bytes,
                mpv_status,
                ffmpeg_status,
                whisper_status,
            });
        }
    });
}

pub fn drain_settings_updates(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (diag, picked_dir, cache_cleared) = {
        let st = state.borrow();
        let su = st.settings_ui.borrow();
        let d = su.pending_diag.lock().ok().and_then(|mut g| g.take());
        let p = su.pending_dir_pick.lock().ok().and_then(|mut g| g.take());
        let c = su
            .pending_cache_cleared
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        (d, p, c)
    };

    if let Some(d) = diag {
        let mut s = win.get_app_settings();
        s.cache_size_text = format_bytes(d.cache_bytes).into();
        s.mpv_status = d.mpv_status.into();
        s.ffmpeg_status = d.ffmpeg_status.into();
        s.whisper_status = d.whisper_status.into();
        win.set_app_settings(s);
    }

    if let Some((key, dir_opt)) = picked_dir {
        state.borrow().settings_ui.borrow_mut().picking_dir = false;
        if let Some(dir) = dir_opt {
            apply_picked_dir(win, state, &key, Some(dir));
        }
    }

    if let Some(res) = cache_cleared {
        match res {
            Ok(freed) => {
                let mut d = win.get_app_settings();
                d.confirm_clear_cache = false;
                win.set_app_settings(d);
                shell::set_status(
                    win,
                    &format!("Cache dibersihkan ({})", format_bytes(freed)),
                    StatusTone::Ok,
                );
                refresh_diagnostics_async(state);
            }
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        }
    }
}

fn handle_settings_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    match act {
        "pick-dir" => pick_dir_async(state, param),
        "reset-dir" => apply_picked_dir(win, state, param, None),
        "ask-clear-cache" | "cancel-clear-cache" => {
            let mut d = win.get_app_settings();
            d.confirm_clear_cache = act == "ask-clear-cache";
            win.set_app_settings(d);
        }
        "confirm-clear-cache" => clear_cache_async(state),
        "set-hwdec" => apply_hwdec_setting(win, state, param),
        "set-threads" => apply_threads_setting(win, state, param),
        "set-pip" => apply_pip_setting(win, state, param),
        "set-lang" => apply_language_setting(win, state, param),
        "open-data-dir" => open_data_folder(win, state),
        "open-engine-setup" => super::engine_setup_view::open_dialog(win, state),
        "refresh" => refresh_diagnostics_async(state),
        _ => {}
    }
}

fn pick_dir_async(state: &Rc<RefCell<AppState>>, key: &str) {
    let slot = {
        let st = state.borrow();
        let mut su = st.settings_ui.borrow_mut();
        if su.picking_dir {
            return;
        }
        su.picking_dir = true;
        Arc::clone(&su.pending_dir_pick)
    };
    let key_owned = key.to_string();
    thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title("Pilih Direktori")
            .pick_folder();
        if let Ok(mut g) = slot.lock() {
            *g = Some((key_owned, picked));
        }
    });
}

fn apply_picked_dir(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    key: &str,
    dir: Option<PathBuf>,
) {
    let val = dir.map(|p| p.to_string_lossy().into_owned());
    {
        let mut st = state.borrow_mut();
        match key {
            "convert" => {
                st.settings.convert_output_dir = val.clone();
                st.convert_ui.borrow_mut().output_dir = val.as_deref().map(PathBuf::from);
            }
            "cache" => st.settings.cache_dir = val,
            "models" => st.settings.models_dir = val,
            "ffmpeg" => st.settings.ffmpeg_dir = val,
            _ => {}
        }
        st.persist_settings();
    }
    sync_settings_to_ui(win, state);
    refresh_diagnostics_async(state);
    shell::set_status(win, "Direktori pengaturan diperbarui", StatusTone::Ok);
}

fn clear_cache_async(state: &Rc<RefCell<AppState>>) {
    let (cache_dir, slot) = {
        let st = state.borrow();
        let dir = st
            .settings
            .cache_dir
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| st.paths.cache_dir.clone());
        let slot = Arc::clone(&st.settings_ui.borrow().pending_cache_cleared);
        (dir, slot)
    };

    thread::spawn(move || {
        let before = dir_size_bytes(&cache_dir);
        let res = (|| {
            if cache_dir.is_dir() {
                for entry in fs::read_dir(&cache_dir)
                    .map_err(|e| e.to_string())?
                    .flatten()
                {
                    let p = entry.path();
                    let _ = if p.is_dir() {
                        fs::remove_dir_all(&p)
                    } else {
                        fs::remove_file(&p)
                    };
                }
            }
            Ok(before)
        })();
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    });
}

fn apply_hwdec_setting(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let mode = parse_hwdec_mode(raw);
    {
        let mut st = state.borrow_mut();
        st.settings.default_hwdec = Some(raw.to_string());
        st.persist_settings();
        if st.playback.borrow().engine.is_available() {
            let _ = st
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SetHwDec(mode));
        }
    }
    win.set_hwdec_label(mode.label_id().into());
    sync_settings_to_ui(win, state);
    shell::set_status(
        win,
        &format!("Mode hwdec default: {}", mode.label_id()),
        StatusTone::Ok,
    );
}

fn apply_threads_setting(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let threads = raw.parse::<u16>().unwrap_or(0).min(64);
    {
        let mut st = state.borrow_mut();
        st.settings.worker_threads = threads;
        st.persist_settings();
    }
    sync_settings_to_ui(win, state);
    let label = if threads == 0 {
        "Otomatis".into()
    } else {
        format!("{threads} thread")
    };
    shell::set_status(
        win,
        &format!("Batas worker diatur ke {label}"),
        StatusTone::Ok,
    );
}

fn apply_pip_setting(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let enabled = raw == "true";
    {
        let mut st = state.borrow_mut();
        st.settings.pip_enabled = enabled;
        st.persist_settings();
    }
    win.set_pip_enabled(enabled);
    if enabled {
        win.set_pip_dismissed(false);
    }
    sync_settings_to_ui(win, state);
    let msg = if enabled {
        "Video mini mengambang (PiP) diaktifkan"
    } else {
        "Video mini mengambang (PiP) dinonaktifkan"
    };
    shell::set_status(win, msg, StatusTone::Ok);
}

fn apply_language_setting(win: &MainWindow, state: &Rc<RefCell<AppState>>, code: &str) {
    {
        let mut st = state.borrow_mut();
        st.settings.ui_language = if code == "en" {
            "en".into()
        } else {
            "id".into()
        };
        st.persist_settings();
    }
    sync_settings_to_ui(win, state);
    let msg = if code == "en" {
        "Preferensi bahasa disimpan (antarmuka default Bahasa Indonesia sesuai Plan 01)"
    } else {
        "Bahasa antarmuka diatur ke Indonesia"
    };
    shell::set_status(win, msg, StatusTone::Info);
}

fn open_data_folder(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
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

pub fn sync_settings_to_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let prev = win.get_app_settings();
    let st = state.borrow();
    let s = &st.settings;
    let paths = &st.paths;
    win.set_app_settings(SettingsData {
        convert_output_dir: s
            .convert_output_dir
            .clone()
            .unwrap_or_else(|| paths.convert_output_dir.to_string_lossy().into_owned())
            .into(),
        cache_dir: s
            .cache_dir
            .clone()
            .unwrap_or_else(|| paths.cache_dir.to_string_lossy().into_owned())
            .into(),
        models_dir: s
            .models_dir
            .clone()
            .unwrap_or_else(|| paths.models_dir.to_string_lossy().into_owned())
            .into(),
        ffmpeg_dir: s
            .ffmpeg_dir
            .clone()
            .unwrap_or_else(|| "Bawaan vendor/ffmpeg / PATH".into())
            .into(),
        cache_size_text: if prev.cache_size_text.is_empty() {
            "Menghitung...".into()
        } else {
            prev.cache_size_text
        },
        confirm_clear_cache: prev.confirm_clear_cache,
        hwdec_mode: s
            .default_hwdec
            .clone()
            .unwrap_or_else(|| "auto-safe".into())
            .into(),
        threads_label: s.worker_threads.to_string().into(),
        language_label: if s.ui_language == "en" {
            "Inggris".into()
        } else {
            "Indonesia".into()
        },
        pip_enabled: s.pip_enabled,
        app_version: format!("v{}", env!("CARGO_PKG_VERSION")).into(),
        mpv_status: if prev.mpv_status.is_empty() {
            "Memeriksa...".into()
        } else {
            prev.mpv_status
        },
        ffmpeg_status: if prev.ffmpeg_status.is_empty() {
            "Memeriksa...".into()
        } else {
            prev.ffmpeg_status
        },
        whisper_status: if prev.whisper_status.is_empty() {
            "Memeriksa...".into()
        } else {
            prev.whisper_status
        },
        data_dir: paths.data_dir.to_string_lossy().into_owned().into(),
    });
    win.set_pip_enabled(s.pip_enabled);
}

#[must_use]
pub fn parse_hwdec_mode(raw: &str) -> HwDecMode {
    match raw {
        "auto-copy" => HwDecMode::CopyBack,
        "no" => HwDecMode::Off,
        _ => HwDecMode::AutoSafe,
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

fn dir_size_bytes(path: &Path) -> u64 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_byte_sizes_and_parses_hwdec() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(parse_hwdec_mode("no"), HwDecMode::Off);
        assert_eq!(parse_hwdec_mode("auto-copy"), HwDecMode::CopyBack);
        assert_eq!(parse_hwdec_mode("other"), HwDecMode::AutoSafe);
    }
}
