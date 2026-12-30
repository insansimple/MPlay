//! Kontroler engine preview independen (`subtitle_player`), probe FFprobe, waveform, & thumbnail (Plan 18.a).

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};

use crate::{
    domain::{
        convert::probe::StreamCodecKind,
        media_kind::{MediaKind, classify_path},
        playback::{PlaybackCommand, PlaybackEngine, PlaybackState, format_time_hms},
        subtitle::{
            timeline::{effective_timeline_duration_ms, ms_to_px},
            waveform::{WaveformPeaks, render_waveform_rgba},
        },
    },
    infra::{
        ffmpeg::{locate_ffmpeg_paths, probe::probe_media},
        waveform::{extract_video_thumbnail_rgba, extract_waveform_peaks},
    },
    ui::{MainWindow, StatusTone, Theme, VideoViewState},
};

use super::{AppState, shell, subtitle_view::SubtitleUiState};

const WAVEFORM_TARGET_BUCKETS: usize = 1_800;
const WAVEFORM_IMG_WIDTH: u32 = 1_200;
const WAVEFORM_IMG_HEIGHT: u32 = 56;

#[derive(Debug, Clone)]
pub enum PreviewUpdate {
    Metadata {
        path: PathBuf,
        duration_ms: u64,
        summary: String,
        is_audio_only: bool,
        audio_tracks: Vec<(u32, String)>,
    },
    Thumbnail {
        path: PathBuf,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Waveform {
        path: PathBuf,
        peaks: Option<WaveformPeaks>,
    },
}

pub fn open_source_media(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    path: PathBuf,
) {
    let is_audio = matches!(classify_path(&path), MediaKind::Audio);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    {
        let mut s = sref.borrow_mut();
        s.preview_cancel.store(true, Ordering::SeqCst);
        s.preview_cancel = Arc::new(AtomicBool::new(false));
        s.input_media_path = Some(path.clone());
        s.media_duration_ms = 0;
        s.waveform_cache = None;
        s.last_waveform_dark = None;
        s.selected_audio_track = None;
        s.audio_track_indices.clear();
        s.audio_tracks_model.set_vec(Vec::new());
    }

    load_into_preview_engine(st, &path, is_audio);

    let mut d = win.get_auto_subtitle();
    d.has_media = true;
    d.input_name = name.clone().into();
    d.input_meta = crate::domain::i18n::tr("Memeriksa media...", "Inspecting media...").into();
    d.source_is_audio = is_audio;
    d.has_thumbnail = false;
    d.has_waveform = false;
    d.waveform_status = crate::domain::i18n::tr(
        "Mengekstrak waveform audio...",
        "Extracting audio waveform...",
    )
    .into();
    d.preview_surface_active = !is_audio;
    d.audio_track_label = "".into();
    d.error_detail = "".into();
    if d.view_state == VideoViewState::Failed {
        d.view_state = VideoViewState::Empty;
    }
    win.set_auto_subtitle(d);
    win.set_sub_preview_surface_active(!is_audio);
    shell::set_status(
        win,
        &format!(
            "{}: {name}",
            crate::domain::i18n::tr("Sumber subtitle", "Subtitle source")
        ),
        StatusTone::Ok,
    );

    spawn_probe_and_waveform(sref, path, is_audio);
}

pub fn clear_workspace(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let _ = st
        .borrow()
        .subtitle_player
        .borrow_mut()
        .send(PlaybackCommand::Stop);
    {
        let mut s = sref.borrow_mut();
        s.preview_cancel.store(true, Ordering::SeqCst);
        s.input_media_path = None;
        s.subtitle_path = None;
        s.cues.clear();
        s.undo_stack.clear();
        s.waveform_cache = None;
        s.media_duration_ms = 0;
        s.zoom_multiplier = 1.0;
        s.selected_audio_track = None;
        s.audio_track_indices.clear();
        s.audio_tracks_model.set_vec(Vec::new());
        s.dirty = false;
    }
    win.set_sub_preview_surface_active(false);
    let mut d = win.get_auto_subtitle();
    d.has_media = false;
    d.input_name = "".into();
    d.input_meta = "".into();
    d.has_thumbnail = false;
    d.source_is_audio = false;
    d.preview_surface_active = false;
    d.audio_track_label = "".into();
    d.active_cue_text = "".into();
    d.selected_cue_index = -1;
    d.has_waveform = false;
    d.waveform_status = "".into();
    d.preview_playing = false;
    d.preview_progress = 0.0;
    d.preview_current_time = "00:00".into();
    d.preview_duration_time = "00:00".into();
    d.error_detail = "".into();
    d.view_state = VideoViewState::Empty;
    win.set_auto_subtitle(d);
    super::subtitle_timeline::sync_timeline_view(win, sref);
    shell::set_status(
        win,
        "Workspace Auto Subtitle dibersihkan",
        StatusTone::Neutral,
    );
}

fn load_into_preview_engine(st: &Rc<RefCell<AppState>>, path: &Path, is_audio: bool) {
    let binding = st.borrow();
    let mut ctrl = binding.subtitle_player.borrow_mut();
    let kind = if is_audio {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };
    if ctrl.engine.is_available() {
        let _ = ctrl.load_media(path.to_path_buf(), kind, 0.0);
        let _ = ctrl.send(PlaybackCommand::SetPaused(true));
    } else if let Ok(mut pending) = binding.pending_sub_media.try_borrow_mut() {
        *pending = Some(path.to_path_buf());
    }
}

pub fn reload_waveform_for_track(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    track_idx: Option<u32>,
) {
    let (path, cancel, slot) = {
        let mut s = sref.borrow_mut();
        let Some(p) = s.input_media_path.clone() else {
            return;
        };
        s.preview_cancel.store(true, Ordering::SeqCst);
        s.preview_cancel = Arc::new(AtomicBool::new(false));
        s.selected_audio_track = track_idx;
        s.waveform_cache = None;
        (
            p,
            Arc::clone(&s.preview_cancel),
            Arc::clone(&s.pending_preview_updates),
        )
    };
    let mut d = win.get_auto_subtitle();
    d.has_waveform = false;
    d.waveform_status = crate::domain::i18n::tr(
        "Mengekstrak waveform track dipilih...",
        "Extracting selected track waveform...",
    )
    .into();
    win.set_auto_subtitle(d);

    thread::spawn(move || {
        if let Ok(peaks) =
            extract_waveform_peaks(&path, track_idx, WAVEFORM_TARGET_BUCKETS, cancel, None)
            && let Ok(mut g) = slot.lock()
        {
            g.push(PreviewUpdate::Waveform { path, peaks });
        }
    });
}

fn spawn_probe_and_waveform(sref: &Rc<RefCell<SubtitleUiState>>, path: PathBuf, is_audio: bool) {
    let (cancel, slot) = {
        let s = sref.borrow();
        (
            Arc::clone(&s.preview_cancel),
            Arc::clone(&s.pending_preview_updates),
        )
    };
    thread::spawn(move || {
        let Ok(paths) = locate_ffmpeg_paths(None) else {
            return;
        };
        probe_and_send_metadata(&paths.ffprobe, &path, is_audio, &cancel, &slot);
        if !is_audio
            && let Ok(Some((w, h, rgba))) =
                extract_video_thumbnail_rgba(&path, 160, Arc::clone(&cancel), None)
            && let Ok(mut g) = slot.lock()
        {
            g.push(PreviewUpdate::Thumbnail {
                path: path.clone(),
                width: w,
                height: h,
                rgba,
            });
        }
        if let Ok(peaks) =
            extract_waveform_peaks(&path, None, WAVEFORM_TARGET_BUCKETS, cancel, None)
            && let Ok(mut g) = slot.lock()
        {
            g.push(PreviewUpdate::Waveform { path, peaks });
        }
    });
}

fn probe_and_send_metadata(
    ffprobe: &std::path::Path,
    path: &std::path::Path,
    is_audio: bool,
    cancel: &AtomicBool,
    slot: &Arc<Mutex<Vec<PreviewUpdate>>>,
) {
    let Ok(info) = probe_media(ffprobe, path, None) else {
        return;
    };
    if cancel.load(Ordering::SeqCst) {
        return;
    }
    let duration_ms = info
        .duration_secs
        .map(|s| (s.max(0.0) * 1000.0).round() as u64)
        .unwrap_or(0);
    let dur_txt = format_time_hms(duration_ms as f64 / 1000.0);
    let summary = if let Some((w, h)) = info.primary_resolution() {
        format!("{dur_txt}  {w}x{h}")
    } else if let Some(a) = info
        .streams
        .iter()
        .find(|s| s.kind == StreamCodecKind::Audio)
    {
        format!("{dur_txt}  {}", a.codec_name.to_uppercase())
    } else {
        dur_txt
    };
    let audio_tracks: Vec<(u32, String)> = info
        .streams
        .iter()
        .filter(|s| s.kind == StreamCodecKind::Audio)
        .enumerate()
        .map(|(i, s)| {
            let lang = s.language.as_deref().unwrap_or("und");
            (
                i as u32,
                format!("Track {} ({lang}, {})", i + 1, s.codec_name),
            )
        })
        .collect();
    let has_video = info
        .streams
        .iter()
        .any(|s| s.kind == StreamCodecKind::Video);
    if let Ok(mut g) = slot.lock() {
        g.push(PreviewUpdate::Metadata {
            path: path.to_path_buf(),
            duration_ms,
            summary,
            is_audio_only: is_audio || !has_video,
            audio_tracks,
        });
    }
}

pub fn drain_and_sync_preview(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let updates: Vec<PreviewUpdate> = sref
        .borrow()
        .pending_preview_updates
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    for u in updates {
        apply_preview_update(win, sref, u);
    }
    sync_playback_and_playhead(win, st, sref);
}

fn apply_preview_update(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, u: PreviewUpdate) {
    let active_path = sref.borrow().input_media_path.clone();
    match u {
        PreviewUpdate::Metadata {
            path,
            duration_ms,
            summary,
            is_audio_only,
            audio_tracks,
        } if active_path.as_ref() == Some(&path) => {
            {
                let mut s = sref.borrow_mut();
                s.media_duration_ms = duration_ms;
                let opts: Vec<SharedString> = audio_tracks
                    .iter()
                    .map(|(_, l)| SharedString::from(l.as_str()))
                    .collect();
                s.audio_tracks_model.set_vec(opts);
                s.audio_track_indices = audio_tracks.iter().map(|(idx, _)| Some(*idx)).collect();
            }
            let mut d = win.get_auto_subtitle();
            d.input_meta = summary.into();
            d.source_is_audio = is_audio_only;
            d.preview_surface_active = !is_audio_only;
            if let Some((_, first_lbl)) = audio_tracks.first() {
                d.audio_track_label = first_lbl.as_str().into();
            }
            win.set_auto_subtitle(d);
            win.set_sub_preview_surface_active(!is_audio_only);
            super::subtitle_timeline::sync_timeline_view(win, sref);
        }
        PreviewUpdate::Thumbnail {
            path,
            width,
            height,
            rgba,
        } if active_path.as_ref() == Some(&path) && width > 0 && height > 0 => {
            let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, width, height);
            let mut d = win.get_auto_subtitle();
            d.thumbnail_image = Image::from_rgba8(buf);
            d.has_thumbnail = true;
            win.set_auto_subtitle(d);
        }
        PreviewUpdate::Waveform { path, peaks } if active_path.as_ref() == Some(&path) => {
            let dark = win.global::<Theme>().get_dark();
            let mut d = win.get_auto_subtitle();
            match peaks {
                Some(p) => {
                    d.waveform_image = render_waveform_image(&p, dark);
                    d.has_waveform = true;
                    d.waveform_status = "".into();
                    let mut s = sref.borrow_mut();
                    s.waveform_cache = Some(p);
                    s.last_waveform_dark = Some(dark);
                }
                None => {
                    d.has_waveform = false;
                    d.waveform_status =
                        crate::domain::i18n::tr("Tanpa track audio", "No audio track").into();
                }
            }
            win.set_auto_subtitle(d);
        }
        _ => {}
    }
}

