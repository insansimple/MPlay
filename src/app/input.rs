//! Input universal (FR-UNI-01 & FR-UNI-02): argumen CLI, dialog berkas native, dan drag-and-drop OS.

use std::{
    cell::RefCell,
    env,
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
        media_kind::{
            AUDIO_EXTENSIONS, DOCUMENT_EXTENSIONS, IMAGE_EXTENSIONS, MARKDOWN_EXTENSIONS,
            MediaKind, PLAYLIST_EXTENSIONS, VIDEO_EXTENSIONS, all_supported_extensions,
            classify_path,
        },
        playback::PlaybackEngine,
    },
    ui::{MainWindow, StatusTone},
};

use super::{
    AppState, audio_view, convert_view, document_view, image_view, markdown_view, playback, shell,
    stream_view, subtitle_dialogs, video_settings, video_view,
};

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub", "idx"];
const EPG_EXTENSIONS: &[&str] = &["xml", "xmltv"];

/// Menampung hasil dialog berkas native yang dijalankan di thread terpisah agar tidak
/// bentrok dengan message loop COM/STA saat `libmpv` aktif memutar media.
#[derive(Clone, Default)]
pub struct PendingDialogs {
    dialog_open: Arc<AtomicBool>,
    picked_media: Arc<Mutex<Option<PathBuf>>>,
    picked_documents: Arc<Mutex<Option<Vec<PathBuf>>>>,
    picked_markdowns: Arc<Mutex<Option<Vec<PathBuf>>>>,
    picked_subtitle: Arc<Mutex<Option<PathBuf>>>,
    picked_queue_files: Arc<Mutex<Option<Vec<PathBuf>>>>,
    picked_stream_file: Arc<Mutex<Option<PathBuf>>>,
    picked_convert_files: Arc<Mutex<Option<Vec<PathBuf>>>>,
    picked_convert_folder: Arc<Mutex<Option<PathBuf>>>,
    picked_output_dir: Arc<Mutex<Option<PathBuf>>>,
}

impl PendingDialogs {
    pub fn try_begin(&self) -> bool {
        !self.dialog_open.swap(true, Ordering::SeqCst)
    }

    pub fn finish(&self) {
        self.dialog_open.store(false, Ordering::SeqCst);
    }
}

pub fn cli_media_arg() -> Option<PathBuf> {
    env::args_os().nth(1).map(PathBuf::from)
}

pub fn pick_and_open_media(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let dialogs = state.borrow().pending_dialogs.clone();
    if !dialogs.try_begin() {
        shell::set_status(ui, "Dialog berkas masih terbuka", StatusTone::Info);
        return;
    }

    let slot = Arc::clone(&dialogs.picked_media);
    let open_flag = Arc::clone(&dialogs.dialog_open);
    thread::spawn(move || {
        let all_exts = all_supported_extensions();
        let picked = rfd::FileDialog::new()
            .set_title("Pilih media untuk MPlay")
            .add_filter("Semua media", &all_exts)
            .add_filter("Video", VIDEO_EXTENSIONS)
            .add_filter("Audio", AUDIO_EXTENSIONS)
            .add_filter("Gambar", IMAGE_EXTENSIONS)
            .add_filter("Dokumen PDF", DOCUMENT_EXTENSIONS)
            .add_filter("Markdown & Teks", MARKDOWN_EXTENSIONS)
            .add_filter("Playlist", PLAYLIST_EXTENSIONS)
            .pick_file();
        if let Some(path) = picked
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(path);
        }
        open_flag.store(false, Ordering::SeqCst);
    });
}

pub fn pick_subtitle_async(state: &Rc<RefCell<AppState>>) {
    let dialogs = state.borrow().pending_dialogs.clone();
    if !dialogs.try_begin() {
        return;
    }

    let slot = Arc::clone(&dialogs.picked_subtitle);
    let open_flag = Arc::clone(&dialogs.dialog_open);
    thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title("Pilih berkas subtitle")
            .add_filter("Subtitle", SUBTITLE_EXTENSIONS)
            .pick_file();
        if let Some(path) = picked
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(path);
        }
        open_flag.store(false, Ordering::SeqCst);
    });
}

pub fn pick_audio_files_async(state: &Rc<RefCell<AppState>>) {
    pick_multi_files_into(
        state,
        "Tambah lagu ke antrian",
        "Audio",
        AUDIO_EXTENSIONS,
        |d| Arc::clone(&d.picked_queue_files),
    );
}

pub fn pick_m3u_async(state: &Rc<RefCell<AppState>>) {
    pick_file_into(
        state,
        "Pilih playlist M3U",
        "Playlist",
        PLAYLIST_EXTENSIONS,
        |d| Arc::clone(&d.picked_stream_file),
    );
}

pub fn pick_epg_async(state: &Rc<RefCell<AppState>>) {
    pick_file_into(
        state,
        "Pilih berkas EPG XMLTV",
        "XMLTV",
        EPG_EXTENSIONS,
        |d| Arc::clone(&d.picked_stream_file),
    );
}

