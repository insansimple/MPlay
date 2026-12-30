//! Kontroler UI & jembatan Ekstensi Chrome untuk tab Downloader (Plan 29).

use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{
    domain::{
        downloader::{
            BridgeAction, BridgeRequest, DownloadCategory, DownloadStatus, DownloadTask,
            format_bytes, format_eta, format_speed, validate_download_url,
        },
        storage::ActivePageKind,
    },
    infra::chrome_bridge::ChromeLoopbackBridge,
    ui::{DownloadTaskRow, MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState,
    download_actions::{enqueue_from_payload, handle_downloader_action},
    download_worker::{self, LoadTasksSlot, WorkerEvent},
    playback, shell,
};

pub struct DownloadUiState {
    pub tasks: Vec<DownloadTask>,
    pub tasks_model: Rc<VecModel<DownloadTaskRow>>,
    pub filter_key: String,
    pub cancel_flags: HashMap<i64, Arc<AtomicBool>>,
    pub live_ratios: HashMap<i64, f32>,
    pub pending_file_deletes: HashMap<i64, DownloadTask>,
    pub worker_tx: mpsc::Sender<WorkerEvent>,
    worker_rx: mpsc::Receiver<WorkerEvent>,
    pub insert_tx: mpsc::Sender<DownloadTask>,
    insert_rx: mpsc::Receiver<DownloadTask>,
    pub pending_load: LoadTasksSlot,
    pub pending_dir_pick: Arc<Mutex<Option<Option<PathBuf>>>>,
    pub picking_dir: bool,
    pub bridge: Option<ChromeLoopbackBridge>,
    last_seen_bridge: i64,
}

impl DownloadUiState {
    pub fn new(settings: &crate::domain::downloader::DownloaderSettings) -> Self {
        let (worker_tx, worker_rx) = mpsc::channel();
        let (insert_tx, insert_rx) = mpsc::channel();
        let bridge = ChromeLoopbackBridge::start(
            settings.bridge_port,
            settings.bridge_token.clone(),
            settings.bridge_enabled,
        );
        Self {
            tasks: Vec::new(),
            tasks_model: Rc::new(VecModel::default()),
            filter_key: "all".into(),
            cancel_flags: HashMap::new(),
            live_ratios: HashMap::new(),
            pending_file_deletes: HashMap::new(),
            worker_tx,
            worker_rx,
            insert_tx,
            insert_rx,
            pending_load: Arc::new(Mutex::new(None)),
            pending_dir_pick: Arc::new(Mutex::new(None)),
            picking_dir: false,
            bridge,
            last_seen_bridge: 0,
        }
    }
}

pub fn wire_download_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    download_ui: &Rc<RefCell<DownloadUiState>>,
) {
    {
        let du = download_ui.borrow();
        ui.set_download_tasks(ModelRc::from(Rc::clone(&du.tasks_model)));
        let st = state.borrow();
        let mut d = ui.get_downloader();
        d.filter_key = "all".into();
        d.speed_limit_kbps = i32::try_from(st.settings.downloader.speed_limit_kbps).unwrap_or(0);
        d.max_concurrent = i32::from(st.settings.downloader.max_concurrent);
        d.default_dir = resolve_target_dir(&st)
            .to_string_lossy()
            .into_owned()
            .into();
        d.add_segments = i32::from(st.settings.downloader.segments_per_file);
        d.add_quality = "direct".into();
        d.view_state = VideoViewState::Loading;
        ui.set_downloader(d);
    }

    {
        let st = state.borrow();
        crate::infra::chrome_host_reg::sync_registered_native_host_if_present(
            &st.paths.data_dir,
            &st.settings.downloader.extension_id,
        );
    }
    download_worker::refresh_ext_status_in_ui(ui, state);
    let (storage, slot) = {
        let st = state.borrow();
        (
            Rc::clone(&st.storage),
            Arc::clone(&download_ui.borrow().pending_load),
        )
    };
    download_worker::load_tasks_async(&storage, slot);

    let weak = ui.as_weak();
    let st_ref = Rc::clone(state);
    ui.on_downloader_action(move |act, id, param| {
        if let Some(win) = weak.upgrade() {
            handle_downloader_action(&win, &st_ref, act.as_str(), id, param.as_str());
        }
    });
}

pub fn drain_download_updates(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let loaded = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        du.pending_load.lock().ok().and_then(|mut g| g.take())
    };
    if let Some(res) = loaded {
        match res {
            Ok(tasks) => {
                state.borrow().download_ui.borrow_mut().tasks = tasks;
                sync_tasks_to_ui(win, state);
            }
            Err(err) => {
                let mut d = win.get_downloader();
                d.view_state = VideoViewState::Failed;
                d.error_detail = err.into();
                win.set_downloader(d);
            }
        }
    }

    drain_folder_picker(win, state);
    drain_bridge_requests(win, state);
    drain_worker_and_insert_events(win, state);
}

