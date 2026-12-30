//! Kontroler pembaruan aplikasi MPlay di layar Pengaturan.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{
    domain::{
        app_update::{AppReleaseInfo, is_newer_version},
        i18n,
        runtime_setup::progress_ratio,
    },
    infra::app_updater,
    ui::{MainWindow, StatusTone},
};

use super::{AppState, shell};

pub enum AppUpdateEvent {
    CheckDone {
        result: Result<AppReleaseInfo, String>,
        silent: bool,
    },
    DownloadProgress {
        downloaded: u64,
        total: u64,
    },
    DownloadDone(Result<(String, PathBuf), String>),
}

pub struct AppUpdateUiState {
    state_tag: &'static str,
    status_text: String,
    progress: f32,
    latest_release: Option<AppReleaseInfo>,
    installer_path: Option<PathBuf>,
    checking: bool,
    downloading: bool,
    cancel_flag: Option<Arc<AtomicBool>>,
    pending_events: Arc<Mutex<Vec<AppUpdateEvent>>>,
}

impl Default for AppUpdateUiState {
    fn default() -> Self {
        Self {
            state_tag: "idle",
            status_text: i18n::tr("Belum diperiksa", "Not checked").into(),
            progress: 0.0,
            latest_release: None,
            installer_path: None,
            checking: false,
            downloading: false,
            cancel_flag: None,
            pending_events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

pub fn wire_app_update(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    sync_update_to_ui(ui, state);
    check_for_updates_async(state, true);
}

pub fn handle_update_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str) {
    match act {
        "check-app-update" => {
            check_for_updates_async(state, false);
            sync_update_to_ui(win, state);
        }
        "download-app-update" => {
            start_download_async(win, state);
            sync_update_to_ui(win, state);
        }
        "cancel-app-update" => {
            let st = state.borrow();
            let mut au = st.app_update_ui.borrow_mut();
            if let Some(flag) = au.cancel_flag.as_ref() {
                flag.store(true, Ordering::Relaxed);
            }
            au.downloading = false;
            au.state_tag = "available";
            au.status_text = au.latest_release.as_ref().map_or_else(
                || i18n::tr("Unduhan dibatalkan", "Download cancelled").into(),
                |r| format!("{} v{}", i18n::tr("Tersedia", "Available"), r.version),
            );
            drop(au);
            drop(st);
            sync_update_to_ui(win, state);
        }
        "install-app-update" => install_and_quit(win, state),
        _ => {}
    }
}

pub fn drain_app_update(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let events = {
        let st = state.borrow();
        let au = st.app_update_ui.borrow();
        let Ok(mut g) = au.pending_events.lock() else {
            return;
        };
        std::mem::take(&mut *g)
    };
    if events.is_empty() {
        return;
    }

    for ev in events {
        apply_event(win, state, ev);
    }
    sync_update_to_ui(win, state);
}

fn apply_event(win: &MainWindow, state: &Rc<RefCell<AppState>>, ev: AppUpdateEvent) {
    match ev {
        AppUpdateEvent::CheckDone { result, silent } => {
            apply_check_done(win, state, result, silent);
        }
        AppUpdateEvent::DownloadProgress { downloaded, total } => {
            let st = state.borrow();
            let mut au = st.app_update_ui.borrow_mut();
            let r = progress_ratio(downloaded, total);
            au.progress = r;
            au.status_text = if total > 0 {
                format!(
                    "{} {}%",
                    i18n::tr("Mengunduh", "Downloading"),
                    (r * 100.0).round() as i32
                )
            } else {
                i18n::tr("Menghubungkan...", "Connecting...").into()
            };
        }
        AppUpdateEvent::DownloadDone(res) => {
            let st = state.borrow();
            let mut au = st.app_update_ui.borrow_mut();
            au.downloading = false;
            au.cancel_flag = None;
            match res {
                Ok((ver, path)) => {
                    au.state_tag = "ready";
                    au.progress = 1.0;
                    au.installer_path = Some(path);
                    au.status_text =
                        format!("{} (v{ver})", i18n::tr("Siap dipasang", "Ready to install"));
                    shell::set_status(
                        win,
                        &format!(
                            "{} v{ver} {}",
                            i18n::tr("Pembaruan MPlay", "MPlay update"),
                            i18n::tr("siap dipasang", "ready to install")
                        ),
                        StatusTone::Ok,
                    );
                }
                Err(err) => {
                    au.state_tag = "failed";
                    au.progress = 0.0;
                    au.status_text = format!("{}: {err}", i18n::tr("Gagal", "Failed"));
                    shell::set_status(win, &err, StatusTone::Error);
                }
            }
        }
    }
}

fn apply_check_done(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    result: Result<AppReleaseInfo, String>,
    silent: bool,
) {
    let st = state.borrow();
    let mut au = st.app_update_ui.borrow_mut();
    au.checking = false;
    match result {
        Ok(rel) => {
            let cur = env!("CARGO_PKG_VERSION");
            if is_newer_version(cur, &rel.version) {
                let ver = rel.version.clone();
                au.state_tag = "available";
                au.status_text = format!("{} v{ver}", i18n::tr("Tersedia", "Available"));
                au.latest_release = Some(rel);
                if !silent {
                    shell::set_status(
                        win,
                        &format!(
                            "{} v{ver} {}",
                            i18n::tr("Pembaruan MPlay", "MPlay update"),
                            i18n::tr("tersedia di Pengaturan", "available in Settings")
                        ),
                        StatusTone::Info,
                    );
                }
            } else {
                au.state_tag = "up-to-date";
                au.status_text = format!("{} (v{cur})", i18n::tr("Sudah terbaru", "Up to date"));
                au.latest_release = None;
                if !silent {
                    shell::set_status(
                        win,
                        i18n::tr(
                            "MPlay sudah memakai versi terbaru",
                            "MPlay is already up to date",
                        ),
                        StatusTone::Ok,
                    );
                }
            }
        }
        Err(err) => {
            au.state_tag = if silent { "idle" } else { "failed" };
            au.status_text = if silent {
                i18n::tr("Belum diperiksa", "Not checked").into()
            } else {
                format!("{}: {err}", i18n::tr("Gagal memeriksa", "Check failed"))
            };
            if !silent {
                shell::set_status(
                    win,
                    &format!(
                        "{}: {err}",
                        i18n::tr("Gagal memeriksa update", "Failed to check for updates")
                    ),
                    StatusTone::Warn,
                );
            }
        }
    }
}

fn check_for_updates_async(state: &Rc<RefCell<AppState>>, silent: bool) {
    let slot = {
        let st = state.borrow();
        let mut au = st.app_update_ui.borrow_mut();
        if au.checking || au.downloading {
            return;
        }
        au.checking = true;
        if !silent {
            au.state_tag = "checking";
            au.status_text =
                i18n::tr("Memeriksa rilis GitHub...", "Checking GitHub releases...").into();
        }
        Arc::clone(&au.pending_events)
    };
    thread::spawn(move || {
        let result = app_updater::check_latest_release();
        if let Ok(mut g) = slot.lock() {
            g.push(AppUpdateEvent::CheckDone { result, silent });
        }
    });
}

fn start_download_async(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (asset, version, updates_dir, cancel, slot) = {
        let st = state.borrow();
        let mut au = st.app_update_ui.borrow_mut();
        if au.downloading {
            return;
        }
        let Some(rel) = au.latest_release.clone() else {
            return;
        };
        let Some(asset) = rel.installer_asset.clone() else {
            drop(au);
            drop(st);
            shell::set_status(
                win,
                i18n::tr(
                    "Asset installer Windows tidak ditemukan di rilis terbaru",
                    "Windows installer asset not found in latest release",
                ),
                StatusTone::Warn,
            );
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        au.downloading = true;
        au.state_tag = "downloading";
        au.progress = 0.0;
        au.status_text = i18n::tr("Menghubungkan...", "Connecting...").into();
        au.cancel_flag = Some(Arc::clone(&cancel));
        (
            asset,
            rel.version,
            st.paths.cache_dir.join("updates"),
            cancel,
            Arc::clone(&au.pending_events),
        )
    };

    thread::spawn(move || {
        let mut last_pct = -1i32;
        let res = app_updater::download_installer(&asset, &updates_dir, &cancel, |dl, tot| {
            let pct = (progress_ratio(dl, tot) * 100.0).round() as i32;
            if (pct != last_pct || tot == 0)
                && let Ok(mut g) = slot.lock()
            {
                last_pct = pct;
                g.push(AppUpdateEvent::DownloadProgress {
                    downloaded: dl,
                    total: tot,
                });
            }
        })
        .map(|path| (version, path));
        if let Ok(mut g) = slot.lock() {
            g.push(AppUpdateEvent::DownloadDone(res));
        }
    });
}

fn install_and_quit(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let path = state.borrow().app_update_ui.borrow().installer_path.clone();
    let Some(p) = path else {
        shell::set_status(
            win,
            i18n::tr("Berkas installer belum siap", "Installer file not ready"),
            StatusTone::Warn,
        );
        return;
    };
    if let Err(err) = app_updater::launch_installer(&p) {
        shell::set_status(win, &err, StatusTone::Error);
        return;
    }
    state.borrow().persist_settings();
    let _ = slint::quit_event_loop();
}

pub(super) fn resync_language(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    {
        let st = state.borrow();
        let mut au = st.app_update_ui.borrow_mut();
        if au.state_tag == "idle" {
            au.status_text = i18n::tr("Belum diperiksa", "Not checked").into();
        } else if au.state_tag == "up-to-date" {
            let cur = env!("CARGO_PKG_VERSION");
            au.status_text = format!("{} (v{cur})", i18n::tr("Sudah terbaru", "Up to date"));
        } else if let Some(rel) = au.latest_release.as_ref()
            && au.state_tag == "available"
        {
            au.status_text = format!("{} v{}", i18n::tr("Tersedia", "Available"), rel.version);
        }
    }
    sync_update_to_ui(win, state);
}

pub(super) fn sync_update_to_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    let au = st.app_update_ui.borrow();
    let mut s = win.get_app_settings();
    s.update_state = au.state_tag.into();
    s.update_status = au.status_text.clone().into();
    s.update_progress = au.progress;
    win.set_app_settings(s);
}
