//! Kontroler layar video player (Plan 07): OSD auto-hide, seekbar preview, resume banner SQLite,
//! always-on-top, screenshot PNG/JPG, dan sinkronisasi tema DWM aman via `winit`.

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use directories::UserDirs;
use slint::{
    ComponentHandle, TimerMode,
    winit_030::{
        WinitWindowAccessor,
        winit::window::{Fullscreen, Theme as WinitTheme, WindowLevel},
    },
};

use crate::{
    domain::{
        playback::{PlaybackCommand, PlaybackEngine, format_time_hms, seek_preview_time},
        storage::{HistoryRepository, ThemePreference},
    },
    infra::storage::StorageWorker,
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, input, shell, video_settings};

pub use video_settings::VideoUiState;

const OSD_AUTO_HIDE_MS: u64 = 2_500;
const RESUME_MIN_POS_MS: i64 = 2_000;
const FS_MAXIMIZE_SETTLE_MS: u64 = 30;

pub fn wire_video_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    video_settings::apply_settings_to_ui(ui, &video.borrow());
    wire_osd_and_seek(ui, state, video);
    wire_osd_chrome_toggles(ui, state, video);
    video_settings::wire_settings_actions(ui, state, video);
    wire_resume_and_retry(ui, state, video);
}

pub fn toggle_fullscreen(ui: &MainWindow, video: &Rc<RefCell<VideoUiState>>) {
    let currently_fs = ui.get_is_fullscreen() || ui.window().is_fullscreen();
    let next = !currently_fs;
    video.borrow().fs_transition_timer.stop();

    if next {
        let was_max = ui.window().is_maximized() || ui.get_is_maximized();
        video.borrow_mut().was_maximized_before_fs = was_max;
        ui.set_is_fullscreen(true);
        ui.set_osd_visible(true);
        restart_osd_timer(ui, video);

        if was_max {
            // Lepas status WS_MAXIMIZE terlebih dulu agar winit Borderless Fullscreen menutupi taskbar Windows.
            ui.window().set_maximized(false);
            ui.set_is_maximized(false);
            let weak = ui.as_weak();
            video.borrow().fs_transition_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(FS_MAXIMIZE_SETTLE_MS),
                move || {
                    if let Some(win) = weak.upgrade()
                        && win.get_is_fullscreen()
                    {
                        apply_borderless_fullscreen(&win, true);
                    }
                },
            );
        } else {
            apply_borderless_fullscreen(ui, true);
        }
    } else {
        video.borrow().osd_timer.stop();
        apply_borderless_fullscreen(ui, false);
        ui.set_is_fullscreen(false);
        ui.set_osd_visible(true);

        let restore_max = std::mem::take(&mut video.borrow_mut().was_maximized_before_fs);
        if restore_max {
            let weak = ui.as_weak();
            video.borrow().fs_transition_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(FS_MAXIMIZE_SETTLE_MS),
                move || {
                    if let Some(win) = weak.upgrade()
                        && !win.get_is_fullscreen()
                    {
                        win.window().set_maximized(true);
                        win.set_is_maximized(true);
                        win.window().request_redraw();
                    }
                },
            );
        }
    }
    ui.window().request_redraw();
}

fn apply_borderless_fullscreen(ui: &MainWindow, enable: bool) {
    ui.window().set_fullscreen(enable);
    ui.window().with_winit_window(|w| {
        if enable {
            w.set_fullscreen(Some(Fullscreen::Borderless(w.current_monitor())));
        } else {
            w.set_fullscreen(None);
        }
    });
    ui.window().request_redraw();
}

pub fn wake_osd(ui: &MainWindow, video: &Rc<RefCell<VideoUiState>>) {
    if !ui.get_is_fullscreen() {
        ui.set_osd_visible(true);
        return;
    }
    ui.set_osd_visible(true);
    restart_osd_timer(ui, video);
}

