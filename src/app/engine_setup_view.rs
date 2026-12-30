//! Kontroler pengunduhan awal & import manual komponen engine runtime (libmpv, FFmpeg, Whisper CLI, yt-dlp).

use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use slint::ComponentHandle;

use crate::{
    domain::{
        i18n,
        runtime_setup::{
            EngineInstallStatus, EngineKind, all_engine_specs, expected_manual_filename,
            missing_engines_count, progress_ratio,
        },
    },
    infra::{engine_installer, hardware_probe::detect_hardware_profile},
    ui::{MainWindow, StatusTone},
};

use super::{AppState, engine_setup_ui::sync_engine_rows_to_ui, settings_view, shell};

pub enum EngineUiEvent {
    ProbeCompleted {
        statuses: Vec<(EngineKind, EngineInstallStatus)>,
        gpu_name: Option<String>,
        auto_prompt: bool,
    },
    StageUpdated {
        kind: EngineKind,
        status: EngineInstallStatus,
    },
    ManualPicked {
        kind: EngineKind,
        path: Option<PathBuf>,
    },
}

pub struct EngineSetupUiState {
    pub(super) statuses: HashMap<EngineKind, EngineInstallStatus>,
    pub(super) gpu_name: Option<String>,
    cancels: HashMap<EngineKind, Arc<AtomicBool>>,
    pending_events: Arc<Mutex<Vec<EngineUiEvent>>>,
    picking_manual: bool,
    prompted_once: bool,
}

impl Default for EngineSetupUiState {
    fn default() -> Self {
        let mut statuses = HashMap::new();
        for spec in all_engine_specs() {
            statuses.insert(spec.kind, EngineInstallStatus::Missing);
        }
        Self {
            statuses,
            gpu_name: None,
            cancels: HashMap::new(),
            pending_events: Arc::new(Mutex::new(Vec::new())),
            picking_manual: false,
            prompted_once: false,
        }
    }
}

pub fn wire_engine_setup_view(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let bin_dir_text = state.borrow().paths.bin_dir.display().to_string();
    ui.set_engine_bin_dir(bin_dir_text.into());

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_engine_setup_action(move |act, id| {
        if let Some(win) = weak.upgrade() {
            handle_engine_action(&win, &st, act.as_str(), id.as_str());
        }
    });

    probe_engines_async(state, true);
}

pub fn open_dialog(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    win.set_engine_setup_open(true);
    probe_engines_async(state, false);
}

pub fn drain_engine_updates(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let events = {
        let st = state.borrow();
        let es = st.engine_setup_ui.borrow();
        let mut g = match es.pending_events.lock() {
            Ok(lock) => lock,
            Err(_) => return,
        };
        std::mem::take(&mut *g)
    };
    if events.is_empty() {
        return;
    }

    let mut installed_any = false;
    let mut should_auto_open = false;

    for ev in events {
        apply_engine_event(win, state, ev, &mut installed_any, &mut should_auto_open);
    }

    sync_engine_rows_to_ui(win, state);
    if should_auto_open {
        win.set_engine_setup_open(true);
    }
    if installed_any {
        let st = state.borrow();
        st.playback.borrow_mut().engine.refresh_availability();
        st.subtitle_player
            .borrow_mut()
            .engine
            .refresh_availability();
        drop(st);
        settings_view::refresh_diagnostics_async(state);
        super::subtitle_view::refresh_hardware_status(win, state);
        super::youtube_view::refresh_engine_status(win, state);
    }
}

