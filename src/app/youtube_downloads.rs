//! Pengelola unduhan video/audio YouTube ke folder lokal beserta pembaruan progres antrean.

use std::{
    cell::RefCell,
    path::Path,
    process::Command,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use slint::VecModel;

use crate::{
    domain::youtube::{
        YoutubeDownloadFormat, YoutubeDownloadProgress, YoutubeDownloadStatus, YoutubeDownloadTask,
        YoutubeVideoItem,
    },
    infra::youtube::downloader::{YoutubeDownloadRequest, download_youtube_media},
    ui::{MainWindow, StatusTone, YoutubeDownloadRow},
};

use super::{
    AppState, shell,
    youtube_ui::{YoutubeUiEvent, YoutubeUiState},
};

use std::path::PathBuf;

pub fn default_download_dir(fallback_root: &Path) -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|d| d.join("MPlay")))
        .unwrap_or_else(|| fallback_root.join("youtube_downloads"))
}

pub fn enqueue_download(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    item: &YoutubeVideoItem,
    format: YoutubeDownloadFormat,
) {
    let (task_id, output_dir, quality, custom_ffmpeg_dir, slot, cancel) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        yt.next_download_seq = yt.next_download_seq.saturating_add(1);
        let task_id = format!("ytdl-{}", yt.next_download_seq);
        let output_dir = yt.download_dir.clone();
        let quality = yt.quality;
        let cancel = Arc::new(AtomicBool::new(false));
        yt.download_cancels
            .insert(task_id.clone(), Arc::clone(&cancel));
        yt.downloads.insert(
            0,
            YoutubeDownloadTask {
                id: task_id.clone(),
                video_id: item.video_id.clone(),
                title: item.title.clone(),
                format,
                quality,
                output_dir: output_dir.display().to_string(),
                status: YoutubeDownloadStatus::Downloading,
                progress: 0.0,
                speed_label: String::new(),
                eta_label: String::new(),
                output_path: None,
            },
        );
        let ff = st.settings.ffmpeg_dir.as_deref().map(PathBuf::from);
        (
            task_id,
            output_dir,
            quality,
            ff,
            Arc::clone(&yt.pending_events),
            cancel,
        )
    };

    sync_downloads_to_ui(win, &state.borrow().youtube_ui);
    shell::set_status(
        win,
        &format!("Mengunduh {} ({})...", item.title, format.label()),
        StatusTone::Info,
    );

    let req = YoutubeDownloadRequest {
        url: item.watch_url.clone(),
        title: item.title.clone(),
        format,
        quality,
        output_dir,
        custom_ffmpeg_dir,
    };

    thread::spawn(move || {
        let mut last_pct: i32 = -1;
        let mut last_merging = false;
        let res = download_youtube_media(&req, cancel, |prog| {
            let pct = (prog.ratio * 100.0).round() as i32;
            if pct != last_pct || prog.merging != last_merging {
                last_pct = pct;
                last_merging = prog.merging;
                if let Ok(mut g) = slot.lock() {
                    g.push(YoutubeUiEvent::DownloadProgress {
                        task_id: task_id.clone(),
                        progress: prog,
                    });
                }
            }
        });
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::DownloadFinished {
                task_id,
                result: res.map_err(|e| e.to_string()),
            });
        }
    });
}

pub fn apply_download_progress(
    yt: &mut YoutubeUiState,
    task_id: &str,
    prog: YoutubeDownloadProgress,
) {
    let Some(task) = yt.downloads.iter_mut().find(|d| d.id == task_id) else {
        return;
    };
    if matches!(task.status, YoutubeDownloadStatus::Canceled) {
        return;
    }
    task.progress = prog.ratio;
    task.speed_label = prog.speed_label.unwrap_or_default();
    task.eta_label = prog.eta_label.unwrap_or_default();
    task.status = if prog.merging {
        YoutubeDownloadStatus::Merging
    } else {
        YoutubeDownloadStatus::Downloading
    };
}

pub fn apply_download_finished(
    win: &MainWindow,
    yt: &mut YoutubeUiState,
    task_id: &str,
    result: Result<PathBuf, String>,
) {
    yt.download_cancels.remove(task_id);
    let Some(task) = yt.downloads.iter_mut().find(|d| d.id == task_id) else {
        return;
    };
    match result {
        Ok(path) => {
            task.progress = 1.0;
            task.output_path = Some(path.display().to_string());
            task.status = YoutubeDownloadStatus::Completed;
            shell::set_status(
                win,
                &format!("Unduhan selesai: {}", task.title),
                StatusTone::Ok,
            );
        }
        Err(msg) => {
            if msg.contains("dibatalkan") || matches!(task.status, YoutubeDownloadStatus::Canceled)
            {
                task.status = YoutubeDownloadStatus::Canceled;
                shell::set_status(
                    win,
                    crate::domain::i18n::tr(
                        "Unduhan YouTube dibatalkan",
                        "YouTube download cancelled",
                    ),
                    StatusTone::Warn,
                );
            } else {
                task.status = YoutubeDownloadStatus::Failed(msg.clone());
                shell::set_status(
                    win,
                    &format!(
                        "{}: {msg}",
                        crate::domain::i18n::tr("Gagal mengunduh", "Download failed")
                    ),
                    StatusTone::Error,
                );
            }
        }
    }
}

