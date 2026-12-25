//! Model state, perintah, validasi, galat, dan trait engine playback murni (tanpa Slint/libmpv).

use std::path::PathBuf;

use thiserror::Error;

pub const MIN_SPEED: f64 = 0.25;
pub const MAX_SPEED: f64 = 4.0;
pub const DEFAULT_SPEED: f64 = 1.0;
pub const MIN_ADJUST: i32 = -100;
pub const MAX_ADJUST: i32 = 100;
pub const RESUME_MIN_DURATION_SECS: f64 = 30.0;
pub const RESUME_SAVE_INTERVAL_SECS: f64 = 8.0;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PlaybackError {
    #[error("berkas media tidak ditemukan: {0}")]
    FileNotFound(String),
    #[error("format media tidak didukung: {0}")]
    UnsupportedFormat(String),
    #[error("decoder gagal memproses media: {0}")]
    DecoderFailed(String),
    #[error("galat aliran streaming: {0}")]
    StreamError(String),
    #[error("gagal menginisialisasi engine pemutar: {0}")]
    EngineInit(String),
    #[error("perintah pemutar gagal: {0}")]
    CommandFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    Idle,
    Loading,
    Playing,
    Paused,
    Buffering,
    Ended,
    Failed(PlaybackError),
}

impl PlaybackState {
    #[must_use]
    pub const fn label_id(&self) -> &'static str {
        match self {
            Self::Idle => "Siap",
            Self::Loading => "Memuat",
            Self::Playing => "Memutar",
            Self::Paused => "Dijeda",
            Self::Buffering => "Buffering",
            Self::Ended => "Selesai",
            Self::Failed(_) => "Gagal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HwDecMode {
    Off,
    #[default]
    AutoSafe,
    CopyBack,
}

impl HwDecMode {
    #[must_use]
    pub const fn as_mpv_value(self) -> &'static str {
        match self {
            Self::Off => "no",
            Self::AutoSafe => "auto-safe",
            Self::CopyBack => "auto-copy",
        }
    }

    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Off => "Nonaktif (Software)",
            Self::AutoSafe => "Otomatis",
            Self::CopyBack => "Copy-back",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    Single,
    Playlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub id: i64,
    pub kind: TrackKind,
    pub title: String,
    pub language: String,
    pub is_external: bool,
    pub is_selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AbRepeat {
    pub start_secs: f64,
    pub end_secs: f64,
}

impl AbRepeat {
    pub fn new(start_secs: f64, end_secs: f64, duration_secs: f64) -> Result<Self, PlaybackError> {
        let a = clamp_seek_secs(start_secs, duration_secs);
        let b = clamp_seek_secs(end_secs, duration_secs);
        if b <= a {
            return Err(PlaybackError::CommandFailed(
                "titik akhir A-B repeat harus lebih besar dari titik awal".into(),
            ));
        }
        Ok(Self {
            start_secs: a,
            end_secs: b,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VideoAdjustments {
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
}

impl VideoAdjustments {
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            brightness: self.brightness.clamp(MIN_ADJUST, MAX_ADJUST),
            contrast: self.contrast.clamp(MIN_ADJUST, MAX_ADJUST),
            saturation: self.saturation.clamp(MIN_ADJUST, MAX_ADJUST),
            gamma: self.gamma.clamp(MIN_ADJUST, MAX_ADJUST),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleStyle {
    pub delay_secs: f64,
    pub font_size: u32,
    pub color_hex: String,
    pub pos_percent: u8,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            delay_secs: 0.0,
            font_size: 48,
            color_hex: "#FFFFFF".into(),
            pos_percent: 95,
        }
    }
}

impl SubtitleStyle {
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.font_size = self.font_size.clamp(12, 120);
        self.pos_percent = self.pos_percent.clamp(10, 100);
        self
    }
}

#[derive(Debug, Clone)]
pub struct PlaybackSnapshot {
    pub state: PlaybackState,
    pub path: Option<PathBuf>,
    pub media_title: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub volume: u8,
    pub muted: bool,
    pub speed: f64,
    pub hwdec_mode: HwDecMode,
    pub hwdec_current: String,
    pub video_codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub dropped_frames: i64,
    pub high_drop_warning: bool,
    pub tracks: Vec<TrackInfo>,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            state: PlaybackState::Idle,
            path: None,
            media_title: String::new(),
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 80,
            muted: false,
            speed: DEFAULT_SPEED,
            hwdec_mode: HwDecMode::AutoSafe,
            hwdec_current: "none".into(),
            video_codec: String::new(),
            width: 0,
            height: 0,
            fps: 0.0,
            dropped_frames: 0,
            high_drop_warning: false,
            tracks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum PlaybackCommand {
    Load {
        path: PathBuf,
        start_secs: f64,
    },
    OpenYoutubeStream {
        url: String,
        title: String,
        ytdl_format: String,
        ytdl_path: Option<PathBuf>,
    },
    TogglePause,
    SetPaused(bool),
    Stop,
    SeekAbsolute(f64),
    SeekRelative(f64),
    SetVolume(u8),
    SetMuted(bool),
    SetSpeed(f64),
    SetHwDec(HwDecMode),
    SelectTrack {
        kind: TrackKind,
        id: Option<i64>,
    },
    AddSubtitle(PathBuf),
    SetVideoAdjustments(VideoAdjustments),
    SetSubtitleStyle(SubtitleStyle),
    SetAudioDelay(f64),
    SetRotation(i32),
    SetAspectRatio(String),
    SetLoopFile(bool),
    SetAbLoop {
        a: Option<f64>,
        b: Option<f64>,
    },
    SetAudioFilter(String),
    Screenshot(PathBuf),
}

pub trait PlaybackEngine {
    fn send(&mut self, command: PlaybackCommand) -> Result<(), PlaybackError>;
    fn snapshot(&self) -> PlaybackSnapshot;
    fn is_available(&self) -> bool;
}

#[must_use]
pub fn clamp_speed(speed: f64) -> f64 {
    if !speed.is_finite() {
        return DEFAULT_SPEED;
    }
    speed.clamp(MIN_SPEED, MAX_SPEED)
}

#[must_use]
pub fn clamp_seek_secs(target_secs: f64, duration_secs: f64) -> f64 {
    if !target_secs.is_finite() || target_secs <= 0.0 {
        return 0.0;
    }
    if duration_secs.is_finite() && duration_secs > 0.0 {
        target_secs.min(duration_secs)
    } else {
        target_secs
    }
}

#[must_use]
pub fn format_time_hms(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds.floor() as u64
    } else {
        0
    };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

#[must_use]
pub fn format_speed(speed: f64) -> String {
    let s = clamp_speed(speed);
    if (s * 10.0).fract().abs() < 1e-6 {
        format!("{s:.1}x")
    } else {
        format!("{s:.2}x")
    }
}

/// Menghitung rasio margin `(left, top, right, bottom)` pada rentang `0.0..=0.45`
/// agar video dan subtitle tetap di dalam area viewport yang tidak tertutup chrome UI.
#[must_use]
pub fn compute_viewport_margins(
    win_w: f64,
    win_h: f64,
    vp_x: f64,
    vp_y: f64,
    vp_w: f64,
    vp_h: f64,
) -> (f64, f64, f64, f64) {
    compute_viewport_margins_bounded(win_w, win_h, vp_x, vp_y, vp_w, vp_h, 0.45)
}

/// Menghitung rasio margin viewport dengan batas maksimum yang dapat dikonfigurasi
/// (mis. hingga `0.85` untuk panel studio bertingkat seperti Subtitle Studio).
#[must_use]
pub fn compute_viewport_margins_bounded(
    win_w: f64,
    win_h: f64,
    vp_x: f64,
    vp_y: f64,
    vp_w: f64,
    vp_h: f64,
    max_ratio: f64,
) -> (f64, f64, f64, f64) {
    if win_w <= 1.0 || win_h <= 1.0 || vp_w <= 1.0 || vp_h <= 1.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let cap = max_ratio.clamp(0.1, 0.9);
    let left = (vp_x / win_w).clamp(0.0, cap);
    let top = (vp_y / win_h).clamp(0.0, cap);
    let right = ((win_w - (vp_x + vp_w)) / win_w).clamp(0.0, cap);
    let bottom = ((win_h - (vp_y + vp_h)) / win_h).clamp(0.0, cap);
    (left, top, right, bottom)
}

/// Deteksi drop-rate copy-back tinggi di iGPU (temuan spike Plan 03: > 15% fps selama >= 2 detik).
#[must_use]
pub fn is_high_drop_rate(dropped_delta: i64, elapsed_secs: f64, fps: f64) -> bool {
    if dropped_delta <= 0 || elapsed_secs < 2.0 || fps <= 1.0 {
        return false;
    }
    let expected = elapsed_secs * fps;
    (dropped_delta as f64) / expected >= 0.15
}

#[must_use]
pub fn should_save_resume(path: &Option<PathBuf>, position_secs: f64, duration_secs: f64) -> bool {
    path.is_some()
        && duration_secs >= RESUME_MIN_DURATION_SECS
        && position_secs >= 2.0
        && position_secs < (duration_secs - 5.0)
}

#[must_use]
pub fn next_rotation_deg(current_deg: i32) -> i32 {
    match current_deg.rem_euclid(360) {
        0 => 90,
        90 => 180,
        180 => 270,
        _ => 0,
    }
}

#[must_use]
pub fn seek_preview_time(ratio: f64, duration_secs: f64) -> String {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return "00:00:00".into();
    }
    let clamped = ratio.clamp(0.0, 1.0);
    format_time_hms(clamped * duration_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_speed_seek_and_adjustments() {
        assert_eq!(clamp_speed(0.1), MIN_SPEED);
        assert_eq!(clamp_speed(9.0), MAX_SPEED);
        assert_eq!(clamp_speed(f64::NAN), DEFAULT_SPEED);
        assert_eq!(clamp_seek_secs(-5.0, 120.0), 0.0);
        assert_eq!(clamp_seek_secs(200.0, 120.0), 120.0);
        assert_eq!(clamp_seek_secs(30.0, 0.0), 30.0);

        let adj = VideoAdjustments {
            brightness: -200,
            contrast: 150,
            saturation: 25,
            gamma: 0,
        }
        .clamped();
        assert_eq!(adj.brightness, MIN_ADJUST);
        assert_eq!(adj.contrast, MAX_ADJUST);
        assert_eq!(adj.saturation, 25);
    }

    #[test]
    fn validates_ab_repeat_and_formats_time() {
        assert!(AbRepeat::new(10.0, 10.0, 100.0).is_err());
        assert!(AbRepeat::new(20.0, 5.0, 100.0).is_err());
        let valid = AbRepeat::new(-2.0, 150.0, 100.0).unwrap();
        assert_eq!(valid.start_secs, 0.0);
        assert_eq!(valid.end_secs, 100.0);

        assert_eq!(format_time_hms(-1.0), "00:00:00");
        assert_eq!(format_time_hms(0.0), "00:00:00");
        assert_eq!(format_time_hms(125.9), "00:02:05");
        assert_eq!(format_time_hms(3_723.0), "01:02:03");
        assert_eq!(format_speed(1.0), "1.0x");
        assert_eq!(format_speed(1.25), "1.25x");
        assert_eq!(format_speed(1.5), "1.5x");
        assert_eq!(format_speed(0.25), "0.25x");
        assert_eq!(format_speed(9.0), "4.0x");
    }

    #[test]
    fn computes_viewport_margins_safely() {
        let (l, t, r, b) = compute_viewport_margins(1000.0, 500.0, 50.0, 45.0, 950.0, 390.0);
        assert!((l - 0.05).abs() < 1e-6);
        assert!((t - 0.09).abs() < 1e-6);
        assert!((r - 0.0).abs() < 1e-6);
        assert!((b - 0.13).abs() < 1e-6);

        assert_eq!(
            compute_viewport_margins(0.0, 500.0, 0.0, 0.0, 0.0, 0.0),
            (0.0, 0.0, 0.0, 0.0)
        );
        let (bl, bt, br, bb) =
            compute_viewport_margins_bounded(1000.0, 600.0, 500.0, 60.0, 480.0, 210.0, 0.85);
        assert!((bl - 0.50).abs() < 1e-6);
        assert!((bt - 0.10).abs() < 1e-6);
        assert!((br - 0.02).abs() < 1e-6);
        assert!((bb - 0.55).abs() < 1e-6);
    }

    #[test]
    fn cycles_rotation_and_formats_seek_preview() {
        assert_eq!(next_rotation_deg(0), 90);
        assert_eq!(next_rotation_deg(90), 180);
        assert_eq!(next_rotation_deg(180), 270);
        assert_eq!(next_rotation_deg(270), 0);
        assert_eq!(seek_preview_time(0.5, 120.0), "00:01:00");
        assert_eq!(seek_preview_time(-0.2, 120.0), "00:00:00");
        assert_eq!(seek_preview_time(1.5, 120.0), "00:02:00");
        assert_eq!(seek_preview_time(0.5, 0.0), "00:00:00");
    }

    #[test]
    fn detects_high_drop_rate_and_resume_eligibility() {
        assert!(is_high_drop_rate(50, 2.0, 60.0));
        assert!(!is_high_drop_rate(2, 2.0, 60.0));
        assert!(!is_high_drop_rate(20, 0.5, 60.0));

        let p = Some(PathBuf::from("film.mkv"));
        assert!(should_save_resume(&p, 60.0, 3_600.0));
        assert!(!should_save_resume(&p, 1.0, 3_600.0));
        assert!(!should_save_resume(&p, 3_598.0, 3_600.0));
        assert!(!should_save_resume(&p, 10.0, 20.0));
        assert!(!should_save_resume(&None, 60.0, 3_600.0));
    }
}
