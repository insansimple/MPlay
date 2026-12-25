//! Penangan drag-and-drop berkas OS (`winit::event::WindowEvent::DroppedFile`).

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use slint::{
    ComponentHandle,
    winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
};

use crate::{
    domain::media_kind::{MediaKind, classify_path},
    ui::{MainWindow, StatusTone},
};

use super::{AppState, convert_view, input, shell, subtitle_view};

pub fn wire_file_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
    ui.window().on_winit_window_event(move |_winit_win, event| {
        if let WindowEvent::DroppedFile(path) = event
            && let Some(win) = weak.upgrade()
        {
            if win.get_active_page() == crate::ui::AppPage::AutoSubtitle {
                handle_subtitle_drop(&win, &state, path.clone());
            } else if win.get_active_page() == crate::ui::AppPage::Converter {
                convert_view::enqueue_paths(&win, &state, vec![path.clone()]);
            } else {
                input::open_media_path(&win, &state, path.clone());
            }
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });
}

fn handle_subtitle_drop(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: PathBuf) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let sub_ui = Rc::clone(&state.borrow().subtitle_ui);
    if matches!(ext.as_str(), "srt" | "vtt" | "ass" | "ssa") {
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
