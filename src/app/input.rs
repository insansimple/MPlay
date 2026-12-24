//! Input universal (FR-UNI-01 & FR-UNI-02): argumen CLI, dialog berkas native, dan drag-and-drop OS.

use std::{cell::RefCell, env, path::PathBuf, rc::Rc};

use slint::{
    ComponentHandle,
    winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
};

use crate::{
    domain::{
        media_kind::{MediaKind, all_supported_extensions, classify_path},
        playback::PlaybackEngine,
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, audio_view, image_view, playback, shell, video_view};

pub fn cli_media_arg() -> Option<PathBuf> {
    env::args_os().nth(1).map(PathBuf::from)
}

pub fn pick_and_open_media(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let extensions = all_supported_extensions();
    let picked = rfd::FileDialog::new()
        .set_title("Pilih media untuk MPlay")
        .add_filter("Media yang didukung", &extensions)
        .pick_file();

    if let Some(path) = picked {
        open_media_path(ui, state, path);
    }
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
        let is_audio = matches!(kind, MediaKind::Audio);
        ui.set_has_playback_media(true);
        ui.set_is_audio_mode(is_audio);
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
    } else if kind == MediaKind::Image {
        drop(st);
        image_view::open_image(ui, state, &path);
    } else {
        shell::set_status(
            ui,
            &format!("Dibuka ({}): {display_name}", kind.label_id()),
            StatusTone::Info,
        );
    }
}

pub fn wire_file_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
    ui.window().on_winit_window_event(move |_winit_win, event| {
        if let WindowEvent::DroppedFile(path) = event
            && let Some(win) = weak.upgrade()
        {
            open_media_path(&win, &state, path.clone());
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });
}