fn drain_folder_picker(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let picked = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        du.pending_dir_pick.lock().ok().and_then(|mut g| g.take())
    };
    if let Some(folder_opt) = picked {
        state.borrow().download_ui.borrow_mut().picking_dir = false;
        if let Some(dir) = folder_opt {
            let dir_str = dir.to_string_lossy().into_owned();
            {
                let mut st = state.borrow_mut();
                st.settings.downloader.default_dir = Some(dir_str.clone());
                st.persist_settings();
            }
            let mut d = win.get_downloader();
            d.default_dir = dir_str.into();
            win.set_downloader(d);
            shell::set_status(
                win,
                crate::domain::i18n::tr(
                    "Folder simpan unduhan diperbarui",
                    "Download save folder updated",
                ),
                StatusTone::Ok,
            );
        }
    }
}

fn drain_bridge_requests(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (reqs, seen_now) = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        let reqs = du
            .bridge
            .as_ref()
            .map(ChromeLoopbackBridge::drain_requests)
            .unwrap_or_default();
        let seen = du
            .bridge
            .as_ref()
            .map(ChromeLoopbackBridge::last_seen_unix)
            .unwrap_or(0);
        (reqs, seen)
    };
    if seen_now > 0 {
        let prev_seen = state.borrow().download_ui.borrow().last_seen_bridge;
        if seen_now != prev_seen {
            state.borrow().download_ui.borrow_mut().last_seen_bridge = seen_now;
            download_worker::refresh_ext_status_in_ui(win, state);
        }
    }
    for req in reqs {
        handle_bridge_request(win, state, req);
    }
}

fn drain_worker_and_insert_events(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let mut dirty = false;
    let mut schedule_needed = false;
    let mut status_banners = Vec::new();

    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        while let Ok(task) = du.insert_rx.try_recv() {
            du.tasks.insert(0, task);
            dirty = true;
            schedule_needed = true;
        }
        while let Ok(ev) = du.worker_rx.try_recv() {
            if matches!(ev, WorkerEvent::Finished { .. }) {
                schedule_needed = true;
            }
            if let Some(b) = download_worker::apply_worker_event(&mut du, &st.storage, ev) {
                status_banners.push(b);
            }
            dirty = true;
        }
        let max_c = st.settings.downloader.max_concurrent;
        let segs = st.settings.downloader.segments_per_file;
        let limit = st.settings.downloader.speed_limit_kbps;
        let ff_dir = st.settings.ffmpeg_dir.as_deref().map(PathBuf::from);
        if schedule_needed
            && download_worker::schedule_pending_tasks(
                &mut du,
                &st.storage,
                max_c,
                segs,
                limit,
                ff_dir,
            )
        {
            dirty = true;
        }
        let active_cnt = du.cancel_flags.len();
        if let Some(ref br) = du.bridge {
            br.update_config(
                st.settings.downloader.bridge_enabled,
                &st.settings.downloader.bridge_token,
                active_cnt,
            );
        }
    }

    for (msg, ok) in status_banners {
        shell::set_status(
            win,
            &msg,
            if ok {
                StatusTone::Ok
            } else {
                StatusTone::Error
            },
        );
    }
    if dirty {
        sync_tasks_to_ui(win, state);
    }
}

pub fn handle_bridge_request(win: &MainWindow, state: &Rc<RefCell<AppState>>, req: BridgeRequest) {
    match req.action {
        BridgeAction::Ping => {
            download_worker::refresh_ext_status_in_ui(win, state);
        }
        BridgeAction::EnqueueDownload => {
            if let Some(p) = req.payload {
                enqueue_from_payload(win, state, p);
                shell::apply_page(win, ActivePageKind::Downloader);
                let mut st = state.borrow_mut();
                st.settings.active_page = ActivePageKind::Downloader;
                st.persist_settings();
            }
        }
        BridgeAction::PlayStream => {
            if let Some(p) = req.payload {
                match validate_download_url(&p.url) {
                    Ok(valid_url) => {
                        playback::open_stream_url(win, state, &valid_url, Some(&p.title), false);
                        shell::set_status(
                            win,
                            "Memutar stream dari Chrome di MPlay",
                            StatusTone::Info,
                        );
                    }
                    Err(err) => {
                        shell::set_status(win, &err.to_string(), StatusTone::Warn);
                    }
                }
            }
        }
    }
}

