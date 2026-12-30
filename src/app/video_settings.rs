//! State & callback panel pengaturan video (Plan 07): hwdec, rasio, rotasi, loop, A-B repeat,
//! subtitle (delay/ukuran/posisi/warna), audio delay, dan penyesuaian visual.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::{ComponentHandle, Timer};

use crate::{
    domain::{
        i18n,
        playback::{
            HwDecMode, PlaybackCommand, PlaybackEngine, SubtitleStyle, VideoAdjustments,
            next_rotation_deg,
        },
    },
    ui::{MainWindow, StatusTone},
};

use super::{AppState, video_view};

const ASPECT_OPTIONS: &[(&str, &str)] = &[
    ("Otomatis", "no"),
    ("16:9", "16:9"),
    ("4:3", "4:3"),
    ("21:9", "21:9"),
    ("1:1", "1:1"),
];
const SUB_COLORS: &[(&str, &str)] = &[
    ("Putih", "#FFFFFF"),
    ("Kuning", "#FFD54F"),
    ("Hijau", "#81C784"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AbLoopState {
    Off,
    PointA(f64),
    Active { a: f64, b: f64 },
}

impl AbLoopState {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => i18n::tr("A-B: Mati", "A-B: Off"),
            Self::PointA(_) => "A-B: Set B",
            Self::Active { .. } => i18n::tr("A-B: Aktif", "A-B: On"),
        }
    }
}

pub struct VideoUiState {
    pub hwdec: HwDecMode,
    pub aspect_idx: usize,
    pub rotation_deg: i32,
    pub loop_file: bool,
    pub ab_loop: AbLoopState,
    pub sub_style: SubtitleStyle,
    pub sub_color_idx: usize,
    pub audio_delay_secs: f64,
    pub adjustments: VideoAdjustments,
    pub always_on_top: bool,
    pub was_maximized_before_fs: bool,
    pub resume_pos_secs: Arc<Mutex<Option<f64>>>,
    pub osd_timer: Timer,
    pub fs_transition_timer: Timer,
}

impl Default for VideoUiState {
    fn default() -> Self {
        Self {
            hwdec: HwDecMode::AutoSafe,
            aspect_idx: 0,
            rotation_deg: 0,
            loop_file: false,
            ab_loop: AbLoopState::Off,
            sub_style: SubtitleStyle::default(),
            sub_color_idx: 0,
            audio_delay_secs: 0.0,
            adjustments: VideoAdjustments::default(),
            always_on_top: false,
            was_maximized_before_fs: false,
            resume_pos_secs: Arc::new(Mutex::new(None)),
            osd_timer: Timer::default(),
            fs_transition_timer: Timer::default(),
        }
    }
}

pub fn apply_settings_to_ui(ui: &MainWindow, v: &VideoUiState) {
    ui.set_hwdec_label(v.hwdec.label_localized().into());
    let aspect = if v.aspect_idx == 0 {
        i18n::tr("Otomatis", "Auto")
    } else {
        ASPECT_OPTIONS[v.aspect_idx].0
    };
    ui.set_aspect_label(aspect.into());
    ui.set_rotation_deg(v.rotation_deg);
    ui.set_loop_file(v.loop_file);
    ui.set_ab_label(v.ab_loop.label().into());
    let sub_color = match v.sub_color_idx {
        0 => i18n::tr("Putih", "White"),
        1 => i18n::tr("Kuning", "Yellow"),
        _ => i18n::tr("Hijau", "Green"),
    };
    ui.set_sub_color_label(sub_color.into());
    ui.set_sub_delay_ms((v.sub_style.delay_secs * 1000.0).round() as i32);
    ui.set_sub_font_size(i32::try_from(v.sub_style.font_size).unwrap_or(48));
    ui.set_sub_pos_percent(i32::from(v.sub_style.pos_percent));
    ui.set_audio_delay_ms((v.audio_delay_secs * 1000.0).round() as i32);
    ui.set_brightness(v.adjustments.brightness);
    ui.set_contrast(v.adjustments.contrast);
    ui.set_saturation(v.adjustments.saturation);
    ui.set_gamma(v.adjustments.gamma);
}

pub fn wire_settings_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    wire_playback_options(ui, state, video);
    wire_load_subtitle(ui, state);
    wire_subtitle_options(ui, state, video);
    wire_audio_options(ui, state, video);
    wire_visual_and_capture_options(ui, state, video);
}

