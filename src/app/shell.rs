//! Penghubung navigasi shell, sidebar collapsible, tema, dan kontrol transport ke engine playback.

use std::{cell::RefCell, rc::Rc};

use slint::{
    ComponentHandle,
    winit_030::{WinitWindowAccessor, winit::window::ResizeDirection},
};

use crate::{
    domain::{
        convert::JobStatus,
        i18n,
        playback::{PlaybackCommand, PlaybackEngine},
        storage::{ActivePageKind, ThemePreference, clamp_volume},
    },
    ui::{AppPage, MainWindow, StatusTone, Theme, ThemeMode},
};

use super::{
    AppState, audio_view, image_view, input, library_view, playback, settings_view, stream_view,
    video_view,
};

pub fn wire_shell(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    wire_navigation(ui, state);
    wire_theme(ui, state);
    wire_window_controls(ui, state);
    wire_transport(ui, state);
    wire_transport_secondary(ui, state);

    let weak_open = ui.as_weak();
    let state_open = Rc::clone(state);
    ui.on_open_media_clicked(move || {
        if let Some(win) = weak_open.upgrade() {
            input::pick_and_open_media(&win, &state_open);
        }
    });
}

fn wire_navigation(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak_page = ui.as_weak();
    let state_page = Rc::clone(state);
    ui.on_page_selected(move |page| {
        if let Some(win) = weak_page.upgrade() {
            let kind = page_from_ui(page);
            if kind != ActivePageKind::ImageViewer {
                let iu = Rc::clone(&state_page.borrow().image_ui);
                image_view::stop_slideshow(&win, &iu);
            }
            if kind != ActivePageKind::AutoSubtitle {
                // Jeda preview subtitle saat meninggalkan tab agar audio tidak bertabrakan dengan Pemutar.
                let _ = state_page
                    .borrow()
                    .subtitle_player
                    .borrow_mut()
                    .send(PlaybackCommand::SetPaused(true));
            }
            apply_page(&win, kind);
            if kind == ActivePageKind::Library {
                library_view::refresh_library_async(&state_page);
            } else if kind == ActivePageKind::Settings {
                settings_view::sync_settings_to_ui(&win, &state_page);
                settings_view::refresh_diagnostics_async(&state_page);
            }
            let mut st = state_page.borrow_mut();
            st.settings.active_page = kind;
            st.persist_settings();
        }
    });

    let weak_sb = ui.as_weak();
    ui.on_toggle_sidebar_clicked(move || {
        if let Some(win) = weak_sb.upgrade() {
            win.set_sidebar_expanded(!win.get_sidebar_expanded());
        }
    });
}

fn wire_theme(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak_theme = ui.as_weak();
    let state_theme = Rc::clone(state);
    ui.on_theme_selected(move |mode| {
        if let Some(win) = weak_theme.upgrade() {
            let pref = theme_from_ui(mode);
            apply_theme(&win, pref);
            let mut st = state_theme.borrow_mut();
            st.settings.theme = pref;
            st.persist_settings();
        }
    });
}

fn wire_window_controls(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak_drag = ui.as_weak();
    ui.on_window_drag_started(move || {
        if let Some(win) = weak_drag.upgrade() {
            win.window().with_winit_window(|w| {
                if let Err(err) = w.drag_window() {
                    tracing::trace!(error = %err, "drag_window tidak didukung atau dibatalkan");
                }
            });
        }
    });

    let weak_resize = ui.as_weak();
    ui.on_window_resize_started(move |dir| {
        let Some(direction) = parse_resize_direction(dir.as_str()) else {
            return;
        };
        if let Some(win) = weak_resize.upgrade() {
            win.window().with_winit_window(|w| {
                if let Err(err) = w.drag_resize_window(direction) {
                    tracing::trace!(error = %err, "drag_resize_window tidak didukung");
                }
            });
        }
    });

    let weak_min = ui.as_weak();
    ui.on_window_minimize_clicked(move || {
        if let Some(win) = weak_min.upgrade() {
            win.window().set_minimized(true);
        }
    });

    let weak_max = ui.as_weak();
    ui.on_window_maximize_clicked(move || {
        if let Some(win) = weak_max.upgrade() {
            let next = !win.window().is_maximized();
            win.window().set_maximized(next);
            win.set_is_maximized(next);
        }
    });

    let weak_close = ui.as_weak();
    let state_close = Rc::clone(state);
    ui.on_window_close_clicked(move || {
        if let Some(win) = weak_close.upgrade() {
            if super::win_desktop::should_hide_to_tray_on_close(&state_close) {
                super::win_desktop::persist_window_and_resume(&win, &state_close);
                state_close.borrow().win_desktop.borrow_mut().hidden_to_tray = true;
                if let Err(err) = win.hide() {
                    tracing::warn!(error = %err, "gagal menyembunyikan jendela ke System Tray");
                }
            } else {
                super::win_desktop::persist_and_quit(&win, &state_close);
            }
        }
    });
}