fn render_waveform_image(peaks: &WaveformPeaks, dark: bool) -> Image {
    let bar = if dark {
        [120, 143, 240, 220]
    } else {
        [100, 125, 232, 215]
    };
    let mid = if dark {
        [45, 56, 80, 255]
    } else {
        [227, 232, 240, 255]
    };
    let rgba = render_waveform_rgba(peaks, WAVEFORM_IMG_WIDTH, WAVEFORM_IMG_HEIGHT, bar, mid);
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &rgba,
        WAVEFORM_IMG_WIDTH,
        WAVEFORM_IMG_HEIGHT,
    ))
}

fn sync_playback_and_playhead(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let snap = {
        let binding = st.borrow();
        let mut ctrl = binding.subtitle_player.borrow_mut();
        ctrl.engine.refresh();
        ctrl.engine.snapshot()
    };

    let dark = win.global::<Theme>().get_dark();
    let theme_refresh = {
        let mut s = sref.borrow_mut();
        if snap.duration_secs > 0.0 && s.media_duration_ms == 0 {
            s.media_duration_ms = (snap.duration_secs * 1000.0).round() as u64;
        }
        if s.last_waveform_dark != Some(dark) && s.waveform_cache.is_some() {
            s.last_waveform_dark = Some(dark);
            s.waveform_cache.clone()
        } else {
            None
        }
    };

    let s = sref.borrow();
    let total_ms = effective_timeline_duration_ms(s.media_duration_ms, &s.cues);
    let dur_secs = total_ms as f64 / 1000.0;
    let manual_ms = s
        .last_manual_seek
        .filter(|(at, _)| at.elapsed().as_millis() < 220)
        .map(|(_, ms)| ms);
    let pos_secs = manual_ms.map_or_else(
        || {
            snap.position_secs
                .clamp(0.0, dur_secs.max(snap.position_secs))
        },
        |ms| ms as f64 / 1000.0,
    );
    let pos_ms = manual_ms.unwrap_or_else(|| (pos_secs * 1000.0).round() as u64);
    let pps = super::subtitle_timeline::compute_px_per_sec(win, &s, total_ms);

    let mut d = win.get_auto_subtitle();
    if let Some(p) = theme_refresh {
        d.waveform_image = render_waveform_image(&p, dark);
    }
    d.preview_playing = matches!(snap.state, PlaybackState::Playing);
    d.preview_muted = snap.muted;
    d.preview_volume = i32::from(snap.volume);
    d.preview_progress = if total_ms > 0 {
        (pos_ms as f32 / total_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    d.playhead_px = ms_to_px(pos_ms, pps);
    d.preview_current_time = format_time_hms(pos_secs).into();
    d.preview_duration_time = format_time_hms(dur_secs).into();

    if let Some((i, cue)) = s
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| pos_ms >= c.start_ms && pos_ms <= c.end_ms)
    {
        d.selected_cue_index = i32::try_from(i).unwrap_or(-1);
        d.active_cue_text = cue.text.clone().into();
    } else if matches!(snap.state, PlaybackState::Playing) {
        d.active_cue_text = "".into();
    }
    win.set_auto_subtitle(d);
}