fn wire_playback_options(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_cycle_hwdec(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let next = next_hwdec_mode(vid.borrow().hwdec);
        vid.borrow_mut().hwdec = next;
        win.set_hwdec_label(short_hwdec_label(next).into());
        send_or_warn(&win, &st, PlaybackCommand::SetHwDec(next));
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_cycle_aspect(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let idx = (vid.borrow().aspect_idx + 1) % ASPECT_OPTIONS.len();
        vid.borrow_mut().aspect_idx = idx;
        let (label, value) = ASPECT_OPTIONS[idx];
        win.set_aspect_label(label.into());
        send_or_warn(&win, &st, PlaybackCommand::SetAspectRatio(value.into()));
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_rotate_clicked(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let deg = next_rotation_deg(vid.borrow().rotation_deg);
        vid.borrow_mut().rotation_deg = deg;
        win.set_rotation_deg(deg);
        send_or_warn(&win, &st, PlaybackCommand::SetRotation(deg));
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_toggle_loop(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let next = !vid.borrow().loop_file;
        vid.borrow_mut().loop_file = next;
        win.set_loop_file(next);
        send_or_warn(&win, &st, PlaybackCommand::SetLoopFile(next));
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_cycle_ab_repeat(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let pos = st
            .borrow()
            .playback
            .borrow()
            .engine
            .snapshot()
            .position_secs;
        let current = vid.borrow().ab_loop;
        let (next, cmd) = next_ab_loop(current, pos);
        vid.borrow_mut().ab_loop = next;
        win.set_ab_label(next.label().into());
        send_or_warn(&win, &st, cmd);
    });
}

fn wire_load_subtitle(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_load_subtitle_clicked(move || {
        if weak.upgrade().is_some() {
            super::input::pick_subtitle_async(&st);
        }
    });
}

pub fn add_subtitle_path(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: PathBuf) {
    let res = state
        .borrow()
        .playback
        .borrow_mut()
        .send(PlaybackCommand::AddSubtitle(path.clone()));
    match res {
        Ok(()) => video_view::notify_status(
            ui,
            state,
            format!(
                "{}: {}",
                i18n::tr("Subtitle dimuat", "Subtitle loaded"),
                path.file_name().and_then(|n| n.to_str()).unwrap_or("")
            ),
            StatusTone::Ok,
        ),
        Err(err) => video_view::notify_status(ui, state, err.to_string(), StatusTone::Warn),
    }
}

fn wire_subtitle_options(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_adjust_sub_delay(move |delta_ms| {
        if let Some(win) = weak.upgrade() {
            let style = {
                let mut v = vid.borrow_mut();
                v.sub_style.delay_secs += f64::from(delta_ms) / 1000.0;
                v.sub_style.clone()
            };
            push_sub_style(&win, &st, style);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_adjust_sub_size(move |delta_px| {
        if let Some(win) = weak.upgrade() {
            let style = {
                let mut v = vid.borrow_mut();
                let next = i32::try_from(v.sub_style.font_size).unwrap_or(48) + delta_px;
                v.sub_style.font_size = u32::try_from(next.clamp(12, 120)).unwrap_or(48);
                v.sub_style.clone()
            };
            push_sub_style(&win, &st, style);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_adjust_sub_pos(move |delta_pct| {
        if let Some(win) = weak.upgrade() {
            let style = {
                let mut v = vid.borrow_mut();
                let next = i32::from(v.sub_style.pos_percent) + delta_pct;
                v.sub_style.pos_percent = u8::try_from(next.clamp(10, 100)).unwrap_or(96);
                v.sub_style.clone()
            };
            push_sub_style(&win, &st, style);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_cycle_sub_color(move || {
        if let Some(win) = weak.upgrade() {
            let (label, style) = {
                let mut v = vid.borrow_mut();
                v.sub_color_idx = (v.sub_color_idx + 1) % SUB_COLORS.len();
                let (lbl, hex) = SUB_COLORS[v.sub_color_idx];
                v.sub_style.color_hex = hex.into();
                (lbl, v.sub_style.clone())
            };
            win.set_sub_color_label(label.into());
            push_sub_style(&win, &st, style);
        }
    });
}

fn wire_audio_options(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_adjust_audio_delay(move |delta_ms| {
        if let Some(win) = weak.upgrade() {
            let secs = {
                let mut v = vid.borrow_mut();
                v.audio_delay_secs += f64::from(delta_ms) / 1000.0;
                v.audio_delay_secs
            };
            win.set_audio_delay_ms((secs * 1000.0).round() as i32);
            send_or_warn(&win, &st, PlaybackCommand::SetAudioDelay(secs));
        }
    });
}

fn wire_visual_and_capture_options(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    video: &Rc<RefCell<VideoUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_adjust_visual(move |key, delta| {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let adj = {
            let mut v = vid.borrow_mut();
            match key.as_str() {
                "brightness" => v.adjustments.brightness += delta,
                "contrast" => v.adjustments.contrast += delta,
                "saturation" => v.adjustments.saturation += delta,
                "gamma" => v.adjustments.gamma += delta,
                _ => {}
            }
            v.adjustments = v.adjustments.clamped();
            v.adjustments
        };
        push_visual(&win, &st, adj);
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let vid = Rc::clone(video);
    ui.on_reset_visual(move || {
        if let Some(win) = weak.upgrade() {
            let adj = VideoAdjustments::default();
            vid.borrow_mut().adjustments = adj;
            push_visual(&win, &st, adj);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_screenshot_clicked(move |fmt| {
        if let Some(win) = weak.upgrade() {
            video_view::capture_screenshot(&win, &st, fmt.as_str());
        }
    });
}

fn send_or_warn(ui: &MainWindow, state: &Rc<RefCell<AppState>>, cmd: PlaybackCommand) {
    let res = state.borrow().playback.borrow_mut().send(cmd);
    if let Err(err) = res {
        video_view::notify_status(ui, state, err.to_string(), StatusTone::Warn);
    }
}

fn push_sub_style(ui: &MainWindow, state: &Rc<RefCell<AppState>>, style: SubtitleStyle) {
    let clamped = style.clamped();
    ui.set_sub_delay_ms((clamped.delay_secs * 1000.0).round() as i32);
    ui.set_sub_font_size(i32::try_from(clamped.font_size).unwrap_or(48));
    ui.set_sub_pos_percent(i32::from(clamped.pos_percent));
    send_or_warn(ui, state, PlaybackCommand::SetSubtitleStyle(clamped));
}

fn push_visual(ui: &MainWindow, state: &Rc<RefCell<AppState>>, adj: VideoAdjustments) {
    ui.set_brightness(adj.brightness);
    ui.set_contrast(adj.contrast);
    ui.set_saturation(adj.saturation);
    ui.set_gamma(adj.gamma);
    send_or_warn(ui, state, PlaybackCommand::SetVideoAdjustments(adj));
}

fn next_ab_loop(current: AbLoopState, pos: f64) -> (AbLoopState, PlaybackCommand) {
    match current {
        AbLoopState::Off => (
            AbLoopState::PointA(pos),
            PlaybackCommand::SetAbLoop {
                a: Some(pos),
                b: None,
            },
        ),
        AbLoopState::PointA(a) if pos > a + 0.5 => (
            AbLoopState::Active { a, b: pos },
            PlaybackCommand::SetAbLoop {
                a: Some(a),
                b: Some(pos),
            },
        ),
        AbLoopState::PointA(_) | AbLoopState::Active { .. } => (
            AbLoopState::Off,
            PlaybackCommand::SetAbLoop { a: None, b: None },
        ),
    }
}

#[must_use]
pub fn next_hwdec_mode(current: HwDecMode) -> HwDecMode {
    match current {
        HwDecMode::AutoSafe => HwDecMode::CopyBack,
        HwDecMode::CopyBack => HwDecMode::Off,
        HwDecMode::Off => HwDecMode::AutoSafe,
    }
}

#[must_use]
pub fn short_hwdec_label(mode: HwDecMode) -> &'static str {
    match mode {
        HwDecMode::AutoSafe => "Otomatis",
        HwDecMode::CopyBack => "Copy-back",
        HwDecMode::Off => "Nonaktif",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_hwdec_modes_and_ab_loop_state() {
        assert_eq!(next_hwdec_mode(HwDecMode::AutoSafe), HwDecMode::CopyBack);
        assert_eq!(next_hwdec_mode(HwDecMode::CopyBack), HwDecMode::Off);
        assert_eq!(next_hwdec_mode(HwDecMode::Off), HwDecMode::AutoSafe);
        assert_eq!(short_hwdec_label(HwDecMode::Off), "Nonaktif");

        let (s1, _) = next_ab_loop(AbLoopState::Off, 10.0);
        assert_eq!(s1, AbLoopState::PointA(10.0));
        let (s2, _) = next_ab_loop(s1, 25.0);
        assert_eq!(s2, AbLoopState::Active { a: 10.0, b: 25.0 });
        let (s3, _) = next_ab_loop(s2, 30.0);
        assert_eq!(s3, AbLoopState::Off);
        let (reset, _) = next_ab_loop(AbLoopState::PointA(10.0), 8.0);
        assert_eq!(reset, AbLoopState::Off);
    }
}
