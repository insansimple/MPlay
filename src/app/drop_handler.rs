//! Penangan drag-and-drop berkas OS (`winit::event::WindowEvent::DroppedFile`).

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use slint::{
    ComponentHandle,
    winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
};

use crate::{
    domain::{
        media_kind::{MediaKind, classify_path, is_subtitle_path},
        playback::PlaybackEngine,
        storage::ActivePageKind,
    },
    ui::{AppPage, MainWindow, StatusTone},
};

use super::{AppState, convert_view, input, shell, subtitle_view, video_settings};

pub fn wire_file_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
    ui.window().on_winit_window_event(move |_winit_win, event| {
        if let WindowEvent::DroppedFile(path) = event
            && let Some(win) = weak.upgrade()
        {
            let page = win.get_active_page();
            if page == AppPage::AutoSubtitle {
                handle_subtitle_drop(&win, &state, path.clone());
            } else if is_subtitle_path(path) {
                handle_player_subtitle_drop(&win, &state, path.clone());
            } else if page == AppPage::Converter {
                convert_view::enqueue_paths(&win, &state, vec![path.clone()]);
            } else {
                input::open_media_path(&win, &state, path.clone());
            }
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });
}

fn handle_player_subtitle_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: PathBuf) {
    if !path.is_file() {
        shell::set_status(
            ui,
            &format!("Berkas subtitle tidak ditemukan: {}", path.display()),
            StatusTone::Warn,
        );
        return;
    }
    let has_active_video = ui.get_has_playback_media()
        && !ui.get_is_audio_mode()
        && state
            .borrow()
            .playback
            .borrow()
            .engine
            .snapshot()
            .path
            .is_some();
    if !has_active_video {
        shell::set_status(
            ui,
            "Buka video terlebih dahulu sebelum menyeret berkas subtitle",
            StatusTone::Warn,
        );
        return;
    }
    if ui.get_active_page() != AppPage::NowPlaying {
        shell::apply_page(ui, ActivePageKind::NowPlaying);
        let mut st = state.borrow_mut();
        st.settings.active_page = ActivePageKind::NowPlaying;
        st.persist_settings();
    }
    video_settings::add_subtitle_path(ui, state, path);
}

fn handle_subtitle_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: PathBuf) {
    let sub_ui = Rc::clone(&state.borrow().subtitle_ui);
    if is_subtitle_path(&path) {
        subtitle_view::open_subtitle_file(ui, &sub_ui, &path);
        return;
    }
    if matches!(classify_path(&path), MediaKind::Video | MediaKind::Audio) {
        subtitle_view::set_input_media(ui, state, &sub_ui, path);
    } else {
        shell::set_status(
            ui,
            "Seret berkas video, audio, atau subtitle (.srt/.vtt/.ass)",
            StatusTone::Warn,
        );
    }
}
