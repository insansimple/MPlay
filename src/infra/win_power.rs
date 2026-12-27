//! Penjaga agar layar Windows tidak mati atau masuk mode sleep saat video diputar aktif.

use keepawake::{Builder, KeepAwake};

/// Guard RAII yang otomatis melepaskan lock `SetThreadExecutionState` saat di-drop.
#[derive(Default)]
pub struct WinPowerGuard {
    guard: Option<KeepAwake>,
}

impl WinPowerGuard {
    /// Menyesuaikan status penahan sleep layar sesuai preferensi & status playback video aktif.
    pub fn sync_video_playback(&mut self, allow_inhibit: bool, video_actively_playing: bool) {
        let should_hold = allow_inhibit && video_actively_playing;
        if should_hold && self.guard.is_none() {
            match Builder::default()
                .display(true)
                .idle(true)
                .reason("Pemutaran video MPlay aktif")
                .app_name("MPlay")
                .app_reverse_domain("io.mplay.MPlay")
                .create()
            {
                Ok(g) => self.guard = Some(g),
                Err(err) => tracing::warn!(error = %err, "gagal mengaktifkan penahan layar tidur"),
            }
        } else if !should_hold && self.guard.is_some() {
            self.guard = None;
        }
    }
}