pub fn pick_document_async(state: &Rc<RefCell<AppState>>) {
    pick_multi_files_into(
        state,
        "Pilih dokumen PDF",
        "Dokumen PDF",
        DOCUMENT_EXTENSIONS,
        |d| Arc::clone(&d.picked_documents),
    );
}

pub fn pick_markdown_async(state: &Rc<RefCell<AppState>>) {
    pick_multi_files_into(
        state,
        "Pilih dokumen Markdown atau teks",
        "Markdown & Teks",
        MARKDOWN_EXTENSIONS,
        |d| Arc::clone(&d.picked_markdowns),
    );
}

fn pick_multi_files_into(
    state: &Rc<RefCell<AppState>>,
    title: &'static str,
    filter_label: &'static str,
    exts: &[&'static str],
    slot_fn: impl FnOnce(&PendingDialogs) -> Arc<Mutex<Option<Vec<PathBuf>>>>,
) {
    let dialogs = state.borrow().pending_dialogs.clone();
    if !dialogs.try_begin() {
        return;
    }
    let slot = slot_fn(&dialogs);
    let open_flag = Arc::clone(&dialogs.dialog_open);
    let ext_vec = exts.to_vec();
    thread::spawn(move || {
        if let Some(files) = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter_label, &ext_vec)
            .pick_files()
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(files);
        }
        open_flag.store(false, Ordering::SeqCst);
    });
}

pub fn pick_convert_files_async(state: &Rc<RefCell<AppState>>) {
    let all_exts = all_supported_extensions();
    pick_multi_files_into(
        state,
        "Pilih berkas untuk dikonversi",
        "Semua media",
        &all_exts,
        |d| Arc::clone(&d.picked_convert_files),
    );
}

pub fn pick_convert_folder_async(state: &Rc<RefCell<AppState>>) {
    pick_folder_into(state, "Pilih folder media", |d| {
        Arc::clone(&d.picked_convert_folder)
    });
}

pub fn pick_output_dir_async(state: &Rc<RefCell<AppState>>) {
    pick_folder_into(state, "Pilih folder hasil konversi", |d| {
        Arc::clone(&d.picked_output_dir)
    });
}

fn pick_folder_into(
    state: &Rc<RefCell<AppState>>,
    title: &'static str,
    slot_fn: impl FnOnce(&PendingDialogs) -> Arc<Mutex<Option<PathBuf>>>,
) {
    let dialogs = state.borrow().pending_dialogs.clone();
    if !dialogs.try_begin() {
        return;
    }
    let slot = slot_fn(&dialogs);
    let open_flag = Arc::clone(&dialogs.dialog_open);
    thread::spawn(move || {
        if let Some(dir) = rfd::FileDialog::new().set_title(title).pick_folder()
            && let Ok(mut g) = slot.lock()
        {
            *g = Some(dir);
        }
        open_flag.store(false, Ordering::SeqCst);
    });
}

fn pick_file_into(
    state: &Rc<RefCell<AppState>>,
    title: &'static str,
    filter_label: &'static str,
    exts: &'static [&'static str],
    slot_fn: impl FnOnce(&PendingDialogs) -> Arc<Mutex<Option<PathBuf>>>,
) {
    let dialogs = state.borrow().pending_dialogs.clone();
    if !dialogs.try_begin() {
        return;
    }
    let slot = slot_fn(&dialogs);
    let open_flag = Arc::clone(&dialogs.dialog_open);
    thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter_label, exts)
            .pick_file();
        if let Some(path) = picked
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(path);
        }
        open_flag.store(false, Ordering::SeqCst);
    });
}

fn take_slot<T>(slot: &Arc<Mutex<Option<T>>>) -> Option<T> {
    slot.lock().ok().and_then(|mut g| g.take())
}

pub fn drain_pending_dialogs(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (
        media,
        documents,
        markdowns,
        subtitle,
        queue_files,
        stream_file,
        conv_files,
        conv_folder,
        out_dir,
    ) = {
        let d = &state.borrow().pending_dialogs;
        (
            take_slot(&d.picked_media),
            take_slot(&d.picked_documents),
            take_slot(&d.picked_markdowns),
            take_slot(&d.picked_subtitle),
            take_slot(&d.picked_queue_files),
            take_slot(&d.picked_stream_file),
            take_slot(&d.picked_convert_files),
            take_slot(&d.picked_convert_folder),
            take_slot(&d.picked_output_dir),
        )
    };

    if let Some(path) = media {
        open_media_path(ui, state, path);
    }
    if let Some(files) = documents
        && let Some(last) = files.last().cloned()
    {
        activate_doc_page(
            ui,
            state,
            crate::domain::storage::ActivePageKind::DocumentViewer,
            last,
        );
        document_view::open_documents(ui, state, &files);
    }
    if let Some(files) = markdowns
        && let Some(last) = files.last().cloned()
    {
        activate_doc_page(
            ui,
            state,
            crate::domain::storage::ActivePageKind::MarkdownViewer,
            last,
        );
        markdown_view::open_markdowns(ui, state, &files);
    }
    if let Some(path) = subtitle {
        video_settings::add_subtitle_path(ui, state, path);
    }
    if let Some(files) = queue_files {
        let audio = Rc::clone(&state.borrow().audio_ui);
        audio_view::append_queue_files(&audio, files);
    }
    if let Some(path) = stream_file {
        stream_view::set_dialog_picked_path(ui, &path);
    }
    if let Some(files) = conv_files {
        convert_view::enqueue_paths(ui, state, files);
    }
    if let Some(folder) = conv_folder {
        convert_view::enqueue_folder(ui, state, &folder);
    }
    if let Some(dir) = out_dir {
        convert_view::set_output_dir(ui, state, dir);
    }
    subtitle_dialogs::drain_dialogs(ui, state);
}