pub(super) fn perform_toggle_play(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    if !win.get_has_active_media() {
        set_status(
            win,
            i18n::tr(
                "Pilih berkas media terlebih dulu",
                "Select a media file first",
            ),
            StatusTone::Neutral,
        );
        return;
    }
    let st = state.borrow();
    let mut ctrl = st.playback.borrow_mut();
    if let Err(err) = ctrl.send(PlaybackCommand::TogglePause) {
        set_status(win, &err.to_string(), StatusTone::Warn);
        return;
    }
    if let Some(entry) = ctrl.build_resume_entry(true) {
        playback::save_resume_async(&st.storage, entry);
    }
}

pub(super) fn perform_stop(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    let mut ctrl = st.playback.borrow_mut();
    if let Some(entry) = ctrl.build_resume_entry(true) {
        playback::save_resume_async(&st.storage, entry);
    }
    if let Err(err) = ctrl.send(PlaybackCommand::Stop) {
        tracing::trace!(error = %err, "stop diabaikan karena engine belum aktif");
    }
    win.set_playing(false);
    win.set_has_playback_media(false);
    win.set_stream_channel_active(false);
    win.set_stream_drawer_open(false);
    win.set_video_surface_active(false);
    win.set_video_view_state(crate::ui::VideoViewState::Empty);
    win.set_resume_available(false);
    win.set_settings_open(false);
    win.set_progress(0.0);
    win.set_time_text("00:00:00 / 00:00:00".into());
    win.set_hwdec_text("".into());
    set_status(win, i18n::tr("Siap", "Ready"), StatusTone::Neutral);
}

pub(super) fn perform_prev(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    if !stream_view::play_adjacent_channel(win, state, -1) {
        audio_view::play_prev(win, state);
    }
}

pub(super) fn perform_next(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    if !stream_view::play_adjacent_channel(win, state, 1) {
        audio_view::play_next(win, state, false);
    }
}

fn wire_transport(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak_play = ui.as_weak();
    let state_play = Rc::clone(state);
    ui.on_toggle_play_clicked(move || {
        if let Some(win) = weak_play.upgrade() {
            perform_toggle_play(&win, &state_play);
        }
    });

    let weak_stop = ui.as_weak();
    let state_stop = Rc::clone(state);
    ui.on_stop_clicked(move || {
        if let Some(win) = weak_stop.upgrade() {
            perform_stop(&win, &state_stop);
        }
    });

    let weak_mute = ui.as_weak();
    let state_mute = Rc::clone(state);
    ui.on_toggle_mute_clicked(move || {
        let Some(win) = weak_mute.upgrade() else {
            return;
        };
        let next = !win.get_muted();
        win.set_muted(next);
        if let Err(err) = state_mute
            .borrow()
            .playback
            .borrow_mut()
            .send(PlaybackCommand::SetMuted(next))
        {
            tracing::trace!(error = %err, "mute belum diterapkan ke engine");
        }
    });

    let weak_vol = ui.as_weak();
    let state_vol = Rc::clone(state);
    ui.on_volume_changed(move |vol| {
        if let Some(win) = weak_vol.upgrade() {
            set_volume(&win, &state_vol, vol);
        }
    });

    let weak_spd = ui.as_weak();
    let state_spd = Rc::clone(state);
    ui.on_speed_selected(move |speed| {
        if let Some(win) = weak_spd.upgrade() {
            super::shortcuts::set_speed(&win, &state_spd, f64::from(speed));
        }
    });
}