fn apply_engine_event(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    ev: EngineUiEvent,
    installed_any: &mut bool,
    should_auto_open: &mut bool,
) {
    match ev {
        EngineUiEvent::ProbeCompleted {
            statuses,
            gpu_name,
            auto_prompt,
        } => {
            let st = state.borrow();
            let mut es = st.engine_setup_ui.borrow_mut();
            es.gpu_name = gpu_name;
            for (k, st_val) in statuses {
                es.statuses.insert(k, st_val);
            }
            if auto_prompt && !es.prompted_once {
                es.prompted_once = true;
                let list: Vec<_> = all_engine_specs()
                    .iter()
                    .filter_map(|s| es.statuses.get(&s.kind).cloned())
                    .collect();
                if missing_engines_count(&list) > 0 {
                    *should_auto_open = true;
                }
            }
        }
        EngineUiEvent::StageUpdated { kind, status } => {
            let is_done = matches!(status, EngineInstallStatus::Available(_));
            let is_fail = matches!(status, EngineInstallStatus::Failed(_));
            if is_done {
                *installed_any = true;
            }
            if let EngineInstallStatus::Failed(ref msg) = status {
                shell::set_status(win, msg, StatusTone::Error);
            } else if is_done {
                shell::set_status(
                    win,
                    &format!(
                        "{} {} {}",
                        i18n::tr("Komponen", "Component"),
                        kind.id(),
                        i18n::tr("siap digunakan", "is ready")
                    ),
                    StatusTone::Ok,
                );
            }
            let st = state.borrow();
            let mut es = st.engine_setup_ui.borrow_mut();
            es.statuses.insert(kind, status);
            if is_done || is_fail {
                es.cancels.remove(&kind);
            }
        }
        EngineUiEvent::ManualPicked { kind, path } => {
            apply_manual_picked(win, state, kind, path, installed_any);
        }
    }
}

fn apply_manual_picked(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    kind: EngineKind,
    path: Option<PathBuf>,
    installed_any: &mut bool,
) {
    state.borrow().engine_setup_ui.borrow_mut().picking_manual = false;
    let Some(p) = path else { return };
    let bin_dir = state.borrow().paths.bin_dir.clone();
    match engine_installer::import_local_engine(kind, &p, &bin_dir) {
        Ok(dest) => {
            *installed_any = true;
            state.borrow().engine_setup_ui.borrow_mut().statuses.insert(
                kind,
                EngineInstallStatus::Available(dest.display().to_string()),
            );
            shell::set_status(
                win,
                &format!(
                    "{} {}",
                    i18n::tr("Berhasil mengimpor", "Successfully imported"),
                    kind.id()
                ),
                StatusTone::Ok,
            );
        }
        Err(err) => {
            let msg = err.to_string();
            state
                .borrow()
                .engine_setup_ui
                .borrow_mut()
                .statuses
                .insert(kind, EngineInstallStatus::Failed(msg.clone()));
            shell::set_status(win, &msg, StatusTone::Error);
        }
    }
}

fn handle_engine_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, id: &str) {
    match act {
        "close" => win.set_engine_setup_open(false),
        "download-one" => {
            if let Some(kind) = EngineKind::from_id(id) {
                start_download_batch(state, vec![kind]);
                sync_engine_rows_to_ui(win, state);
            }
        }
        "download-all" => {
            let kinds: Vec<EngineKind> = {
                let st = state.borrow();
                let es = st.engine_setup_ui.borrow();
                all_engine_specs()
                    .iter()
                    .map(|s| s.kind)
                    .filter(|k| {
                        matches!(
                            es.statuses.get(k),
                            Some(
                                EngineInstallStatus::Missing
                                    | EngineInstallStatus::Failed(_)
                                    | EngineInstallStatus::NeedsGpuUpgrade(_)
                            ) | None
                        )
                    })
                    .collect()
            };
            if !kinds.is_empty() {
                start_download_batch(state, kinds);
                sync_engine_rows_to_ui(win, state);
            }
        }
        "cancel" => {
            if let Some(kind) = EngineKind::from_id(id) {
                let st = state.borrow();
                let mut es = st.engine_setup_ui.borrow_mut();
                if let Some(flag) = es.cancels.get(&kind) {
                    flag.store(true, Ordering::Relaxed);
                }
                es.statuses.insert(
                    kind,
                    EngineInstallStatus::Failed(
                        i18n::tr("unduhan dibatalkan", "download cancelled").into(),
                    ),
                );
                drop(es);
                drop(st);
                sync_engine_rows_to_ui(win, state);
            }
        }
        "import" => {
            if let Some(kind) = EngineKind::from_id(id) {
                pick_manual_engine_async(state, kind);
            }
        }
        _ => {}
    }
}

