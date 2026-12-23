//! Pembacaan properti `libmpv2`, daftar track, dan pemantau drop-rate untuk `PlaybackSnapshot`.

use std::time::Instant;

use libmpv2::Mpv;

use crate::domain::playback::{
    PlaybackSnapshot, PlaybackState, TrackInfo, TrackKind, is_high_drop_rate,
};

pub struct DropMonitor {
    last_sample_time: Instant,
    last_dropped: i64,
    high_drop_active: bool,
}

impl DropMonitor {
    pub fn new() -> Self {
        Self {
            last_sample_time: Instant::now(),
            last_dropped: 0,
            high_drop_active: false,
        }
    }

    pub fn reset(&mut self) {
        self.last_sample_time = Instant::now();
        self.last_dropped = 0;
        self.high_drop_active = false;
    }

    pub fn update(&mut self, current_dropped: i64, fps: f64, is_copy_back: bool) -> bool {
        let elapsed = self.last_sample_time.elapsed().as_secs_f64();
        if elapsed < 2.0 {
            return self.high_drop_active;
        }
        let delta = current_dropped.saturating_sub(self.last_dropped);
        self.last_sample_time = Instant::now();
        self.last_dropped = current_dropped;
        self.high_drop_active = is_copy_back && is_high_drop_rate(delta, elapsed, fps);
        self.high_drop_active
    }
}

pub fn refresh_snapshot(mpv: &Mpv, snap: &mut PlaybackSnapshot, drop_monitor: &mut DropMonitor) {
    let pos: f64 = mpv.get_property("time-pos").unwrap_or(0.0);
    let dur: f64 = mpv.get_property("duration").unwrap_or(0.0);
    let paused: bool = mpv.get_property("pause").unwrap_or(true);
    let eof: bool = mpv.get_property("eof-reached").unwrap_or(false);
    let core_idle: bool = mpv.get_property("core-idle").unwrap_or(true);
    let volume: f64 = mpv.get_property("volume").unwrap_or(f64::from(snap.volume));
    let muted: bool = mpv.get_property("mute").unwrap_or(snap.muted);
    let speed: f64 = mpv.get_property("speed").unwrap_or(snap.speed);
    let hwdec_current: String = mpv
        .get_property("hwdec-current")
        .unwrap_or_else(|_| "none".into());
    let video_codec: String = mpv.get_property("video-codec").unwrap_or_default();
    let width: i64 = mpv.get_property("width").unwrap_or(0);
    let height: i64 = mpv.get_property("height").unwrap_or(0);
    let fps: f64 = mpv.get_property("container-fps").unwrap_or(0.0);
    let dropped: i64 = mpv.get_property("frame-drop-count").unwrap_or(0);
    let title: String = mpv.get_property("media-title").unwrap_or_default();

    snap.position_secs = if pos.is_finite() && pos >= 0.0 {
        pos
    } else {
        0.0
    };
    snap.duration_secs = if dur.is_finite() && dur >= 0.0 {
        dur
    } else {
        0.0
    };
    snap.volume = volume.round().clamp(0.0, 100.0) as u8;
    snap.muted = muted;
    snap.speed = speed;
    snap.hwdec_current = hwdec_current;
    snap.video_codec = video_codec;
    snap.width = u32::try_from(width.max(0)).unwrap_or(0);
    snap.height = u32::try_from(height.max(0)).unwrap_or(0);
    snap.fps = if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        0.0
    };
    snap.dropped_frames = dropped.max(0);
    if !title.is_empty() {
        snap.media_title = title;
    }

    let is_copy_back = snap.hwdec_current.ends_with("-copy");
    snap.high_drop_warning = drop_monitor.update(snap.dropped_frames, snap.fps, is_copy_back);
    snap.tracks = read_tracks(mpv);

    if snap.path.is_some() {
        snap.state = if eof {
            PlaybackState::Ended
        } else if !paused && core_idle {
            PlaybackState::Buffering
        } else if paused {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        };
    }
}

fn read_tracks(mpv: &Mpv) -> Vec<TrackInfo> {
    let count: i64 = mpv.get_property("track-list/count").unwrap_or(0);
    let max_tracks = count.clamp(0, 64);
    let mut tracks = Vec::with_capacity(usize::try_from(max_tracks).unwrap_or(0));

    for idx in 0..max_tracks {
        let Ok(raw_type) = mpv.get_property::<String>(&format!("track-list/{idx}/type")) else {
            continue;
        };
        let kind = match raw_type.as_str() {
            "video" => TrackKind::Video,
            "audio" => TrackKind::Audio,
            "sub" => TrackKind::Subtitle,
            _ => continue,
        };
        let id: i64 = mpv
            .get_property(&format!("track-list/{idx}/id"))
            .unwrap_or(idx);
        let title: String = mpv
            .get_property(&format!("track-list/{idx}/title"))
            .unwrap_or_default();
        let language: String = mpv
            .get_property(&format!("track-list/{idx}/lang"))
            .unwrap_or_default();
        let is_external: bool = mpv
            .get_property(&format!("track-list/{idx}/external"))
            .unwrap_or(false);
        let is_selected: bool = mpv
            .get_property(&format!("track-list/{idx}/selected"))
            .unwrap_or(false);

        tracks.push(TrackInfo {
            id,
            kind,
            title,
            language,
            is_external,
            is_selected,
        });
    }
    tracks
}
