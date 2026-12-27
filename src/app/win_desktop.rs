//! Orkestrasi integrasi Windows Desktop di lapisan aplikasi (Plan 25):
//! Single-Instance IPC, System Tray + Toast, SMTC + media keys, KeepAwake, Taskbar Progress, & Settings Explorer.

use std::{cell::RefCell, rc::Rc};

use slint::{ComponentHandle, Model, winit_030::WinitWindowAccessor};
use souvlaki::{MediaControlEvent, SeekDirection};

use crate::{
    domain::{
        desktop_integration::{BackgroundProgressInputs, aggregate_taskbar_progress},
        playback::{PlaybackCommand, PlaybackSnapshot, PlaybackState},
        storage::WindowGeometry,
        youtube::YoutubeDownloadStatus,
    },
    infra::{
        win_media_controls::WinMediaControls,
        win_open_with::{
            open_windows_default_apps, register_open_with_current_exe, set_context_menu_enabled,
            unregister_open_with_current_exe,
        },
        win_power::WinPowerGuard,
        win_single_instance::SingleInstanceHost,
        win_taskbar::{WinTaskbarProgress, restore_and_focus_main_window},
        win_tray::{TrayAction, WinTrayController, send_completion_toast},
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, launch_handler, playback, settings_view, shell};

pub struct WinDesktopState {
    pub instance_host: Option<SingleInstanceHost>,
    pub tray: Option<WinTrayController>,
    pub smtc: WinMediaControls,
    pub power: WinPowerGuard,
    pub taskbar: WinTaskbarProgress,
    pub hidden_to_tray: bool,
    prev_conv_active: bool,
    prev_sub_active: bool,
    prev_yt_active: bool,
    prev_dl_active: bool,
}

impl WinDesktopState {
    pub fn new(
        ui: &MainWindow,
        instance_host: Option<SingleInstanceHost>,
        enable_smtc: bool,
    ) -> Self {
        Self {
            instance_host,
            tray: WinTrayController::try_new(),
            smtc: WinMediaControls::new(ui, enable_smtc),
            power: WinPowerGuard::default(),
            taskbar: WinTaskbarProgress::default(),
            hidden_to_tray: false,
            prev_conv_active: false,
            prev_sub_active: false,
            prev_yt_active: false,
            prev_dl_active: false,
        }
    }
}

/// Dipanggil setiap tick 100ms dari sync timer UI untuk memproses event OS & sinkron status.
pub fn sync_desktop_tick(win: &MainWindow, state: &Rc<RefCell<AppState>>, snap: &PlaybackSnapshot) {
    let incoming_reqs = {
        let st = state.borrow();
        let desk = st.win_desktop.borrow();
        desk.instance_host
            .as_ref()
            .map(SingleInstanceHost::drain_requests)
            .unwrap_or_default()
    };

    if !incoming_reqs.is_empty() {
        restore_and_show_window(win, state);
        for req in incoming_reqs {
            launch_handler::apply_launch_request(win, state, req);
        }
    }

    let tray_actions = state
        .borrow()
        .win_desktop
        .borrow()
        .tray
        .as_ref()
        .map(WinTrayController::drain_actions)
        .unwrap_or_default();
    for action in tray_actions {
        handle_tray_action(win, state, action);
    }

    let media_events = state.borrow().win_desktop.borrow().smtc.drain_events();
    for ev in media_events {
        handle_media_control_event(win, state, ev);
    }

    sync_outputs(win, state, snap);
}

fn sync_outputs(win: &MainWindow, state: &Rc<RefCell<AppState>>, snap: &PlaybackSnapshot) {
    let (desktop_cfg, inputs) = collect_desktop_inputs(win, state);
    let tb_state = aggregate_taskbar_progress(inputs);
    let active_video_playing =
        !win.get_is_audio_mode() && matches!(snap.state, PlaybackState::Playing);
    let title = win.get_active_media_title();
    let artist = win.get_audio_artist_text();
    let album = win.get_audio_album_text();

    let st = state.borrow();
    let mut desk = st.win_desktop.borrow_mut();
    desk.smtc.set_enabled(win, desktop_cfg.enable_smtc);
    desk.smtc
        .sync_playback(win, snap, title.as_str(), artist.as_str(), album.as_str());
    desk.power.sync_video_playback(
        desktop_cfg.prevent_display_sleep_on_video,
        active_video_playing,
    );
    desk.taskbar
        .sync(desktop_cfg.show_taskbar_progress, tb_state);

    maybe_notify_finished_jobs(
        win,
        &mut desk,
        desktop_cfg.notify_on_job_complete,
        inputs.converter_active,
        inputs.subtitle_active,
        inputs.youtube_download_active,
        inputs.downloader_active,
    );
}

fn collect_desktop_inputs(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
) -> (
    crate::domain::desktop_integration::DesktopIntegrationSettings,
    BackgroundProgressInputs,
) {
    let st = state.borrow();
    let yt = st.youtube_ui.borrow();
    let active_dls: Vec<f32> = yt
        .downloads
        .iter()
        .filter(|d| {
            matches!(
                d.status,
                YoutubeDownloadStatus::Downloading | YoutubeDownloadStatus::Merging
            )
        })
        .map(|d| d.progress)
        .collect();
    let yt_busy = !active_dls.is_empty();
    let yt_prog = if yt_busy {
        (active_dls.iter().sum::<f32>() / (active_dls.len() as f32)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let rows = win.get_subtitle_models();
    let model_busy = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .any(|r| r.downloading);
    let inputs = BackgroundProgressInputs {
        converter_active: win.get_converter_bg_running(),
        converter_progress: win.get_converter_bg_progress(),
        subtitle_active: win.get_subtitle_bg_running(),
        subtitle_progress: win.get_subtitle_bg_progress(),
        model_download_active: model_busy,
        model_download_progress: 0.0,
        engine_download_active: win.get_engine_any_busy(),
        youtube_download_active: yt_busy,
        youtube_download_progress: yt_prog,
        downloader_active: win.get_downloader_bg_running(),
        downloader_progress: win.get_downloader_bg_progress(),
        has_recent_error: false,
    };
    (st.settings.desktop.clone(), inputs)
}

fn maybe_notify_finished_jobs(
    win: &MainWindow,
    desk: &mut WinDesktopState,
    notify_allowed: bool,
    conv_active: bool,
    sub_active: bool,
    yt_active: bool,
    dl_active: bool,
) {
    let background_win = desk.hidden_to_tray || is_window_minimized_or_unfocused(win);
    if notify_allowed && background_win {
        if desk.prev_conv_active && !conv_active {
            send_completion_toast(
                "Konversi Media Selesai",
                "Antrean konversi di MPlay telah selesai diproses.",
            );
        }
        if desk.prev_sub_active && !sub_active {
            send_completion_toast(
                "Subtitle Studio Selesai",
                "Pembuatan atau penerjemahan subtitle telah selesai.",
            );
        }
        if desk.prev_yt_active && !yt_active {
            send_completion_toast(
                "Unduhan YouTube Selesai",
                "Berkas video/audio YouTube selesai diunduh.",
            );
        }
        if desk.prev_dl_active && !dl_active {
            send_completion_toast(
                "Unduhan MPlay Selesai",
                "Tugas di Download Manager MPlay telah selesai diunduh.",
            );
        }
    }
    desk.prev_conv_active = conv_active;
    desk.prev_sub_active = sub_active;
    desk.prev_yt_active = yt_active;
    desk.prev_dl_active = dl_active;
}

fn handle_tray_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, action: TrayAction) {
    match action {
        TrayAction::ToggleWindow => {
            let hidden_or_min = {
                let st = state.borrow();
                let desk = st.win_desktop.borrow();
                desk.hidden_to_tray || win.window().is_minimized()
            };
            if hidden_or_min {
                restore_and_show_window(win, state);
            } else if let Err(err) = win.hide() {
                tracing::warn!(error = %err, "gagal menyembunyikan jendela ke tray");
            } else {
                state.borrow().win_desktop.borrow_mut().hidden_to_tray = true;
            }
        }
        TrayAction::PlayPause => shell::perform_toggle_play(win, state),
        TrayAction::Next => shell::perform_next(win, state),
        TrayAction::Quit => persist_and_quit(win, state),
    }
}

fn handle_media_control_event(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    ev: MediaControlEvent,
) {
    match ev {
        MediaControlEvent::Play => {
            let _ = state
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SetPaused(false));
        }
        MediaControlEvent::Pause => {
            let _ = state
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SetPaused(true));
        }
        MediaControlEvent::Toggle => shell::perform_toggle_play(win, state),
        MediaControlEvent::Stop => shell::perform_stop(win, state),
        MediaControlEvent::Next => shell::perform_next(win, state),
        MediaControlEvent::Previous => shell::perform_prev(win, state),
        MediaControlEvent::Seek(dir) => {
            let delta = match dir {
                SeekDirection::Forward => 10.0,
                SeekDirection::Backward => -10.0,
            };
            let _ = state
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SeekRelative(delta));
        }
        MediaControlEvent::SeekBy(dir, dur) => {
            let secs = dur.as_secs_f64();
            let delta = if dir == SeekDirection::Forward {
                secs
            } else {
                -secs
            };
            let _ = state
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SeekRelative(delta));
        }
        MediaControlEvent::SetPosition(pos) => {
            let _ = state
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SeekAbsolute(pos.0.as_secs_f64()));
        }
        _ => {}
    }
}

