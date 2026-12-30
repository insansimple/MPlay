//! Handler aksi UI, antrean tugas, kontrol jeda/lanjut/hapus, dan konversi baris UI Downloader.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    thread,
};

use crate::{
    domain::downloader::{
        BridgeDownloadPayload, DownloadCategory, DownloadEngineKind, DownloadStatus, DownloadTask,
        classify_category_by_ext, infer_filename_from_headers_or_url, sanitize_filename_strict,
        should_use_ytdlp_for_url, validate_download_url,
    },
    infra::chrome_host_reg::{ensure_extension_folder_ready, register_native_messaging_host},
    ui::{MainWindow, StatusTone},
};

use super::{
    AppState,
    download_view::{resolve_target_dir, sync_tasks_to_ui},
    download_worker, input, shell,
};

pub(super) fn handle_downloader_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    id: i32,
    param: &str,
) {
    if download_worker::handle_extension_dialog_action(win, state, act, param) {
        return;
    }
    match act {
        "open-add-dialog" => set_add_dialog_open(win, true),
        "close-add-dialog" => set_add_dialog_open(win, false),
        "open-ext-dialog" => {
            let data_dir = state.borrow().paths.data_dir.clone();
            let _ = ensure_extension_folder_ready(&data_dir);
            let _ = register_native_messaging_host(&data_dir, "");
            download_worker::refresh_ext_status_in_ui(win, state);
            let mut d = win.get_downloader();
            d.ext_dialog_open = true;
            win.set_downloader(d);
        }
        "close-ext-dialog" => {
            let mut d = win.get_downloader();
            d.ext_dialog_open = false;
            win.set_downloader(d);
        }
        "submit-add-dialog" => submit_add_dialog(win, state, param),
        "set-filter" => {
            state.borrow().download_ui.borrow_mut().filter_key = param.to_string();
            let mut d = win.get_downloader();
            d.filter_key = param.into();
            win.set_downloader(d);
            sync_tasks_to_ui(win, state);
        }
        "set-speed-limit" => {
            let kbps = param.trim().parse::<u32>().unwrap_or(0);
            {
                let mut st = state.borrow_mut();
                st.settings.downloader.speed_limit_kbps = kbps;
                st.persist_settings();
            }
            let mut d = win.get_downloader();
            d.speed_limit_kbps = i32::try_from(kbps).unwrap_or(0);
            win.set_downloader(d);
            shell::set_status(
                win,
                crate::domain::i18n::tr("Batas kecepatan diperbarui", "Speed limit updated"),
                StatusTone::Info,
            );
        }
        "set-max-concurrent" => {
            let n = param.trim().parse::<u8>().unwrap_or(3).clamp(1, 8);
            {
                let mut st = state.borrow_mut();
                st.settings.downloader.max_concurrent = n;
                st.persist_settings();
            }
            let mut d = win.get_downloader();
            d.max_concurrent = i32::from(n);
            win.set_downloader(d);
            schedule_now(win, state);
        }
        "pick-default-dir" => trigger_folder_pick(state),
        "pause-all" => pause_all_tasks(win, state),
        "resume-all" => resume_all_tasks(win, state),
        "clear-finished" => clear_finished_tasks(win, state),
        "refresh" => {
            let (storage, slot) = {
                let st = state.borrow();
                (
                    Rc::clone(&st.storage),
                    Arc::clone(&st.download_ui.borrow().pending_load),
                )
            };
            download_worker::load_tasks_async(&storage, slot);
        }
        "row-pause" => pause_single_task(win, state, i64::from(id)),
        "row-resume" => resume_single_task(win, state, i64::from(id)),
        "row-open-media" => open_completed_in_mplay(win, state, i64::from(id)),
        "row-open-folder" => open_completed_folder(state, i64::from(id)),
        "row-delete" => delete_single_task(win, state, i64::from(id)),
        _ => {}
    }
}

fn set_add_dialog_open(win: &MainWindow, open: bool) {
    let mut d = win.get_downloader();
    d.add_dialog_open = open;
    win.set_downloader(d);
}