fn wire_transport_secondary(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak_fs = ui.as_weak();
    let video_fs = Rc::clone(&state.borrow().video_ui);
    ui.on_toggle_fullscreen_clicked(move || {
        if let Some(win) = weak_fs.upgrade() {
            video_view::toggle_fullscreen(&win, &video_fs);
        }
    });

    let weak_prev = ui.as_weak();
    let state_prev = Rc::clone(state);
    ui.on_prev_clicked(move || {
        if let Some(win) = weak_prev.upgrade() {
            perform_prev(&win, &state_prev);
        }
    });

    let weak_next = ui.as_weak();
    let state_next = Rc::clone(state);
    ui.on_next_clicked(move || {
        if let Some(win) = weak_next.upgrade() {
            perform_next(&win, &state_next);
        }
    });
}

pub fn adjust_volume(ui: &MainWindow, state: &Rc<RefCell<AppState>>, delta: i32) {
    let current = i32::from(state.borrow().settings.volume);
    set_volume(ui, state, current + delta);
}

pub fn set_volume(ui: &MainWindow, state: &Rc<RefCell<AppState>>, value: i32) {
    let clamped = clamp_volume(u8::try_from(value.clamp(0, 100)).unwrap_or(0));
    ui.set_volume(i32::from(clamped));
    let unmute = clamped > 0 && ui.get_muted();
    if unmute {
        ui.set_muted(false);
    }
    let mut st = state.borrow_mut();
    st.settings.volume = clamped;
    if st.playback.borrow().engine.is_available() {
        let mut pb = st.playback.borrow_mut();
        if unmute && let Err(err) = pb.send(PlaybackCommand::SetMuted(false)) {
            tracing::trace!(error = %err, "unmute belum diterapkan ke engine");
        }
        if let Err(err) = pb.send(PlaybackCommand::SetVolume(clamped)) {
            tracing::trace!(error = %err, "volume belum diterapkan ke engine");
        }
    }
    st.persist_settings();
}

pub fn set_status(ui: &MainWindow, text: &str, tone: StatusTone) {
    ui.set_status_text(text.into());
    ui.set_status_tone(tone);
}

pub fn update_bg_job_indicator(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (conv_active, conv_progress) = {
        let st = state.borrow();
        let cu = st.convert_ui.borrow();
        let running: Vec<f32> = cu
            .jobs
            .iter()
            .filter(|j| matches!(j.status, JobStatus::Running | JobStatus::Queued))
            .map(|j| j.progress as f32)
            .collect();
        if running.is_empty() {
            (false, 0.0)
        } else {
            let avg = running.iter().sum::<f32>() / (running.len() as f32);
            (true, avg.clamp(0.0, 1.0))
        }
    };
    let sub = ui.get_auto_subtitle();
    let sub_active = sub.running;
    let sub_progress = sub.progress.clamp(0.0, 1.0);

    if ui.get_converter_bg_running() != conv_active {
        ui.set_converter_bg_running(conv_active);
    }
    if (ui.get_converter_bg_progress() - conv_progress).abs() > 0.001 || !conv_active {
        ui.set_converter_bg_progress(if conv_active { conv_progress } else { 0.0 });
    }
    if ui.get_subtitle_bg_running() != sub_active {
        ui.set_subtitle_bg_running(sub_active);
    }
    if (ui.get_subtitle_bg_progress() - sub_progress).abs() > 0.001 || !sub_active {
        ui.set_subtitle_bg_progress(if sub_active { sub_progress } else { 0.0 });
    }
    let (dl_active, dl_progress) = {
        let st = state.borrow();
        let du = st.download_ui.borrow();
        let active: Vec<f32> = du
            .tasks
            .iter()
            .filter(|t| t.status.is_active())
            .map(|t| t.progress_ratio())
            .collect();
        if active.is_empty() {
            (false, 0.0)
        } else {
            let avg = active.iter().sum::<f32>() / (active.len() as f32);
            (true, avg.clamp(0.0, 1.0))
        }
    };
    if ui.get_downloader_bg_running() != dl_active {
        ui.set_downloader_bg_running(dl_active);
    }
    if (ui.get_downloader_bg_progress() - dl_progress).abs() > 0.001 || !dl_active {
        ui.set_downloader_bg_progress(if dl_active { dl_progress } else { 0.0 });
    }
}