fn activate_doc_page(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    page: crate::domain::storage::ActivePageKind,
    last: PathBuf,
) {
    shell::apply_page(ui, page);
    let mut st = state.borrow_mut();
    st.active_media_path = Some(last);
    st.settings.active_page = page;
    st.persist_settings();
}

pub fn open_media_path(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: PathBuf) {
    if !path.is_file() {
        shell::set_status(
            ui,
            &format!("Berkas tidak ditemukan: {}", path.display()),
            StatusTone::Error,
        );
        return;
    }

    let kind = classify_path(&path);
    let Some(target_page) = kind.target_page() else {
        shell::set_status(
            ui,
            &format!("Format berkas belum didukung: {}", path.display()),
            StatusTone::Warn,
        );
        return;
    };

    let display_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Media")
        .to_string();

    if matches!(kind, MediaKind::Video | MediaKind::Audio) {
        ui.set_has_active_media(true);
        ui.set_active_media_title(display_name.clone().into());
        ui.set_resume_available(false);
        ui.set_error_detail("".into());
    }
    shell::apply_page(ui, target_page);

    let mut st = state.borrow_mut();
    st.active_media_path = Some(path.clone());
    st.settings.active_page = target_page;
    st.persist_settings();

    if matches!(kind, MediaKind::Video | MediaKind::Audio) {
        open_playback_media(ui, state, st, path, kind);
    } else if kind == MediaKind::Image {
        drop(st);
        image_view::open_image(ui, state, &path);
    } else if kind == MediaKind::Playlist {
        drop(st);
        stream_view::import_local_m3u(ui, state, &path);
    } else if kind == MediaKind::Document {
        drop(st);
        document_view::open_document(ui, state, &path, None);
    } else if kind == MediaKind::Markdown {
        drop(st);
        markdown_view::open_markdown(ui, state, &path);
    } else {
        shell::set_status(
            ui,
            &format!("Dibuka ({}): {display_name}", kind.label_id()),
            StatusTone::Info,
        );
    }
}

fn open_playback_media(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    st: std::cell::RefMut<'_, AppState>,
    path: PathBuf,
    kind: MediaKind,
) {
    let is_audio = matches!(kind, MediaKind::Audio);
    st.stream_ui.borrow_mut().active_channel_id = None;
    ui.set_has_playback_media(true);
    ui.set_is_audio_mode(is_audio);
    if !is_audio {
        ui.set_pip_dismissed(false);
    }
    if let Ok(mut g) = st.video_ui.borrow().resume_pos_secs.lock() {
        *g = None;
    }
    ui.set_video_view_state(crate::ui::VideoViewState::Loading);
    let mut ctrl = st.playback.borrow_mut();
    if let Some(entry) = ctrl.build_resume_entry(true) {
        playback::save_resume_async(&st.storage, entry);
    }
    if ctrl.engine.is_available() {
        match ctrl.load_media(path.clone(), kind, 0.0) {
            Ok(()) => {
                ui.set_video_surface_active(!is_audio);
                shell::set_status(ui, "Memuat", StatusTone::Info);
                video_view::query_resume_async(ui, &st.storage, &st.video_ui, &path);
            }
            Err(err) => {
                let msg = err.to_string();
                ui.set_error_detail(msg.clone().into());
                ui.set_video_view_state(crate::ui::VideoViewState::Failed);
                shell::set_status(ui, &msg, StatusTone::Error);
            }
        }
    } else {
        // Konteks OpenGL belum siap (mis. argumen CLI sebelum frame pertama): antrikan.
        *st.pending_media.borrow_mut() = Some((path.clone(), kind));
        shell::set_status(ui, "Menyiapkan pemutar...", StatusTone::Info);
    }
    drop(ctrl);
    drop(st);
    if is_audio {
        audio_view::on_audio_opened(ui, state, &path);
    }
}

pub use super::drop_handler::wire_file_drop;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_dialogs_guard_blocks_concurrent_open_until_reset() {
        let dialogs = PendingDialogs::default();
        assert!(dialogs.try_begin());
        assert!(!dialogs.try_begin());
        dialogs.dialog_open.store(false, Ordering::SeqCst);
        assert!(dialogs.try_begin());
    }
}
