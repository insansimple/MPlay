//! Penghubung event keyboard Slint ke perintah domain per konteks halaman.

use std::{cell::RefCell, rc::Rc};

use slint::ComponentHandle;

use crate::{
    domain::{
        media_kind::{AppCommand, ShortcutInput, ShortcutKey, resolve_shortcut},
        playback::{PlaybackCommand, PlaybackEngine, clamp_speed, format_speed},
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, input, shell, video_view};

const VOLUME_STEP: i32 = 5;
const SEEK_STEP_SECS: f64 = 10.0;
const SPEED_STEP: f64 = 0.25;

pub fn wire_shortcuts(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
    ui.on_shortcut_pressed(move |key_text, ctrl| {
        let Some(win) = weak.upgrade() else {
            return false;
        };
        if key_text.as_str() == "\u{1b}" {
            return handle_escape_key(&win, &state);
        }
        let Some(key) = parse_slint_key(key_text.as_str(), ctrl) else {
            return false;
        };
        let page = shell::page_from_ui(win.get_active_page());
        if page == crate::domain::storage::ActivePageKind::AutoSubtitle
            && handle_subtitle_shortcut(&win, &state, key, ctrl)
        {
            return true;
        }
        if page == crate::domain::storage::ActivePageKind::DocumentViewer
            && handle_document_shortcut(&win, key, ctrl)
        {
            return true;
        }
        if page == crate::domain::storage::ActivePageKind::MarkdownViewer
            && handle_markdown_shortcut(&win, key, ctrl)
        {
            return true;
        }
        if page == crate::domain::storage::ActivePageKind::RadioTv
            && handle_radio_tv_shortcut(&win, &state, key, ctrl)
        {
            return true;
        }
        if page == crate::domain::storage::ActivePageKind::ImageViewer
            && ctrl
            && matches!(key, ShortcutKey::Char('p' | 'P'))
        {
            win.invoke_image_action("print".into());
            return true;
        }
        if page == crate::domain::storage::ActivePageKind::NowPlaying
            && !ctrl
            && matches!(key, ShortcutKey::PageUp | ShortcutKey::PageDown)
        {
            let delta = if key == ShortcutKey::PageUp { -1 } else { 1 };
            if super::stream_view::play_adjacent_channel(&win, &state, delta) {
                let video_ui = Rc::clone(&state.borrow().video_ui);
                video_view::wake_osd(&win, &video_ui);
                return true;
            }
        }
        let Some(cmd) = resolve_shortcut(page, ShortcutInput { key, ctrl }) else {
            return false;
        };
        let video_ui = Rc::clone(&state.borrow().video_ui);
        video_view::wake_osd(&win, &video_ui);
        execute_command(&win, &state, cmd);
        true
    });
}

fn handle_escape_key(win: &MainWindow, state: &Rc<RefCell<AppState>>) -> bool {
    if win.get_print_dialog().open {
        win.invoke_print_action("close".into(), "".into());
        return true;
    }
    let page = shell::page_from_ui(win.get_active_page());
    if page == crate::domain::storage::ActivePageKind::DocumentViewer
        && win.get_document().search_open
    {
        win.invoke_document_action("close-search".into(), "".into());
        return true;
    }
    if page == crate::domain::storage::ActivePageKind::MarkdownViewer
        && win.get_markdown().search_open
    {
        win.invoke_markdown_action("close-search".into(), "".into());
        return true;
    }
    if win.get_engine_setup_open() {
        win.set_engine_setup_open(false);
        return true;
    }
    if win.get_settings_open() {
        win.set_settings_open(false);
        return true;
    }
    if win.get_is_fullscreen() {
        let video_ui = Rc::clone(&state.borrow().video_ui);
        video_view::toggle_fullscreen(win, &video_ui);
        return true;
    }
    false
}

fn handle_subtitle_shortcut(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    key: ShortcutKey,
    ctrl: bool,
) -> bool {
    match (ctrl, key) {
        (true, ShortcutKey::Char('s' | 'S')) => {
            ui.invoke_subtitle_action("save".into());
            true
        }
        (true, ShortcutKey::Char('z')) => {
            ui.invoke_subtitle_action("undo".into());
            true
        }
        (true, ShortcutKey::Char('Z')) => {
            ui.invoke_subtitle_action("redo".into());
            true
        }
        (false, ShortcutKey::Space) => {
            ui.invoke_subtitle_action("preview-play-pause".into());
            true
        }
        (false, ShortcutKey::Left) => {
            let _ = state
                .borrow()
                .subtitle_player
                .borrow_mut()
                .send(PlaybackCommand::SeekRelative(-2.0));
            true
        }
        (false, ShortcutKey::Right) => {
            let _ = state
                .borrow()
                .subtitle_player
                .borrow_mut()
                .send(PlaybackCommand::SeekRelative(2.0));
            true
        }
        _ => false,
    }
}

fn handle_document_shortcut(ui: &MainWindow, key: ShortcutKey, ctrl: bool) -> bool {
    match (ctrl, key) {
        (false, ShortcutKey::Left | ShortcutKey::Up | ShortcutKey::PageUp) => {
            ui.invoke_document_action("prev-page".into(), "".into());
            true
        }
        (
            false,
            ShortcutKey::Right | ShortcutKey::Down | ShortcutKey::PageDown | ShortcutKey::Space,
        ) => {
            ui.invoke_document_action("next-page".into(), "".into());
            true
        }
        (false, ShortcutKey::Char('+' | '=')) | (true, ShortcutKey::Char('+' | '=')) => {
            ui.invoke_document_action("zoom-in".into(), "".into());
            true
        }
        (false, ShortcutKey::Char('-')) | (true, ShortcutKey::Char('-')) => {
            ui.invoke_document_action("zoom-out".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('0')) => {
            ui.invoke_document_action("fit-width".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('g' | 'G')) => {
            ui.invoke_document_action("focus-page".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('f' | 'F')) => {
            ui.invoke_document_action("focus-search".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('p' | 'P')) => {
            ui.invoke_document_action("print".into(), "".into());
            true
        }
        (false, ShortcutKey::F3) => {
            ui.invoke_document_action("next-match".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('w' | 'W')) => {
            ui.invoke_document_action("close-active-tab".into(), "".into());
            true
        }
        (true, ShortcutKey::PageDown) => {
            ui.invoke_document_action("next-tab".into(), "".into());
            true
        }
        (true, ShortcutKey::PageUp) => {
            ui.invoke_document_action("prev-tab".into(), "".into());
            true
        }
        _ => false,
    }
}

fn handle_markdown_shortcut(ui: &MainWindow, key: ShortcutKey, ctrl: bool) -> bool {
    match (ctrl, key) {
        (true, ShortcutKey::Char('f' | 'F')) => {
            ui.invoke_markdown_action("focus-search".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('p' | 'P')) => {
            ui.invoke_markdown_action("print".into(), "".into());
            true
        }
        (false, ShortcutKey::F3) => {
            ui.invoke_markdown_action("next-match".into(), "".into());
            true
        }
        (false, ShortcutKey::Char('+' | '=')) | (true, ShortcutKey::Char('+' | '=')) => {
            ui.invoke_markdown_action("zoom-in".into(), "".into());
            true
        }
        (false, ShortcutKey::Char('-')) | (true, ShortcutKey::Char('-')) => {
            ui.invoke_markdown_action("zoom-out".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('0')) => {
            ui.invoke_markdown_action("zoom-reset".into(), "".into());
            true
        }
        (true, ShortcutKey::Char('w' | 'W')) => {
            ui.invoke_markdown_action("close-active-tab".into(), "".into());
            true
        }
        (true, ShortcutKey::PageDown) => {
            ui.invoke_markdown_action("next-tab".into(), "".into());
            true
        }
        (true, ShortcutKey::PageUp) => {
            ui.invoke_markdown_action("prev-tab".into(), "".into());
            true
        }
        _ => false,
    }
}

fn handle_radio_tv_shortcut(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    key: ShortcutKey,
    ctrl: bool,
) -> bool {
    match (ctrl, key) {
        (true, ShortcutKey::Char('f' | 'F')) => {
            ui.invoke_stream_action("focus-search".into());
            true
        }
        (false, ShortcutKey::PageUp) => super::stream_view::play_adjacent_channel(ui, state, -1),
        (false, ShortcutKey::PageDown) => super::stream_view::play_adjacent_channel(ui, state, 1),
        _ => false,
    }
}

fn parse_slint_key(raw: &str, ctrl: bool) -> Option<ShortcutKey> {
    if raw == " " {
        return Some(ShortcutKey::Space);
    }
    match raw {
        "\u{f702}" => return Some(ShortcutKey::Left),
        "\u{f703}" => return Some(ShortcutKey::Right),
        "\u{f700}" => return Some(ShortcutKey::Up),
        "\u{f701}" => return Some(ShortcutKey::Down),
        _ => {}
    }
    let mut chars = raw.chars();
    let ch = chars.next()?;
    if chars.next().is_none() {
        if ctrl && ('\u{0001}'..='\u{001a}').contains(&ch) && ch != '\n' && ch != '\t' {
            let letter = char::from(b'a' + (ch as u8) - 1);
            return Some(ShortcutKey::Char(letter));
        }
        if ch == char::from(slint::platform::Key::PageUp) {
            Some(ShortcutKey::PageUp)
        } else if ch == char::from(slint::platform::Key::PageDown) {
            Some(ShortcutKey::PageDown)
        } else if ch == char::from(slint::platform::Key::F3) {
            Some(ShortcutKey::F3)
        } else {
            Some(ShortcutKey::Char(ch))
        }
    } else {
        None
    }
}

fn execute_command(ui: &MainWindow, state: &Rc<RefCell<AppState>>, cmd: AppCommand) {
    match cmd {
        AppCommand::OpenFile => input::pick_and_open_media(ui, state),
        AppCommand::ToggleSidebar => ui.set_sidebar_expanded(!ui.get_sidebar_expanded()),
        AppCommand::TogglePlay => ui.invoke_toggle_play_clicked(),
        AppCommand::ToggleFullscreen => ui.invoke_toggle_fullscreen_clicked(),
        AppCommand::ToggleMute => ui.invoke_toggle_mute_clicked(),
        AppCommand::VolumeUp => shell::adjust_volume(ui, state, VOLUME_STEP),
        AppCommand::VolumeDown => shell::adjust_volume(ui, state, -VOLUME_STEP),
        AppCommand::SeekBackward => send_seek(ui, state, -SEEK_STEP_SECS),
        AppCommand::SeekForward => send_seek(ui, state, SEEK_STEP_SECS),
        AppCommand::PrevItem => {
            if shell::page_from_ui(ui.get_active_page())
                == crate::domain::storage::ActivePageKind::ImageViewer
            {
                ui.invoke_image_action("prev".into());
            } else {
                ui.invoke_prev_clicked();
            }
        }
        AppCommand::NextItem => {
            if shell::page_from_ui(ui.get_active_page())
                == crate::domain::storage::ActivePageKind::ImageViewer
            {
                ui.invoke_image_action("next".into());
            } else {
                ui.invoke_next_clicked();
            }
        }
        AppCommand::SpeedDown => adjust_speed(ui, state, -SPEED_STEP),
        AppCommand::SpeedUp => adjust_speed(ui, state, SPEED_STEP),
        AppCommand::Screenshot => video_view::capture_screenshot(ui, state, "png"),
    }
}

fn send_seek(ui: &MainWindow, state: &Rc<RefCell<AppState>>, delta_secs: f64) {
    let st = state.borrow();
    if let Err(err) = st
        .playback
        .borrow_mut()
        .send(PlaybackCommand::SeekRelative(delta_secs))
    {
        shell::set_status(ui, &err.to_string(), StatusTone::Warn);
    }
}

pub fn adjust_speed(ui: &MainWindow, state: &Rc<RefCell<AppState>>, delta: f64) {
    let next = state.borrow().playback.borrow().engine.snapshot().speed + delta;
    set_speed(ui, state, next);
}

pub fn set_speed(ui: &MainWindow, state: &Rc<RefCell<AppState>>, speed: f64) {
    let st = state.borrow();
    let mut ctrl = st.playback.borrow_mut();
    let next = clamp_speed(speed);
    if let Err(err) = ctrl.send(PlaybackCommand::SetSpeed(next)) {
        let msg = err.to_string();
        ctrl.set_transient_status(msg.clone(), StatusTone::Warn);
        shell::set_status(ui, &msg, StatusTone::Warn);
        return;
    }
    let label = format_speed(next);
    let msg = format!("{}: {label}", crate::domain::i18n::tr("Kecepatan", "Speed"));
    ui.set_speed_text(label.into());
    ctrl.set_transient_status(msg.clone(), StatusTone::Info);
    shell::set_status(ui, &msg, StatusTone::Info);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ctrl_control_characters_to_ascii_letters() {
        assert_eq!(
            parse_slint_key("\u{0006}", true),
            Some(ShortcutKey::Char('f'))
        );
        assert_eq!(
            parse_slint_key("\u{0010}", true),
            Some(ShortcutKey::Char('p'))
        );
        assert_eq!(parse_slint_key("f", true), Some(ShortcutKey::Char('f')));
        assert_eq!(parse_slint_key("P", true), Some(ShortcutKey::Char('P')));
    }
}
