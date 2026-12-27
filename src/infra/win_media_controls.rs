//! Jembatan System Media Transport Controls (SMTC) Windows 10/11 & tombol media global via `souvlaki`.

use std::{
    collections::VecDeque,
    ffi::c_void,
    sync::{Arc, Mutex},
    time::Duration,
};

use slint::{
    ComponentHandle,
    winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    },
};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};

use crate::{
    domain::playback::{PlaybackSnapshot, PlaybackState},
    ui::MainWindow,
};

#[derive(Debug, Clone, PartialEq)]
struct LastSmtcState {
    title: String,
    artist: String,
    album: String,
    cover_url: String,
    is_playing: bool,
    is_paused: bool,
    duration_secs: i64,
    last_pos_secs: i64,
}

/// Pengelola sesi SMTC aktif dan antrean event tombol media dari Windows / keyboard.
pub struct WinMediaControls {
    controls: Option<MediaControls>,
    events: Arc<Mutex<VecDeque<MediaControlEvent>>>,
    enabled: bool,
    last_state: Option<LastSmtcState>,
}

impl WinMediaControls {
    /// Membuat integrasi SMTC terpasang pada HWND jendela utama Slint/winit.
    pub fn new(ui: &MainWindow, enabled: bool) -> Self {
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let mut mgr = Self {
            controls: None,
            events,
            enabled,
            last_state: None,
        };
        if enabled {
            mgr.ensure_attached(ui);
        }
        mgr
    }

    pub fn set_enabled(&mut self, ui: &MainWindow, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.last_state = None;
        if enabled {
            self.ensure_attached(ui);
        } else if let Some(mut ctrl) = self.controls.take() {
            let _ = ctrl.set_playback(MediaPlayback::Stopped);
            let _ = ctrl.detach();
        }
    }

    fn ensure_attached(&mut self, ui: &MainWindow) {
        if self.controls.is_some() {
            return;
        }
        let hwnd_ptr = extract_hwnd_ptr(ui);
        #[cfg(target_os = "windows")]
        if hwnd_ptr.is_none() {
            return;
        }
        let config = PlatformConfig {
            dbus_name: "io.mplay.MPlay",
            display_name: "MPlay",
            hwnd: hwnd_ptr,
        };
        match MediaControls::new(config) {
            Ok(mut controls) => {
                let queue = Arc::clone(&self.events);
                if let Err(err) = controls.attach(move |ev| {
                    if let Ok(mut guard) = queue.lock() {
                        guard.push_back(ev);
                    }
                }) {
                    tracing::warn!(error = %err, "gagal memasang listener tombol media SMTC");
                    return;
                }
                self.controls = Some(controls);
            }
            Err(err) => {
                tracing::warn!(error = %err, "gagal menginisialisasi Windows SMTC");
            }
        }
    }

    /// Mengambil seluruh event tombol media yang masuk sejak tick terakhir.
    pub fn drain_events(&self) -> Vec<MediaControlEvent> {
        let Ok(mut guard) = self.events.lock() else {
            return Vec::new();
        };
        guard.drain(..).collect()
    }

    /// Menyinkronkan judul media, artis, album, artwork, durasi, dan status ke flyout SMTC Windows.
    pub fn sync_playback(
        &mut self,
        ui: &MainWindow,
        snap: &PlaybackSnapshot,
        title_override: &str,
        artist_override: &str,
        album_override: &str,
    ) {
        if !self.enabled {
            return;
        }
        self.ensure_attached(ui);
        let Some(controls) = self.controls.as_mut() else {
            return;
        };

        let has_media = snap.path.is_some() && !matches!(snap.state, PlaybackState::Idle);
        if !has_media {
            if self.last_state.take().is_some() {
                let _ = controls.set_playback(MediaPlayback::Stopped);
            }
            return;
        }

        let next = build_next_smtc_state(snap, title_override, artist_override, album_override);
        let metadata_changed = self.last_state.as_ref().is_none_or(|prev| {
            prev.title != next.title
                || prev.artist != next.artist
                || prev.album != next.album
                || prev.cover_url != next.cover_url
                || prev.duration_secs != next.duration_secs
        });
        if metadata_changed {
            push_smtc_metadata(controls, &next);
        }

        let playback_changed = self.last_state.as_ref().is_none_or(|prev| {
            prev.is_playing != next.is_playing
                || prev.is_paused != next.is_paused
                || (next.last_pos_secs - prev.last_pos_secs).abs() >= 3
        });
        if playback_changed || metadata_changed {
            push_smtc_playback(controls, &next);
            self.last_state = Some(next);
        }
    }
}

fn build_next_smtc_state(
    snap: &PlaybackSnapshot,
    title_override: &str,
    artist_override: &str,
    album_override: &str,
) -> LastSmtcState {
    let title = if !title_override.trim().is_empty() {
        title_override.trim()
    } else if !snap.media_title.trim().is_empty() {
        snap.media_title.trim()
    } else {
        "MPlay"
    };
    let artist = if !artist_override.trim().is_empty() {
        artist_override.trim()
    } else {
        "MPlay"
    };
    let album = album_override.trim();
    let cover_url = snap
        .path
        .as_deref()
        .and_then(find_nearby_cover_url)
        .unwrap_or_default();

    LastSmtcState {
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        cover_url,
        is_playing: matches!(snap.state, PlaybackState::Playing),
        is_paused: matches!(snap.state, PlaybackState::Paused | PlaybackState::Ended),
        duration_secs: snap.duration_secs.max(0.0).round() as i64,
        last_pos_secs: snap.position_secs.max(0.0).round() as i64,
    }
}

fn push_smtc_metadata(controls: &mut MediaControls, next: &LastSmtcState) {
    let duration = (next.duration_secs > 0).then(|| Duration::from_secs(next.duration_secs as u64));
    let _ = controls.set_metadata(MediaMetadata {
        title: Some(next.title.as_str()),
        album: (!next.album.is_empty()).then_some(next.album.as_str()),
        artist: Some(next.artist.as_str()),
        cover_url: (!next.cover_url.is_empty()).then_some(next.cover_url.as_str()),
        duration,
    });
}

fn push_smtc_playback(controls: &mut MediaControls, next: &LastSmtcState) {
    let pos = Some(MediaPosition(Duration::from_secs(
        next.last_pos_secs.max(0) as u64,
    )));
    let pb = if next.is_playing {
        MediaPlayback::Playing { progress: pos }
    } else if next.is_paused {
        MediaPlayback::Paused { progress: pos }
    } else {
        MediaPlayback::Stopped
    };
    let _ = controls.set_playback(pb);
}

fn find_nearby_cover_url(media_path: &std::path::Path) -> Option<String> {
    let dir = media_path.parent()?;
    for name in [
        "cover.jpg",
        "cover.png",
        "folder.jpg",
        "front.jpg",
        "album.jpg",
    ] {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(format!("file://{}", candidate.display()));
        }
    }
    None
}

fn extract_hwnd_ptr(ui: &MainWindow) -> Option<*mut c_void> {
    let mut ptr = None;
    ui.window().with_winit_window(|w| {
        if let Ok(handle) = w.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            ptr = Some(win32.hwnd.get() as *mut c_void);
        }
    });
    ptr
}