fn probe_engines_async(state: &Rc<RefCell<AppState>>, auto_prompt: bool) {
    let (ff_custom, slot) = {
        let st = state.borrow();
        let ff = st.settings.ffmpeg_dir.as_deref().map(PathBuf::from);
        let slot = Arc::clone(&st.engine_setup_ui.borrow().pending_events);
        (ff, slot)
    };
    thread::spawn(move || {
        let gpu_name = detect_hardware_profile(None).gpu_name;
        let statuses: Vec<(EngineKind, EngineInstallStatus)> = all_engine_specs()
            .iter()
            .map(|s| {
                (
                    s.kind,
                    engine_installer::detect_engine_status(s.kind, ff_custom.as_deref()),
                )
            })
            .collect();
        if let Ok(mut g) = slot.lock() {
            g.push(EngineUiEvent::ProbeCompleted {
                statuses,
                gpu_name,
                auto_prompt,
            });
        }
    });
}

fn start_download_batch(state: &Rc<RefCell<AppState>>, kinds: Vec<EngineKind>) {
    let (bin_dir, slot, pairs) = {
        let st = state.borrow();
        let mut es = st.engine_setup_ui.borrow_mut();
        let mut pairs = Vec::with_capacity(kinds.len());
        for kind in kinds {
            if matches!(
                es.statuses.get(&kind),
                Some(
                    EngineInstallStatus::Downloading { .. }
                        | EngineInstallStatus::Verifying
                        | EngineInstallStatus::Extracting
                )
            ) {
                continue;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            es.cancels.insert(kind, Arc::clone(&cancel));
            es.statuses.insert(
                kind,
                EngineInstallStatus::Downloading {
                    downloaded: 0,
                    total: 0,
                },
            );
            pairs.push((kind, cancel));
        }
        (
            st.paths.bin_dir.clone(),
            Arc::clone(&es.pending_events),
            pairs,
        )
    };
    if pairs.is_empty() {
        return;
    }

    thread::spawn(move || {
        for (kind, cancel) in pairs {
            let slot_p = Arc::clone(&slot);
            let mut last_pct: i32 = -1;
            let res =
                engine_installer::download_and_install_engine(kind, &bin_dir, cancel, |stage| {
                    let emit = match &stage {
                        EngineInstallStatus::Downloading { downloaded, total } => {
                            let pct = (progress_ratio(*downloaded, *total) * 100.0) as i32;
                            if pct != last_pct {
                                last_pct = pct;
                                true
                            } else {
                                false
                            }
                        }
                        _ => true,
                    };
                    if emit && let Ok(mut g) = slot_p.lock() {
                        g.push(EngineUiEvent::StageUpdated {
                            kind,
                            status: stage,
                        });
                    }
                });
            if let Err(err) = res
                && let Ok(mut g) = slot.lock()
            {
                g.push(EngineUiEvent::StageUpdated {
                    kind,
                    status: EngineInstallStatus::Failed(err.to_string()),
                });
            }
        }
    });
}

fn pick_manual_engine_async(state: &Rc<RefCell<AppState>>, kind: EngineKind) {
    let slot = {
        let st = state.borrow();
        let mut es = st.engine_setup_ui.borrow_mut();
        if es.picking_manual {
            return;
        }
        es.picking_manual = true;
        Arc::clone(&es.pending_events)
    };
    let expected = expected_manual_filename(kind);
    thread::spawn(move || {
        let path = rfd::FileDialog::new()
            .set_title(format!(
                "{} {expected}",
                i18n::tr("Pilih berkas", "Select file")
            ))
            .pick_file();
        if let Ok(mut g) = slot.lock() {
            g.push(EngineUiEvent::ManualPicked { kind, path });
        }
    });
}