pub(super) fn sync_tasks_to_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (rows, empty_all, total_cnt, active_cnt, model) = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        let key = du.filter_key.as_str();
        let rows: Vec<DownloadTaskRow> = du
            .tasks
            .iter()
            .filter(|t| matches_filter(t, key))
            .map(|t| to_task_row(t, du.live_ratios.get(&t.id).copied()))
            .collect();
        let active_cnt = du
            .tasks
            .iter()
            .filter(|t| t.status.is_active() || t.status == DownloadStatus::Queued)
            .count();
        (
            rows,
            du.tasks.is_empty(),
            du.tasks.len(),
            active_cnt,
            Rc::clone(&du.tasks_model),
        )
    };

    // Perbarui baris di tempat bila urutan ID tidak berubah agar klik tombol Pause/Delete
    // tidak terputus akibat ListView menghancurkan elemen di tengah klik.
    let same_ids = model.row_count() == rows.len()
        && (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .zip(rows.iter())
            .all(|(cur, next)| cur.id == next.id);
    if same_ids {
        for (idx, next) in rows.into_iter().enumerate() {
            if model.row_data(idx).as_ref() != Some(&next) {
                model.set_row_data(idx, next);
            }
        }
    } else {
        model.set_vec(rows);
    }

    let mut d = win.get_downloader();
    d.view_state = if empty_all {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    };
    d.count_text = format!(
        "{total_cnt} {} | {active_cnt} {}",
        crate::domain::i18n::tr("tugas", "tasks"),
        crate::domain::i18n::tr("aktif", "active")
    )
    .into();
    win.set_downloader(d);
}

fn matches_filter(task: &DownloadTask, key: &str) -> bool {
    match key {
        "active" => task.status.is_active() || task.status == DownloadStatus::Queued,
        "completed" => task.status == DownloadStatus::Completed,
        "paused_failed" => matches!(
            task.status,
            DownloadStatus::Paused | DownloadStatus::Failed | DownloadStatus::Canceled
        ),
        "video" => task.category == DownloadCategory::Video,
        "audio" => task.category == DownloadCategory::Audio,
        "document" => task.category == DownloadCategory::Document,
        "archive" => task.category == DownloadCategory::Archive,
        _ => true,
    }
}

pub(super) fn resolve_target_dir(st: &AppState) -> PathBuf {
    st.settings
        .downloader
        .default_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(download_worker::default_download_dir)
}

fn to_task_row(t: &DownloadTask, live_ratio: Option<f32>) -> DownloadTaskRow {
    let prog = if t.total_bytes > 0 || t.status == DownloadStatus::Completed {
        t.progress_ratio()
    } else {
        live_ratio.unwrap_or(0.0).clamp(0.0, 1.0)
    };
    let tone = match t.status {
        DownloadStatus::Completed => StatusTone::Ok,
        DownloadStatus::Failed => StatusTone::Error,
        DownloadStatus::Downloading | DownloadStatus::Probing | DownloadStatus::Merging => {
            StatusTone::Info
        }
        DownloadStatus::Paused | DownloadStatus::Canceled => StatusTone::Warn,
        DownloadStatus::Queued => StatusTone::Neutral,
    };
    let size_text = if t.total_bytes > 0 {
        format!(
            "{} / {}",
            format_bytes(t.downloaded_bytes),
            format_bytes(t.total_bytes)
        )
    } else if t.downloaded_bytes > 0 {
        format_bytes(t.downloaded_bytes)
    } else {
        "-".into()
    };
    let host = t
        .url
        .split("//")
        .nth(1)
        .and_then(|s| s.split('/').next())
        .unwrap_or("")
        .to_string();
    let conn_txt = if t.active_connections > 0 {
        format!(
            "{} {}",
            t.active_connections,
            crate::domain::i18n::tr("koneksi", "conns")
        )
    } else {
        String::new()
    };

    DownloadTaskRow {
        id: i32::try_from(t.id).unwrap_or(0),
        title: t.title.clone().into(),
        filename: t.filename.clone().into(),
        category_label: t.category.label_localized().into(),
        source_host: host.into(),
        status_label: t.status.label_localized().into(),
        status_tone: tone,
        progress: prog,
        percent_text: format!("{}%", (prog * 100.0).round() as i32).into(),
        size_text: size_text.into(),
        speed_text: format_speed(t.speed_bps).into(),
        eta_text: format_eta(t.eta_secs).into(),
        connections_text: conn_txt.into(),
        error_text: t.error_message.clone().unwrap_or_default().into(),
        is_active: t.status.is_active() || t.status == DownloadStatus::Queued,
        is_paused: t.status == DownloadStatus::Paused,
        is_completed: t.status == DownloadStatus::Completed,
        is_failed: t.status == DownloadStatus::Failed,
    }
}