fn submit_add_dialog(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let parts: Vec<&str> = raw.splitn(5, '\n').collect();
    let url = parts.first().copied().unwrap_or("").trim().to_string();
    let title = parts.get(1).copied().unwrap_or("").trim().to_string();
    let quality = parts.get(2).copied().unwrap_or("direct").trim().to_string();
    let referer = parts.get(3).copied().unwrap_or("").trim().to_string();
    let segs = parts
        .get(4)
        .and_then(|s| s.trim().parse::<u8>().ok())
        .unwrap_or(4)
        .clamp(1, 16);

    {
        let mut st = state.borrow_mut();
        st.settings.downloader.segments_per_file = segs;
        st.persist_settings();
    }

    enqueue_from_payload(
        win,
        state,
        BridgeDownloadPayload {
            url,
            title,
            referer: (!referer.is_empty()).then_some(referer),
            quality: (!quality.is_empty() && quality != "direct").then_some(quality),
            auto_start: true,
            ..Default::default()
        },
    );

    let mut d = win.get_downloader();
    d.add_dialog_open = false;
    d.add_url = "".into();
    d.add_title = "".into();
    d.add_referer = "".into();
    win.set_downloader(d);
}

pub(super) fn enqueue_from_payload(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    payload: BridgeDownloadPayload,
) {
    let valid_url = match validate_download_url(&payload.url) {
        Ok(u) => u,
        Err(err) => {
            shell::set_status(win, &err.to_string(), StatusTone::Error);
            return;
        }
    };
    let use_yt = should_use_ytdlp_for_url(&valid_url, payload.quality.as_deref());
    let filename = payload
        .filename
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| sanitize_filename_strict(s, None))
        .unwrap_or_else(|| {
            infer_filename_from_headers_or_url(&valid_url, None, use_yt.then_some("mp4"))
        });
    let title = if payload.title.trim().is_empty() {
        filename.clone()
    } else {
        payload.title.trim().to_string()
    };
    let category = if use_yt {
        DownloadCategory::Video
    } else {
        classify_category_by_ext(&filename)
    };
    let engine_kind = if use_yt {
        DownloadEngineKind::YtDlp
    } else {
        DownloadEngineKind::HttpMulti
    };

    let (target_dir, storage, tx) = {
        let st = state.borrow();
        (
            resolve_target_dir(&st),
            Rc::clone(&st.storage),
            st.download_ui.borrow().insert_tx.clone(),
        )
    };

    let custom_headers_json = build_custom_headers_json(&payload);

    let task = DownloadTask {
        id: 0,
        url: valid_url,
        title: title.clone(),
        filename,
        target_dir,
        category,
        engine_kind,
        status: if payload.auto_start {
            DownloadStatus::Queued
        } else {
            DownloadStatus::Paused
        },
        total_bytes: 0,
        downloaded_bytes: 0,
        speed_bps: 0,
        eta_secs: 0,
        active_connections: 0,
        supports_range: false,
        etag: None,
        referer: payload.referer,
        user_agent: payload.user_agent,
        custom_headers_json,
        quality_preset: payload.quality,
        error_message: None,
        created_at: download_worker::now_unix_secs(),
        completed_at: None,
        segments: Vec::new(),
    };
    download_worker::persist_insert_task(&storage, task, tx);
    shell::set_status(
        win,
        &format!("Ditambahkan ke Downloader: {title}"),
        StatusTone::Ok,
    );
}

fn build_custom_headers_json(payload: &BridgeDownloadPayload) -> Option<String> {
    let mut custom_hdrs = serde_json::Map::new();
    if let Some(orig) = payload
        .origin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        custom_hdrs.insert("Origin".into(), serde_json::Value::String(orig.to_string()));
    }
    if let Some(cookie) = payload
        .cookie_header
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        custom_hdrs.insert(
            "Cookie".into(),
            serde_json::Value::String(cookie.to_string()),
        );
    }
    (!custom_hdrs.is_empty()).then(|| serde_json::to_string(&custom_hdrs).ok())?
}

fn schedule_now(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let changed = {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        let ff = st.settings.ffmpeg_dir.as_deref().map(PathBuf::from);
        download_worker::schedule_pending_tasks(
            &mut du,
            &st.storage,
            st.settings.downloader.max_concurrent,
            st.settings.downloader.segments_per_file,
            st.settings.downloader.speed_limit_kbps,
            ff,
        )
    };
    if changed {
        sync_tasks_to_ui(win, state);
    }
}