pub fn cancel_download(win: &MainWindow, state: &Rc<RefCell<AppState>>, task_id: &str) {
    let st = state.borrow();
    let mut yt = st.youtube_ui.borrow_mut();
    if let Some(flag) = yt.download_cancels.get(task_id) {
        flag.store(true, Ordering::Relaxed);
    }
    if let Some(task) = yt.downloads.iter_mut().find(|d| d.id == task_id) {
        task.status = YoutubeDownloadStatus::Canceled;
    }
    drop(yt);
    sync_downloads_to_ui(win, &st.youtube_ui);
}

pub fn dismiss_download(win: &MainWindow, state: &Rc<RefCell<AppState>>, task_id: &str) {
    let st = state.borrow();
    st.youtube_ui
        .borrow_mut()
        .downloads
        .retain(|d| d.id != task_id);
    sync_downloads_to_ui(win, &st.youtube_ui);
}

pub fn open_download_folder(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    task_id: Option<&str>,
) {
    let (dir, exact_file) = {
        let st = state.borrow();
        let yt = st.youtube_ui.borrow();
        let exact = task_id
            .and_then(|id| yt.downloads.iter().find(|d| d.id == id))
            .and_then(|d| d.output_path.as_deref())
            .map(PathBuf::from)
            .filter(|p| p.is_file());
        (yt.download_dir.clone(), exact)
    };
    let _ = std::fs::create_dir_all(&dir);
    let res = if cfg!(windows) {
        if let Some(file) = exact_file {
            Command::new("explorer")
                .args(["/select,", &file.to_string_lossy()])
                .spawn()
        } else {
            Command::new("explorer").arg(&dir).spawn()
        }
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&dir).spawn()
    } else {
        Command::new("xdg-open").arg(&dir).spawn()
    };
    if let Err(err) = res {
        shell::set_status(
            win,
            &format!("Gagal membuka folder unduhan: {err}"),
            StatusTone::Warn,
        );
    }
}

pub fn pick_download_dir_async(state: &Rc<RefCell<AppState>>) {
    let (current, slot) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if yt.picking_dir {
            return;
        }
        yt.picking_dir = true;
        (yt.download_dir.clone(), Arc::clone(&yt.pending_events))
    };
    thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title("Pilih Folder Simpan Unduhan YouTube")
            .set_directory(&current)
            .pick_folder();
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::DownloadDirPicked(picked));
        }
    });
}

pub fn sync_downloads_to_ui(win: &MainWindow, yt_ui: &Rc<RefCell<YoutubeUiState>>) {
    let yt = yt_ui.borrow();
    let rows: Vec<YoutubeDownloadRow> = yt
        .downloads
        .iter()
        .map(|d| {
            let (status_label, busy, completed, failed) = match &d.status {
                YoutubeDownloadStatus::Downloading => {
                    let pct = (d.progress * 100.0).round() as i32;
                    let text = if d.speed_label.is_empty() {
                        format!("{pct}%")
                    } else {
                        format!("{pct}%  {}", d.speed_label)
                    };
                    (text, true, false, false)
                }
                YoutubeDownloadStatus::Merging => (
                    crate::domain::i18n::tr("Menggabungkan AV...", "Merging AV...").into(),
                    true,
                    false,
                    false,
                ),
                YoutubeDownloadStatus::Completed => (
                    crate::domain::i18n::tr("Selesai", "Done").into(),
                    false,
                    true,
                    false,
                ),
                YoutubeDownloadStatus::Canceled => (
                    crate::domain::i18n::tr("Dibatalkan", "Cancelled").into(),
                    false,
                    false,
                    false,
                ),
                YoutubeDownloadStatus::Failed(msg) => (
                    format!("{}: {msg}", crate::domain::i18n::tr("Gagal", "Failed")),
                    false,
                    false,
                    true,
                ),
            };
            YoutubeDownloadRow {
                id: d.id.clone().into(),
                title: d.title.clone().into(),
                format_label: d.format.id().to_ascii_uppercase().into(),
                status_label: status_label.into(),
                progress: d.progress,
                busy,
                completed,
                failed,
            }
        })
        .collect();
    win.set_yt_downloads(Rc::new(VecModel::from(rows)).into());
}
