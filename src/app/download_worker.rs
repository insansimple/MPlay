//! Worker latar belakang Download Manager & aksi instalasi Ekstensi Chrome (Plan 29).

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    domain::downloader::{DownloadError, DownloadStatus, DownloadTask, compute_eta_secs},
    infra::{
        chrome_host_reg::{
            ensure_extension_folder_ready, open_chrome_extensions_and_folder,
            probe_chrome_extension_status, register_native_messaging_host,
            unregister_native_messaging_host,
        },
        downloader::{DownloadProgressUpdate, run_download_task},
        storage::StorageWorker,
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, download_view::DownloadUiState, shell};

pub(super) type LoadTasksSlot = Arc<Mutex<Option<Result<Vec<DownloadTask>, String>>>>;

pub enum WorkerEvent {
    Progress(DownloadProgressUpdate),
    Finished {
        task_id: i64,
        result: Result<PathBuf, DownloadError>,
    },
}

pub fn load_tasks_async(storage: &StorageWorker, slot: LoadTasksSlot) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        let _ = db.recover_interrupted_downloads();
        let res = db.list_download_tasks().map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal memuat antrean downloader");
    }
}

pub fn persist_insert_task(
    storage: &StorageWorker,
    mut task: DownloadTask,
    done_tx: mpsc::Sender<DownloadTask>,
) {
    if let Err(err) = storage.submit(Box::new(move |db| match db.insert_download_task(&task) {
        Ok(id) => {
            task.id = id;
            let _ = done_tx.send(task);
        }
        Err(err) => {
            tracing::warn!(error = %err, "gagal menyimpan tugas unduhan baru");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim insert download task");
    }
}

pub fn persist_task_state(storage: &StorageWorker, task: DownloadTask) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(db_err) = db.save_download_task_state(&task) {
            tracing::warn!(error = %db_err, "gagal memperbarui status unduhan");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim update download task");
    }
}

pub fn persist_delete_task(storage: &StorageWorker, id: i64) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(db_err) = db.delete_download_task(id) {
            tracing::warn!(error = %db_err, "gagal menghapus tugas unduhan");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim delete download task");
    }
}

pub fn persist_clear_finished(storage: &StorageWorker) {
    if let Err(err) = storage.submit(Box::new(|db| {
        if let Err(db_err) = db.clear_finished_downloads() {
            tracing::warn!(error = %db_err, "gagal membersihkan daftar unduhan selesai");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim clear_finished_downloads");
    }
}

pub fn schedule_pending_tasks(
    du: &mut DownloadUiState,
    storage: &StorageWorker,
    max_concurrent: u8,
    segments_per_file: u8,
    speed_limit_kbps: u32,
    custom_ffmpeg_dir: Option<PathBuf>,
) -> bool {
    let cap = usize::from(max_concurrent.clamp(1, 8));
    let mut changed = false;
    while du.cancel_flags.len() < cap {
        let Some(idx) = du.tasks.iter().position(|t| {
            t.status == DownloadStatus::Queued && !du.cancel_flags.contains_key(&t.id)
        }) else {
            break;
        };
        let task_id = du.tasks[idx].id;
        if task_id <= 0 {
            break;
        }
        du.tasks[idx].status = DownloadStatus::Downloading;
        du.tasks[idx].error_message = None;
        let snapshot = du.tasks[idx].clone();
        persist_task_state(storage, snapshot.clone());

        let cancel = Arc::new(AtomicBool::new(false));
        du.cancel_flags.insert(task_id, Arc::clone(&cancel));
        let tx = du.worker_tx.clone();
        let ff_dir = custom_ffmpeg_dir.clone();

        thread::spawn(move || {
            let tx_prog = tx.clone();
            let res = run_download_task(
                &snapshot,
                segments_per_file,
                speed_limit_kbps,
                ff_dir.as_deref(),
                cancel,
                move |upd| {
                    let _ = tx_prog.send(WorkerEvent::Progress(upd));
                },
            );
            let _ = tx.send(WorkerEvent::Finished {
                task_id,
                result: res,
            });
        });
        changed = true;
    }
    changed
}

pub fn apply_worker_event(
    du: &mut DownloadUiState,
    storage: &StorageWorker,
    ev: WorkerEvent,
) -> Option<(String, bool)> {
    match ev {
        WorkerEvent::Progress(upd) => {
            if let Some(ratio) = upd.progress_ratio {
                du.live_ratios.insert(upd.task_id, ratio.clamp(0.0, 1.0));
            }
            if let Some(t) = du.tasks.iter_mut().find(|t| t.id == upd.task_id) {
                t.total_bytes = upd.total_bytes.max(t.total_bytes);
                t.downloaded_bytes = upd.downloaded_bytes;
                t.speed_bps = upd.speed_bps;
                t.active_connections = upd.active_connections;
                t.supports_range = upd.supports_range;
                t.eta_secs = compute_eta_secs(t.total_bytes, t.downloaded_bytes, t.speed_bps);
                if upd.etag.is_some() {
                    t.etag = upd.etag;
                }
                if let Some(name) = upd.resolved_filename {
                    t.filename = name;
                }
                if let Some(cat) = upd.resolved_category {
                    t.category = cat;
                }
                if !upd.segments.is_empty() {
                    t.segments = upd.segments;
                }
            }
            None
        }
        WorkerEvent::Finished { task_id, result } => {
            du.cancel_flags.remove(&task_id);
            du.live_ratios.remove(&task_id);
            if let Some(deleted_task) = du.pending_file_deletes.remove(&task_id) {
                delete_task_files_from_disk(&deleted_task);
                if let Ok(final_path) = result
                    && final_path.is_file()
                {
                    let _ = std::fs::remove_file(final_path);
                }
                return None;
            }
            let t = du.tasks.iter_mut().find(|t| t.id == task_id)?;
            t.speed_bps = 0;
            t.eta_secs = 0;
            t.active_connections = 0;
            let mut banner = None;
            match result {
                Ok(final_path) => {
                    t.status = DownloadStatus::Completed;
                    t.completed_at = Some(now_unix_secs());
                    if let Some(name) = final_path.file_name().and_then(|n| n.to_str()) {
                        t.filename = name.to_string();
                    }
                    if let Some(parent) = final_path.parent() {
                        t.target_dir = parent.to_path_buf();
                    }
                    if let Ok(meta) = std::fs::metadata(&final_path) {
                        t.total_bytes = meta.len();
                        t.downloaded_bytes = meta.len();
                    }
                    t.error_message = None;
                    banner = Some((format!("Unduhan selesai: {}", t.filename), true));
                }
                Err(DownloadError::Interrupted) => {
                    if t.status != DownloadStatus::Canceled {
                        t.status = DownloadStatus::Paused;
                    }
                }
                Err(err) => {
                    t.status = DownloadStatus::Failed;
                    t.error_message = Some(err.to_string());
                    banner = Some((format!("Unduhan gagal: {}", t.filename), false));
                }
            }
            persist_task_state(storage, t.clone());
            banner
        }
    }
}

pub fn handle_extension_dialog_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    let data_dir = state.borrow().paths.data_dir.clone();
    match act {
        "ext-prepare-and-open" => match ensure_extension_folder_ready(&data_dir) {
            Ok(dir) => {
                let _ = register_native_messaging_host(&data_dir, "");
                refresh_ext_status_in_ui(win, state);
                open_chrome_extensions_and_folder(&dir);
                let mut d = win.get_downloader();
                d.chrome_ext_dir = dir.to_string_lossy().into_owned().into();
                d.chrome_status_text = "Folder ekstensi disiapkan & Native Host otomatis terdaftar. Di Chrome aktifkan Developer mode -> Load unpacked.".into();
                win.set_downloader(d);
                shell::set_status(win, "Ekstensi siap & Native Host terdaftar", StatusTone::Ok);
            }
            Err(err) => {
                let mut d = win.get_downloader();
                d.chrome_status_text = err.to_string().into();
                win.set_downloader(d);
                shell::set_status(win, &err.to_string(), StatusTone::Error);
            }
        },
        "ext-copy-dir" => {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(param.to_string());
                let mut d = win.get_downloader();
                d.chrome_status_text = "Lokasi folder ekstensi disalin ke papan klip.".into();
                win.set_downloader(d);
                shell::set_status(win, "Path folder disalin", StatusTone::Ok);
            }
        }
        "ext-register-host" => match register_native_messaging_host(&data_dir, param) {
            Ok(_) => {
                {
                    let mut st = state.borrow_mut();
                    st.settings.downloader.extension_id = param.trim().to_string();
                    st.persist_settings();
                }
                refresh_ext_status_in_ui(win, state);
                let mut d = win.get_downloader();
                d.chrome_status_text =
                    "Native Messaging Host berhasil didaftarkan untuk Chrome.".into();
                win.set_downloader(d);
                shell::set_status(win, "Native Messaging Chrome terdaftar", StatusTone::Ok);
            }
            Err(err) => {
                let mut d = win.get_downloader();
                d.chrome_status_text = err.to_string().into();
                win.set_downloader(d);
                shell::set_status(win, &err.to_string(), StatusTone::Error);
            }
        },
        "ext-unregister-host" => {
            let _ = unregister_native_messaging_host(&data_dir);
            refresh_ext_status_in_ui(win, state);
            let mut d = win.get_downloader();
            d.chrome_status_text = "Registrasi Native Messaging Host dicabut.".into();
            win.set_downloader(d);
            shell::set_status(win, "Native Host dicabut", StatusTone::Info);
        }
        "ext-refresh-status" => {
            refresh_ext_status_in_ui(win, state);
        }
        _ => return false,
    }
    true
}

pub fn refresh_ext_status_in_ui(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (data_dir, last_seen, bridge_port, bridge_token, ext_id) = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        let last_seen = du.bridge.as_ref().map(|b| b.last_seen_unix()).unwrap_or(0);
        let port = du
            .bridge
            .as_ref()
            .map(|b| b.port())
            .unwrap_or(st.settings.downloader.bridge_port);
        (
            st.paths.data_dir.clone(),
            last_seen,
            port,
            st.settings.downloader.bridge_token.clone(),
            st.settings.downloader.extension_id.clone(),
        )
    };
    let probe = probe_chrome_extension_status(&data_dir, last_seen);
    let mut d = win.get_downloader();
    d.chrome_ext_dir = probe.extension_dir.to_string_lossy().into_owned().into();
    d.chrome_native_registered = probe.native_host_registered;
    d.chrome_connected_recently = probe.connected_recently;
    d.chrome_ext_installed = probe.installed_or_ready;
    d.chrome_bridge_port = i32::from(bridge_port);
    d.chrome_bridge_token = bridge_token.into();
    if d.chrome_ext_id.is_empty() && !ext_id.is_empty() {
        d.chrome_ext_id = ext_id.into();
    }
    win.set_downloader(d);
}

pub fn open_folder_and_select(path: &Path) {
    #[cfg(windows)]
    {
        if path.is_file() {
            let _ = Command::new("explorer")
                .args(["/select,", &path.to_string_lossy()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            return;
        }
        let target = if path.is_dir() {
            path.to_path_buf()
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        let _ = Command::new("explorer")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let dir = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let _ = Command::new("xdg-open").arg(dir).spawn();
    }
}

pub fn default_download_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|d| d.join("MPlay")))
        .unwrap_or_else(|| PathBuf::from("downloads"))
}

pub fn cancel_all_workers(flags: &mut HashMap<i64, Arc<AtomicBool>>) {
    for flag in flags.values() {
        flag.store(true, Ordering::Relaxed);
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Menghapus berkas final, `.mpart`, maupun potongan sementara `yt-dlp` milik tugas unduhan.
pub(super) fn delete_task_files_from_disk(task: &DownloadTask) {
    let final_path = task.final_path();
    if final_path.is_file() {
        let _ = std::fs::remove_file(&final_path);
    }
    let part_path = task.part_path();
    if part_path.is_file() {
        let _ = std::fs::remove_file(&part_path);
    }

    let mut prefixes = Vec::new();
    if let Some(stem) = Path::new(&task.filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    {
        prefixes.push(format!("{stem}."));
    }
    let safe_title = crate::domain::youtube::sanitize_download_filename(&task.title);
    if !safe_title.is_empty() {
        prefixes.push(format!("{safe_title}."));
    }

    if let Ok(entries) = std::fs::read_dir(&task.target_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let matches_prefix = prefixes.iter().any(|pref| name.starts_with(pref));
            let is_temp_suffix = name.ends_with(".part")
                || name.ends_with(".ytdl")
                || name.ends_with(".mpart")
                || name.ends_with(".temp");
            if matches_prefix && is_temp_suffix {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::downloader::{DownloadCategory, DownloadEngineKind};

    #[test]
    fn deletes_final_part_and_ytdlp_fragments_without_touching_neighbors() {
        let dir = std::env::temp_dir().join(format!("mplay_del_dl_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let targets = [
            "Video Uji.mp4",
            "Video Uji.mp4.mpart",
            "Video Uji.f137.mp4.part",
            "Video Uji.mp4.ytdl",
        ];
        for n in targets.iter().chain(std::iter::once(&"Video Lain.mp4")) {
            std::fs::write(dir.join(n), b"data").unwrap();
        }
        let task = DownloadTask {
            id: 42,
            url: "https://example.com/video.mp4".into(),
            title: "Video Uji".into(),
            filename: "Video Uji.mp4".into(),
            target_dir: dir.clone(),
            category: DownloadCategory::Video,
            engine_kind: DownloadEngineKind::YtDlp,
            status: DownloadStatus::Completed,
            total_bytes: 4,
            downloaded_bytes: 4,
            speed_bps: 0,
            eta_secs: 0,
            active_connections: 0,
            supports_range: false,
            etag: None,
            referer: None,
            user_agent: None,
            custom_headers_json: None,
            quality_preset: None,
            error_message: None,
            created_at: 1,
            completed_at: Some(2),
            segments: Vec::new(),
        };
        delete_task_files_from_disk(&task);
        for n in targets {
            assert!(!dir.join(n).exists(), "{n} harus terhapus");
        }
        assert!(dir.join("Video Lain.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