pub fn restore_and_show_window(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    state.borrow().win_desktop.borrow_mut().hidden_to_tray = false;
    if let Err(err) = win.show() {
        tracing::warn!(error = %err, "gagal menampilkan jendela MPlay");
    }
    win.window().set_minimized(false);
    win.window().with_winit_window(|w| {
        w.focus_window();
    });
    restore_and_focus_main_window();
}

pub fn should_hide_to_tray_on_close(state: &Rc<RefCell<AppState>>) -> bool {
    let st = state.borrow();
    st.settings.desktop.minimize_to_tray && st.win_desktop.borrow().tray.is_some()
}

pub fn persist_window_and_resume(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    if let Some(entry) = st.playback.borrow_mut().build_resume_entry(true) {
        playback::save_resume_async(&st.storage, entry);
    }
    drop(st);

    let mut st = state.borrow_mut();
    let size = win.window().size();
    let pos = win.window().position();
    let maximized = win.window().is_maximized() || st.video_ui.borrow().was_maximized_before_fs;
    st.settings.window = WindowGeometry {
        width: size.width,
        height: size.height,
        x: Some(pos.x),
        y: Some(pos.y),
        maximized,
    }
    .clamped();
    st.persist_settings();
}

pub fn persist_and_quit(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    persist_window_and_resume(win, state);
    if let Err(err) = win.hide() {
        tracing::warn!(error = %err, "gagal menyembunyikan jendela saat keluar");
    }
    if let Err(err) = slint::quit_event_loop() {
        tracing::warn!(error = %err, "gagal menghentikan event loop Slint");
    }
}

