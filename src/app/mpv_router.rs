//! Router rendering OpenGL `libmpv2` untuk Pemutar utama (`NowPlaying`) dan Preview `AutoSubtitle` (Plan 18.a).

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use slint::{ComponentHandle, RenderingState};

use crate::{
    domain::{
        media_kind::MediaKind,
        playback::{PlaybackCommand, compute_viewport_margins, compute_viewport_margins_bounded},
    },
    infra::mpv::MpvEngine,
    ui::{AppPage, MainWindow, StatusTone},
};

use super::{playback::PlaybackController, shell};

pub fn wire_mpv_rendering(
    ui: &MainWindow,
    engine: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    sub_engine: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    pending_path: &Rc<RefCell<Option<(PathBuf, MediaKind)>>>,
    pending_sub_path: &Rc<RefCell<Option<PathBuf>>>,
) {
    let weak = ui.as_weak();
    let engine_ref = Rc::clone(engine);
    let sub_ref = Rc::clone(sub_engine);
    let pending_ref = Rc::clone(pending_path);
    let pending_sub_ref = Rc::clone(pending_sub_path);

    let res = ui
        .window()
        .set_rendering_notifier(move |render_state, api| match render_state {
            RenderingState::RenderingSetup => {
                if let Some(win) = weak.upgrade() {
                    shell::apply_native_window_corners(&win);
                }
                setup_gl_instance(api, &weak, &engine_ref, &pending_ref);
                setup_sub_gl_instance(api, &weak, &sub_ref, &pending_sub_ref);
            }
            RenderingState::BeforeRendering => {
                if let Some(win) = weak.upgrade() {
                    render_active_viewport(&win, &engine_ref, &sub_ref);
                }
            }
            RenderingState::AfterRendering => {
                if let Some(win) = weak.upgrade() {
                    if win.get_active_page() == AppPage::AutoSubtitle
                        && win.get_sub_preview_surface_active()
                    {
                        sub_ref.borrow().engine.report_swap();
                    } else if win.get_active_page() == AppPage::NowPlaying
                        && win.get_video_surface_active()
                    {
                        engine_ref.borrow().engine.report_swap();
                    }
                }
            }
            RenderingState::RenderingTeardown => {
                engine_ref.borrow_mut().engine.teardown_gl();
                sub_ref.borrow_mut().engine.teardown_gl();
            }
            _ => {}
        });

    if let Err(err) = res {
        tracing::warn!(error = ?err, "gagal memasang rendering notifier Slint");
    }
}

fn setup_gl_instance(
    api: &slint::GraphicsAPI<'_>,
    weak: &slint::Weak<MainWindow>,
    engine_ref: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    pending_ref: &Rc<RefCell<Option<(PathBuf, MediaKind)>>>,
) {
    let weak_update = weak.clone();
    let mut ctrl = engine_ref.borrow_mut();
    let res = ctrl.engine.setup_gl(api, move || {
        let w = weak_update.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = w.upgrade() {
                win.window().request_redraw();
            }
        });
    });
    match res {
        Ok(()) => {
            if let Some((path, kind)) = pending_ref.borrow_mut().take()
                && let Err(err) = ctrl.load_media(path, kind, 0.0)
                && let Some(win) = weak.upgrade()
            {
                shell::set_status(&win, &err.to_string(), StatusTone::Error);
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "inisialisasi libmpv ditunda/gagal");
            if let Some(win) = weak.upgrade() {
                shell::set_status(&win, &err.to_string(), StatusTone::Warn);
            }
        }
    }
}

fn setup_sub_gl_instance(
    api: &slint::GraphicsAPI<'_>,
    weak: &slint::Weak<MainWindow>,
    sub_ref: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    pending_sub_ref: &Rc<RefCell<Option<PathBuf>>>,
) {
    let weak_update = weak.clone();
    let mut ctrl = sub_ref.borrow_mut();
    let res = ctrl.engine.setup_gl(api, move || {
        let w = weak_update.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = w.upgrade()
                && win.get_active_page() == AppPage::AutoSubtitle
            {
                win.window().request_redraw();
            }
        });
    });
    if let Ok(()) = res
        && let Some(path) = pending_sub_ref.borrow_mut().take()
    {
        let _ = ctrl.load_media(path, MediaKind::Video, 0.0);
        let _ = ctrl.send(PlaybackCommand::SetPaused(true));
    }
}

fn render_active_viewport(
    win: &MainWindow,
    engine_ref: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    sub_ref: &Rc<RefCell<PlaybackController<MpvEngine>>>,
) {
    let size = win.window().size();
    let scale = f64::from(win.window().scale_factor()).max(1.0);
    let page = win.get_active_page();
    if page == AppPage::AutoSubtitle && win.get_sub_preview_surface_active() {
        let margins = compute_viewport_margins_bounded(
            f64::from(size.width) / scale,
            f64::from(size.height) / scale,
            f64::from(win.get_sub_video_x()),
            f64::from(win.get_sub_video_y()),
            f64::from(win.get_sub_video_w()),
            f64::from(win.get_sub_video_h()),
            0.85,
        );
        let mut ctrl = sub_ref.borrow_mut();
        ctrl.engine.set_viewport_margins(margins);
        ctrl.engine.render_frame(size.width, size.height);
    } else if page == AppPage::NowPlaying
        && !win.get_is_audio_mode()
        && win.get_video_surface_active()
    {
        let margins = if win.window().is_fullscreen() {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            compute_viewport_margins(
                f64::from(size.width) / scale,
                f64::from(size.height) / scale,
                f64::from(win.get_video_x()),
                f64::from(win.get_video_y()),
                f64::from(win.get_video_w()),
                f64::from(win.get_video_h()),
            )
        };
        let mut ctrl = engine_ref.borrow_mut();
        ctrl.engine.set_viewport_margins(margins);
        ctrl.engine.render_frame(size.width, size.height);
    }
}