/// Sinkronisasi atribut tema DWM (`DWMWA_USE_IMMERSIVE_DARK_MODE`) secara aman via `winit`.
pub fn sync_winit_theme(ui: &MainWindow, pref: ThemePreference) {
    let winit_theme = match pref {
        ThemePreference::Dark => Some(WinitTheme::Dark),
        ThemePreference::Light => Some(WinitTheme::Light),
        ThemePreference::System => None,
    };
    ui.window().with_winit_window(|w| {
        w.set_theme(winit_theme);
    });
}

/// Mengecek posisi resume tersimpan di thread SQLite tanpa memblokir thread UI.
pub fn query_resume_async(
    ui: &MainWindow,
    storage: &StorageWorker,
    video: &Rc<RefCell<VideoUiState>>,
    path: &Path,
) {
    let weak = ui.as_weak();
    let resume_slot = Arc::clone(&video.borrow().resume_pos_secs);
    let key = path.to_string_lossy().into_owned();
    let expected_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    if let Err(err) = storage.submit(Box::new(move |db| {
        let Ok(Some(pos_ms)) = db.get_resume_position(&key) else {
            return;
        };
        if pos_ms < RESUME_MIN_POS_MS {
            return;
        }
        let pos_secs = (pos_ms as f64) / 1000.0;
        let dispatch = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            if win.get_has_active_media()
                && win
                    .get_active_media_title()
                    .as_str()
                    .eq_ignore_ascii_case(&expected_name)
            {
                if let Ok(mut guard) = resume_slot.lock() {
                    *guard = Some(pos_secs);
                }
                win.set_resume_time_text(format_time_hms(pos_secs).into());
                win.set_resume_available(true);
            }
        });
        if let Err(err) = dispatch {
            tracing::trace!(error = %err, "gagal menampilkan banner resume di event loop");
        }
    })) {
        tracing::warn!(error = %err, "gagal menjadwalkan kueri posisi resume");
    }
}

pub fn capture_screenshot(ui: &MainWindow, state: &Rc<RefCell<AppState>>, ext: &str) {
    let dir = default_screenshot_dir();
    if let Err(err) = fs::create_dir_all(&dir) {
        notify_status(
            ui,
            state,
            format!(
                "{}: {err}",
                crate::domain::i18n::tr(
                    "Gagal membuat folder tangkapan layar",
                    "Failed to create screenshot folder"
                )
            ),
            StatusTone::Error,
        );
        return;
    }
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let target = dir.join(format_screenshot_filename(millis, ext));
    let res = state
        .borrow()
        .playback
        .borrow_mut()
        .send(PlaybackCommand::Screenshot(target.clone()));
    match res {
        Ok(()) => notify_status(
            ui,
            state,
            format!(
                "{}: {}",
                crate::domain::i18n::tr("Tangkapan layar disimpan", "Screenshot saved"),
                target.display()
            ),
            StatusTone::Ok,
        ),
        Err(err) => notify_status(ui, state, err.to_string(), StatusTone::Warn),
    }
}

pub fn notify_status(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    msg: String,
    tone: StatusTone,
) {
    state
        .borrow()
        .playback
        .borrow_mut()
        .set_transient_status(msg.clone(), tone);
    shell::set_status(ui, &msg, tone);
}