/// Menangani aksi Pengaturan khusus integrasi Windows Desktop.
pub fn handle_desktop_settings_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    param: &str,
) -> bool {
    let enabled = param == "true";
    match act {
        "set-win-single-instance" => {
            update_desktop_bool(
                win,
                state,
                |d| d.single_instance = enabled,
                "Single-Instance Explorer",
            );
        }
        "set-win-minimize-tray" => {
            update_desktop_bool(
                win,
                state,
                |d| d.minimize_to_tray = enabled,
                "Minimize ke System Tray",
            );
        }
        "set-win-smtc" => {
            update_desktop_bool(
                win,
                state,
                |d| d.enable_smtc = enabled,
                "Kontrol Media Windows (SMTC)",
            );
        }
        "set-win-taskbar-progress" => {
            update_desktop_bool(
                win,
                state,
                |d| d.show_taskbar_progress = enabled,
                "Progres Taskbar Windows",
            );
        }
        "set-win-keep-awake" => {
            update_desktop_bool(
                win,
                state,
                |d| d.prevent_display_sleep_on_video = enabled,
                "Penjaga Layar Tetap Menyala saat Video",
            );
        }
        "set-win-notify-toast" => {
            update_desktop_bool(
                win,
                state,
                |d| d.notify_on_job_complete = enabled,
                "Notifikasi Tugas Selesai",
            );
        }
        _ => return handle_explorer_action(win, state, act, enabled),
    }
    true
}

fn handle_explorer_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    enabled: bool,
) -> bool {
    match act {
        "set-win-context-menu" => match set_context_menu_enabled(enabled) {
            Ok(msg) => {
                {
                    let mut st = state.borrow_mut();
                    st.settings.desktop.explorer_context_menu = enabled;
                    st.persist_settings();
                }
                settings_view::sync_settings_to_ui(win, state);
                settings_view::refresh_diagnostics_async(state);
                shell::set_status(win, &msg, StatusTone::Ok);
            }
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        "register-open-with" => {
            let ctx = state.borrow().settings.desktop.explorer_context_menu;
            match register_open_with_current_exe(ctx) {
                Ok(msg) => {
                    shell::set_status(win, &msg, StatusTone::Ok);
                    settings_view::refresh_diagnostics_async(state);
                }
                Err(err) => shell::set_status(win, &err, StatusTone::Error),
            }
        }
        "unregister-open-with" => match unregister_open_with_current_exe() {
            Ok(msg) => {
                {
                    let mut st = state.borrow_mut();
                    st.settings.desktop.explorer_context_menu = false;
                    st.persist_settings();
                }
                settings_view::sync_settings_to_ui(win, state);
                settings_view::refresh_diagnostics_async(state);
                shell::set_status(win, &msg, StatusTone::Ok);
            }
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        "open-default-apps" => match open_windows_default_apps() {
            Ok(()) => shell::set_status(
                win,
                "Membuka Pengaturan Aplikasi Bawaan Windows",
                StatusTone::Info,
            ),
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        },
        _ => return false,
    }
    true
}

fn update_desktop_bool(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    mutate: impl FnOnce(&mut crate::domain::desktop_integration::DesktopIntegrationSettings),
    label: &str,
) {
    {
        let mut st = state.borrow_mut();
        mutate(&mut st.settings.desktop);
        st.persist_settings();
    }
    settings_view::sync_settings_to_ui(win, state);
    shell::set_status(win, &format!("{label} diperbarui"), StatusTone::Ok);
}

fn is_window_minimized_or_unfocused(win: &MainWindow) -> bool {
    if win.window().is_minimized() {
        return true;
    }
    let mut unfocused = false;
    win.window().with_winit_window(|w| {
        unfocused = !w.has_focus();
    });
    unfocused
}