pub fn apply_theme(ui: &MainWindow, pref: ThemePreference) {
    let mode = match pref {
        ThemePreference::Dark => ThemeMode::Dark,
        ThemePreference::Light => ThemeMode::Light,
        ThemePreference::System => ThemeMode::System,
    };
    ui.global::<Theme>().set_mode(mode);
    video_view::sync_winit_theme(ui, pref);
}

pub fn apply_page(ui: &MainWindow, page: ActivePageKind) {
    ui.set_active_page(page_to_ui(page));
}

pub fn apply_native_window_corners(ui: &MainWindow) {
    #[cfg(target_os = "windows")]
    ui.window().with_winit_window(|w| {
        use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
        w.set_corner_preference(CornerPreference::Round);
        w.set_undecorated_shadow(true);
    });
    #[cfg(not(target_os = "windows"))]
    let _ = ui;
}

pub fn page_to_ui(page: ActivePageKind) -> AppPage {
    match page {
        ActivePageKind::NowPlaying => AppPage::NowPlaying,
        ActivePageKind::Library => AppPage::Library,
        ActivePageKind::ImageViewer => AppPage::ImageViewer,
        ActivePageKind::RadioTv => AppPage::RadioTv,
        ActivePageKind::Youtube => AppPage::Youtube,
        ActivePageKind::Downloader => AppPage::Downloader,
        ActivePageKind::Converter => AppPage::Converter,
        ActivePageKind::AutoSubtitle => AppPage::AutoSubtitle,
        ActivePageKind::DocumentViewer => AppPage::DocumentViewer,
        ActivePageKind::MarkdownViewer => AppPage::MarkdownViewer,
        ActivePageKind::Settings => AppPage::Settings,
    }
}

pub fn page_from_ui(page: AppPage) -> ActivePageKind {
    match page {
        AppPage::NowPlaying => ActivePageKind::NowPlaying,
        AppPage::Library => ActivePageKind::Library,
        AppPage::ImageViewer => ActivePageKind::ImageViewer,
        AppPage::RadioTv => ActivePageKind::RadioTv,
        AppPage::Youtube => ActivePageKind::Youtube,
        AppPage::Downloader => ActivePageKind::Downloader,
        AppPage::Converter => ActivePageKind::Converter,
        AppPage::AutoSubtitle => ActivePageKind::AutoSubtitle,
        AppPage::DocumentViewer => ActivePageKind::DocumentViewer,
        AppPage::MarkdownViewer => ActivePageKind::MarkdownViewer,
        AppPage::Settings => ActivePageKind::Settings,
    }
}

fn parse_resize_direction(dir: &str) -> Option<ResizeDirection> {
    match dir {
        "n" => Some(ResizeDirection::North),
        "s" => Some(ResizeDirection::South),
        "w" => Some(ResizeDirection::West),
        "e" => Some(ResizeDirection::East),
        "nw" => Some(ResizeDirection::NorthWest),
        "ne" => Some(ResizeDirection::NorthEast),
        "sw" => Some(ResizeDirection::SouthWest),
        "se" => Some(ResizeDirection::SouthEast),
        _ => None,
    }
}

fn theme_from_ui(mode: ThemeMode) -> ThemePreference {
    match mode {
        ThemeMode::Dark => ThemePreference::Dark,
        ThemeMode::Light => ThemePreference::Light,
        ThemeMode::System => ThemePreference::System,
    }
}