fn wire_osd_and_seek(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let vid = Rc::clone(video);
    ui.on_pointer_activity(move || {
        if let Some(win) = weak.upgrade() {
            wake_osd(&win, &vid);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_seek_to_ratio(move |ratio| {
        let Some(win) = weak.upgrade() else {
            return;
        };
        wake_osd(&win, &vid);
        let dur = st
            .borrow()
            .playback
            .borrow()
            .engine
            .snapshot()
            .duration_secs;
        if dur <= 0.0 {
            return;
        }
        let target = f64::from(ratio.clamp(0.0, 1.0)) * dur;
        if let Err(err) = st
            .borrow()
            .playback
            .borrow_mut()
            .send(PlaybackCommand::SeekAbsolute(target))
        {
            notify_status(&win, &st, err.to_string(), StatusTone::Warn);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_seek_hover_ratio(move |ratio| {
        if let Some(win) = weak.upgrade() {
            let dur = st
                .borrow()
                .playback
                .borrow()
                .engine
                .snapshot()
                .duration_secs;
            win.set_hover_time_text(seek_preview_time(f64::from(ratio), dur).into());
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_skip_relative(move |secs| {
        let Some(win) = weak.upgrade() else {
            return;
        };
        wake_osd(&win, &vid);
        if let Err(err) = st
            .borrow()
            .playback
            .borrow_mut()
            .send(PlaybackCommand::SeekRelative(f64::from(secs)))
        {
            notify_status(&win, &st, err.to_string(), StatusTone::Warn);
        }
    });
}

fn wire_osd_chrome_toggles(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_speed_step_clicked(move |dir| {
        if let Some(win) = weak.upgrade() {
            wake_osd(&win, &vid);
            super::shortcuts::adjust_speed(&win, &st, if dir < 0 { -0.25 } else { 0.25 });
        }
    });

    let weak = ui.as_weak();
    let vid = Rc::clone(video);
    ui.on_toggle_settings_clicked(move || {
        if let Some(win) = weak.upgrade() {
            let next = !win.get_settings_open();
            win.set_settings_open(next);
            if next {
                vid.borrow().osd_timer.stop();
                win.set_osd_visible(true);
            } else {
                wake_osd(&win, &vid);
            }
        }
    });

    let weak = ui.as_weak();
    let vid = Rc::clone(video);
    ui.on_toggle_pin_clicked(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let next = !vid.borrow().always_on_top;
        vid.borrow_mut().always_on_top = next;
        win.set_pinned(next);
        win.window().with_winit_window(|w| {
            w.set_window_level(if next {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        });
    });
}

fn wire_resume_and_retry(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_resume_accepted(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let target = vid
            .borrow()
            .resume_pos_secs
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        win.set_resume_available(false);
        if let Some(secs) = target
            && let Err(err) = st
                .borrow()
                .playback
                .borrow_mut()
                .send(PlaybackCommand::SeekAbsolute(secs))
        {
            notify_status(&win, &st, err.to_string(), StatusTone::Warn);
        }
    });

    let weak = ui.as_weak();
    let vid = Rc::clone(video);
    ui.on_resume_dismissed(move || {
        if let Some(win) = weak.upgrade() {
            if let Ok(mut g) = vid.borrow().resume_pos_secs.lock() {
                *g = None;
            }
            win.set_resume_available(false);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_retry_media_clicked(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let path = st.borrow().active_media_path.clone();
        if let Some(p) = path {
            input::open_media_path(&win, &st, p);
        } else {
            win.set_video_view_state(VideoViewState::Empty);
            input::pick_and_open_media(&win, &st);
        }
    });
}

fn restart_osd_timer(ui: &MainWindow, video: &Rc<RefCell<VideoUiState>>) {
    let weak = ui.as_weak();
    let timer = &video.borrow().osd_timer;
    timer.stop();
    timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(OSD_AUTO_HIDE_MS),
        move || {
            if let Some(win) = weak.upgrade()
                && win.get_is_fullscreen()
                && !win.get_settings_open()
            {
                win.set_osd_visible(false);
            }
        },
    );
}

fn default_screenshot_dir() -> PathBuf {
    if let Some(dirs) = UserDirs::new()
        && let Some(pics) = dirs.picture_dir()
    {
        return pics.join("MPlay");
    }
    std::env::temp_dir().join("MPlay")
}

#[must_use]
pub fn format_screenshot_filename(epoch_millis: u128, ext: &str) -> String {
    let clean = match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        _ => "png",
    };
    format!("mplay-screenshot-{epoch_millis}.{clean}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_screenshot_filenames_safely() {
        assert_eq!(
            format_screenshot_filename(12345, "PNG"),
            "mplay-screenshot-12345.png"
        );
        assert_eq!(
            format_screenshot_filename(67890, "jpeg"),
            "mplay-screenshot-67890.jpg"
        );
        assert_eq!(
            format_screenshot_filename(1, "exe"),
            "mplay-screenshot-1.png"
        );
    }
}
