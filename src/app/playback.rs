//! Orkestrasi `PlaybackEngine`, throttling pembaruan UI (~10 Hz), dan simpan posisi resume SQLite.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use slint::{ComponentHandle, RenderingState, Timer, TimerMode};

use crate::{
    domain::{
        media_kind::MediaKind,
        playback::{
            HwDecMode, PlaybackCommand, PlaybackEngine, PlaybackError, PlaybackSnapshot,
            PlaybackState, RESUME_SAVE_INTERVAL_SECS, compute_viewport_margins, format_speed,
            format_time_hms, should_save_resume,
        },
        storage::{HistoryRepository, MediaHistoryEntry, MediaType},
    },
    infra::{mpv::MpvEngine, storage::StorageWorker},
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::shell;

const UI_REFRESH_MS: u64 = 100;
const TRANSIENT_STATUS_SECS: u64 = 2;

#[derive(Debug, Clone)]
struct TransientStatus {
    text: String,
    tone: StatusTone,
    expires_at: Instant,
}

pub struct PlaybackController<E: PlaybackEngine> {
    pub engine: E,
    last_resume_save: Instant,
    last_media_type: MediaType,
    transient_status: Option<TransientStatus>,
}

impl<E: PlaybackEngine> PlaybackController<E> {
    pub fn new(engine: E) -> Self {
        Self {
            engine,
            last_resume_save: Instant::now(),
            last_media_type: MediaType::Video,
            transient_status: None,
        }
    }

    pub fn set_transient_status(&mut self, text: String, tone: StatusTone) {
        self.transient_status = Some(TransientStatus {
            text,
            tone,
            expires_at: Instant::now() + Duration::from_secs(TRANSIENT_STATUS_SECS),
        });
    }

    pub fn active_transient_status(&mut self) -> Option<(String, StatusTone)> {
        let expired = self
            .transient_status
            .as_ref()
            .is_some_and(|s| Instant::now() >= s.expires_at);
        if expired {
            self.transient_status = None;
        }
        self.transient_status
            .as_ref()
            .map(|s| (s.text.clone(), s.tone))
    }

    pub fn load_media(
        &mut self,
        path: PathBuf,
        kind: MediaKind,
        start_secs: f64,
    ) -> Result<(), PlaybackError> {
        self.last_media_type = match kind {
            MediaKind::Audio => MediaType::Audio,
            MediaKind::Image => MediaType::Image,
            MediaKind::Playlist => MediaType::Stream,
            MediaKind::Video | MediaKind::Unsupported => MediaType::Video,
        };
        self.last_resume_save = Instant::now();
        self.engine.send(PlaybackCommand::Load { path, start_secs })
    }

    pub fn send(&mut self, cmd: PlaybackCommand) -> Result<(), PlaybackError> {
        self.engine.send(cmd)
    }

    pub fn build_resume_entry(&mut self, force: bool) -> Option<MediaHistoryEntry> {
        let snap = self.engine.snapshot();
        if !should_save_resume(&snap.path, snap.position_secs, snap.duration_secs) {
            return None;
        }
        if !force && self.last_resume_save.elapsed().as_secs_f64() < RESUME_SAVE_INTERVAL_SECS {
            return None;
        }
        self.last_resume_save = Instant::now();
        let path = snap.path?;
        Some(MediaHistoryEntry {
            path_or_url: path.to_string_lossy().into_owned(),
            media_type: self.last_media_type,
            title: snap.media_title,
            last_position_ms: (snap.position_secs * 1000.0).round() as i64,
            duration_ms: (snap.duration_secs * 1000.0).round() as i64,
            play_count: 1,
            last_played_at: now_unix_secs(),
        })
    }
}

pub fn wire_mpv_rendering(
    ui: &MainWindow,
    engine: &Rc<RefCell<PlaybackController<MpvEngine>>>,
    pending_path: &Rc<RefCell<Option<(PathBuf, MediaKind)>>>,
) {
    let weak = ui.as_weak();
    let engine_ref = Rc::clone(engine);
    let pending_ref = Rc::clone(pending_path);

    let res = ui
        .window()
        .set_rendering_notifier(move |render_state, api| match render_state {
            RenderingState::RenderingSetup => {
                let weak_update = weak.clone();
                let mut ctrl = engine_ref.borrow_mut();
                let setup_res = ctrl.engine.setup_gl(api, move || {
                    let w = weak_update.clone();
                    if let Err(err) = slint::invoke_from_event_loop(move || {
                        if let Some(win) = w.upgrade() {
                            win.window().request_redraw();
                        }
                    }) {
                        tracing::trace!(error = %err, "gagal menjadwalkan redraw dari libmpv");
                    }
                });
                match setup_res {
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
            RenderingState::BeforeRendering => {
                if let Some(win) = weak.upgrade() {
                    let size = win.window().size();
                    let scale = f64::from(win.window().scale_factor()).max(1.0);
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
            RenderingState::AfterRendering => {
                engine_ref.borrow().engine.report_swap();
            }
            RenderingState::RenderingTeardown => {
                engine_ref.borrow_mut().engine.teardown_gl();
            }
            _ => {}
        });

    if let Err(err) = res {
        tracing::warn!(error = ?err, "gagal memasang rendering notifier Slint");
    }
}

pub fn start_ui_sync_timer(ui: &MainWindow, state: &Rc<RefCell<super::AppState>>) -> Timer {
    let timer = Timer::default();
    let weak = ui.as_weak();
    let state_ref = Rc::clone(state);

    timer.start(
        TimerMode::Repeated,
        Duration::from_millis(UI_REFRESH_MS),
        move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            super::input::drain_pending_dialogs(&win, &state_ref);
            super::stream_view::drain_stream_updates(&win, &state_ref);
            super::convert_view::drain_convert_updates(&win, &state_ref);

            let (engine_ref, storage_ref, audio_ref) = {
                let st = state_ref.borrow();
                (
                    Rc::clone(&st.playback),
                    Rc::clone(&st.storage),
                    Rc::clone(&st.audio_ui),
                )
            };
            super::audio_view::drain_loaded_queue(&audio_ref);
            let (snap, resume_entry, transient) = {
                let mut ctrl = engine_ref.borrow_mut();
                ctrl.engine.refresh();
                let snap = ctrl.engine.snapshot();
                let resume = ctrl.build_resume_entry(false);
                let transient = ctrl.active_transient_status();
                (snap, resume, transient)
            };

            apply_snapshot_to_ui(&win, &snap, transient);
            super::audio_view::maybe_auto_advance(
                &win,
                &engine_ref,
                &audio_ref,
                matches!(snap.state, PlaybackState::Ended),
            );

            if let Some(entry) = resume_entry {
                save_resume_async(&storage_ref, entry);
            }
        },
    );
    timer
}

pub fn save_resume_async(storage: &StorageWorker, entry: MediaHistoryEntry) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(db_err) = db.upsert_entry(&entry) {
            tracing::warn!(error = %db_err, "gagal menyimpan posisi resume");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas simpan resume");
    }
}

fn apply_snapshot_to_ui(
    win: &MainWindow,
    snap: &PlaybackSnapshot,
    transient: Option<(String, StatusTone)>,
) {
    win.set_speed_text(format_speed(snap.speed).into());
    let has_media = snap.path.is_some();
    win.set_video_surface_active(
        has_media && !win.get_is_audio_mode() && !matches!(snap.state, PlaybackState::Idle),
    );

    if !has_media {
        if !win.get_has_active_media() {
            win.set_video_view_state(VideoViewState::Empty);
        }
        return;
    }

    match &snap.state {
        PlaybackState::Idle => win.set_video_view_state(VideoViewState::Empty),
        PlaybackState::Loading | PlaybackState::Buffering => {
            win.set_video_view_state(VideoViewState::Loading);
        }
        PlaybackState::Failed(err) => {
            win.set_error_detail(err.to_string().into());
            win.set_video_view_state(VideoViewState::Failed);
        }
        PlaybackState::Playing | PlaybackState::Paused | PlaybackState::Ended => {
            win.set_video_view_state(VideoViewState::Active);
        }
    }

    win.set_playing(matches!(snap.state, PlaybackState::Playing));
    win.set_time_text(
        format!(
            "{} / {}",
            format_time_hms(snap.position_secs),
            format_time_hms(snap.duration_secs)
        )
        .into(),
    );
    let progress = if snap.duration_secs > 0.0 {
        (snap.position_secs / snap.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    win.set_progress(progress);

    let hwdec_label = if snap.width > 0 && snap.height > 0 {
        let codec = if snap.video_codec.is_empty() {
            ""
        } else {
            snap.video_codec.as_str()
        };
        if codec.is_empty() {
            format!(
                "{}x{} {:.0}fps  hwdec: {}",
                snap.width, snap.height, snap.fps, snap.hwdec_current
            )
        } else {
            format!(
                "{}x{} {:.0}fps  {}  hwdec: {}",
                snap.width, snap.height, snap.fps, codec, snap.hwdec_current
            )
        }
    } else {
        format!("hwdec: {}", snap.hwdec_current)
    };
    win.set_hwdec_text(hwdec_label.clone().into());
    win.set_info_text(hwdec_label.into());

    if let Some((text, tone)) = transient {
        shell::set_status(win, &text, tone);
    } else if snap.high_drop_warning {
        shell::set_status(
            win,
            "Drop frame tinggi — coba mode hwdec Nonaktif (Software)",
            StatusTone::Warn,
        );
    } else {
        let tone = match snap.state {
            PlaybackState::Playing => StatusTone::Ok,
            PlaybackState::Loading | PlaybackState::Buffering => StatusTone::Info,
            PlaybackState::Failed(_) => StatusTone::Error,
            PlaybackState::Idle | PlaybackState::Paused | PlaybackState::Ended => {
                StatusTone::Neutral
            }
        };
        shell::set_status(win, snap.state.label_id(), tone);
    }
}

pub fn create_mpv_controller(volume: u8) -> PlaybackController<MpvEngine> {
    PlaybackController::new(MpvEngine::new(volume, HwDecMode::AutoSafe))
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockEngine {
        commands: Vec<PlaybackCommand>,
        snap: PlaybackSnapshot,
    }

    impl MockEngine {
        fn new() -> Self {
            Self {
                commands: Vec::new(),
                snap: PlaybackSnapshot::default(),
            }
        }
    }

    impl PlaybackEngine for MockEngine {
        fn send(&mut self, command: PlaybackCommand) -> Result<(), PlaybackError> {
            match &command {
                PlaybackCommand::Load { path, start_secs } => {
                    self.snap.path = Some(path.clone());
                    self.snap.media_title = "demo.mkv".into();
                    self.snap.position_secs = *start_secs;
                    self.snap.duration_secs = 120.0;
                    self.snap.state = PlaybackState::Playing;
                }
                PlaybackCommand::SetSpeed(s) => self.snap.speed = *s,
                PlaybackCommand::Stop => {
                    self.snap.path = None;
                    self.snap.state = PlaybackState::Idle;
                }
                _ => {}
            }
            self.commands.push(command);
            Ok(())
        }

        fn snapshot(&self) -> PlaybackSnapshot {
            self.snap.clone()
        }

        fn is_available(&self) -> bool {
            true
        }
    }

    #[test]
    fn forwards_commands_and_builds_resume_entry() {
        let mut ctrl = PlaybackController::new(MockEngine::new());
        ctrl.load_media(PathBuf::from("demo.mkv"), MediaKind::Video, 15.0)
            .unwrap();
        assert_eq!(ctrl.engine.commands.len(), 1);
        assert!(ctrl.build_resume_entry(false).is_none());

        let forced = ctrl.build_resume_entry(true).unwrap();
        assert_eq!(forced.path_or_url, "demo.mkv");
        assert_eq!(forced.last_position_ms, 15_000);
        assert_eq!(forced.duration_ms, 120_000);
        assert_eq!(forced.media_type, MediaType::Video);

        ctrl.send(PlaybackCommand::SetSpeed(1.5)).unwrap();
        assert_eq!(ctrl.engine.snapshot().speed, 1.5);
        ctrl.send(PlaybackCommand::Stop).unwrap();
        assert!(ctrl.build_resume_entry(true).is_none());
    }

    #[test]
    fn preserves_transient_status_before_expiry() {
        let mut ctrl = PlaybackController::new(MockEngine::new());
        assert!(ctrl.active_transient_status().is_none());
        ctrl.set_transient_status("Kecepatan: 1.25x".into(), StatusTone::Info);
        let active = ctrl.active_transient_status().unwrap();
        assert_eq!(active.0, "Kecepatan: 1.25x");
        assert_eq!(active.1, StatusTone::Info);
    }
}