fn pause_single_task(win: &MainWindow, state: &Rc<RefCell<AppState>>, id: i64) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        if let Some(flag) = du.cancel_flags.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(t) = du.tasks.iter_mut().find(|t| t.id == id)
            && (t.status.is_active() || t.status == DownloadStatus::Queued)
        {
            t.status = DownloadStatus::Paused;
            t.speed_bps = 0;
            download_worker::persist_task_state(&st.storage, t.clone());
        }
    }
    sync_tasks_to_ui(win, state);
}

fn resume_single_task(win: &MainWindow, state: &Rc<RefCell<AppState>>, id: i64) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        if let Some(t) = du.tasks.iter_mut().find(|t| t.id == id)
            && matches!(
                t.status,
                DownloadStatus::Paused | DownloadStatus::Failed | DownloadStatus::Canceled
            )
        {
            t.status = DownloadStatus::Queued;
            t.error_message = None;
            download_worker::persist_task_state(&st.storage, t.clone());
        }
    }
    schedule_now(win, state);
    sync_tasks_to_ui(win, state);
}

fn pause_all_tasks(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        download_worker::cancel_all_workers(&mut du.cancel_flags);
        let mut updated = Vec::new();
        for t in &mut du.tasks {
            if matches!(
                t.status,
                DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Probing
            ) {
                t.status = DownloadStatus::Paused;
                t.speed_bps = 0;
                updated.push(t.clone());
            }
        }
        for t in updated {
            download_worker::persist_task_state(&st.storage, t);
        }
    }
    sync_tasks_to_ui(win, state);
}

fn resume_all_tasks(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        let mut updated = Vec::new();
        for t in &mut du.tasks {
            if matches!(t.status, DownloadStatus::Paused | DownloadStatus::Failed) {
                t.status = DownloadStatus::Queued;
                t.error_message = None;
                updated.push(t.clone());
            }
        }
        for t in updated {
            download_worker::persist_task_state(&st.storage, t);
        }
    }
    schedule_now(win, state);
    sync_tasks_to_ui(win, state);
}

fn clear_finished_tasks(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        du.tasks.retain(|t| {
            !matches!(
                t.status,
                DownloadStatus::Completed | DownloadStatus::Canceled
            )
        });
        download_worker::persist_clear_finished(&st.storage);
    }
    sync_tasks_to_ui(win, state);
}

fn delete_single_task(win: &MainWindow, state: &Rc<RefCell<AppState>>, id: i64) {
    {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        let was_running = du.cancel_flags.contains_key(&id);
        if let Some(flag) = du.cancel_flags.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(pos) = du.tasks.iter().position(|t| t.id == id) {
            let task = du.tasks.remove(pos);
            download_worker::delete_task_files_from_disk(&task);
            if was_running {
                du.pending_file_deletes.insert(id, task);
            }
            download_worker::persist_delete_task(&st.storage, id);
        }
    }
    sync_tasks_to_ui(win, state);
}

fn open_completed_in_mplay(win: &MainWindow, state: &Rc<RefCell<AppState>>, id: i64) {
    let path = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        du.tasks
            .iter()
            .find(|t| t.id == id)
            .map(DownloadTask::final_path)
    };
    let Some(path) = path else {
        return;
    };
    if !path.is_file() {
        shell::set_status(
            win,
            "Berkas hasil unduhan tidak ditemukan di disk",
            StatusTone::Warn,
        );
        return;
    }
    input::open_media_path(win, state, path);
}

fn open_completed_folder(state: &Rc<RefCell<AppState>>, id: i64) {
    let path = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        du.tasks
            .iter()
            .find(|t| t.id == id)
            .map(DownloadTask::final_path)
    };
    if let Some(p) = path {
        download_worker::open_folder_and_select(&p);
    }
}

fn trigger_folder_pick(state: &Rc<RefCell<AppState>>) {
    let slot = {
        let st = state.borrow();
        let mut du = st.download_ui.borrow_mut();
        if du.picking_dir {
            return;
        }
        du.picking_dir = true;
        Arc::clone(&du.pending_dir_pick)
    };
    thread::spawn(move || {
        let chosen = rfd::FileDialog::new()
            .set_title("Pilih Folder Simpan Downloader MPlay")
            .pick_folder();
        if let Ok(mut g) = slot.lock() {
            *g = Some(chosen);
        }
    });
}
