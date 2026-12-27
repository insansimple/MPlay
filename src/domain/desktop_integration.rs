//! Kontrak domain murni untuk integrasi Windows Desktop (Plan 25):
//! pengaturan integrasi, parser argumen CLI, dan agregasi progres Taskbar.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{downloader::BridgeRequest, storage::ActivePageKind};

/// Preferensi integrasi desktop Windows yang disimpan di `app_settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopIntegrationSettings {
    pub single_instance: bool,
    pub minimize_to_tray: bool,
    pub enable_smtc: bool,
    pub show_taskbar_progress: bool,
    pub prevent_display_sleep_on_video: bool,
    pub notify_on_job_complete: bool,
    pub explorer_context_menu: bool,
}

impl Default for DesktopIntegrationSettings {
    fn default() -> Self {
        Self {
            single_instance: true,
            minimize_to_tray: false,
            enable_smtc: true,
            show_taskbar_progress: true,
            prevent_display_sleep_on_video: true,
            notify_on_job_complete: true,
            explorer_context_menu: false,
        }
    }
}

/// Permintaan peluncuran dari CLI / Windows Explorer / Jump List yang dapat diteruskan ke instance aktif.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub files: Vec<PathBuf>,
    pub enqueue: bool,
    pub initial_tab: Option<ActivePageKind>,
    #[serde(default)]
    pub bridge_payload: Option<BridgeRequest>,
}

impl LaunchRequest {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && !self.enqueue
            && self.initial_tab.is_none()
            && self.bridge_payload.is_none()
    }
}

/// Mem-parse argumen CLI (termasuk `argv[0]` yang diabaikan) menjadi `LaunchRequest`.
#[must_use]
pub fn parse_launch_args<I, S>(args: I) -> LaunchRequest
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut req = LaunchRequest::default();
    let mut iter = args.into_iter();
    // Lewati path executable (argv[0]).
    let _ = iter.next();
    let mut after_double_dash = false;

    while let Some(raw) = iter.next() {
        let arg = raw.as_ref().trim();
        if arg.is_empty() {
            continue;
        }
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if arg == "--enqueue" || arg == "-e" {
                req.enqueue = true;
                continue;
            }
            if let Some(tab_val) = arg.strip_prefix("--tab=") {
                req.initial_tab = parse_tab_flag(tab_val);
                continue;
            }
            if arg == "--tab" {
                if let Some(next) = iter.next() {
                    req.initial_tab = parse_tab_flag(next.as_ref());
                }
                continue;
            }
            if arg == "--open" || arg == "-o" {
                continue;
            }
        }
        let cleaned = strip_matching_quotes(arg);
        if !cleaned.is_empty() {
            req.files.push(PathBuf::from(cleaned));
        }
    }
    req
}

#[must_use]
pub fn parse_tab_flag(raw: &str) -> Option<ActivePageKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "now-playing" | "player" | "video" => Some(ActivePageKind::NowPlaying),
        "library" | "pustaka" => Some(ActivePageKind::Library),
        "image" | "gambar" => Some(ActivePageKind::ImageViewer),
        "radio" | "tv" | "radio-tv" => Some(ActivePageKind::RadioTv),
        "youtube" | "yt" => Some(ActivePageKind::Youtube),
        "downloader" | "download" | "unduhan" => Some(ActivePageKind::Downloader),
        "convert" | "converter" | "konverter" => Some(ActivePageKind::Converter),
        "subtitle" | "auto-subtitle" => Some(ActivePageKind::AutoSubtitle),
        "pdf" | "document" => Some(ActivePageKind::DocumentViewer),
        "markdown" | "md" => Some(ActivePageKind::MarkdownViewer),
        "settings" | "pengaturan" => Some(ActivePageKind::Settings),
        _ => None,
    }
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// Keadaan indikator progres Taskbar Windows (`ITaskbarList3`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskbarProgressState {
    NoProgress,
    Indeterminate,
    Normal(f32),
    Error(f32),
}

/// Sampel progres dari berbagai worker latar belakang MPlay.
#[derive(Debug, Clone, Copy, Default)]
pub struct BackgroundProgressInputs {
    pub converter_active: bool,
    pub converter_progress: f32,
    pub subtitle_active: bool,
    pub subtitle_progress: f32,
    pub model_download_active: bool,
    pub model_download_progress: f32,
    pub engine_download_active: bool,
    pub youtube_download_active: bool,
    pub youtube_download_progress: f32,
    pub downloader_active: bool,
    pub downloader_progress: f32,
    pub has_recent_error: bool,
}

/// Menggabungkan seluruh progres latar belakang menjadi satu status bilah Taskbar.
#[must_use]
pub fn aggregate_taskbar_progress(inputs: BackgroundProgressInputs) -> TaskbarProgressState {
    let mut sum = 0.0f32;
    let mut count = 0u32;
    let mut any_indeterminate = inputs.engine_download_active;

    for (active, prog) in [
        (inputs.converter_active, inputs.converter_progress),
        (inputs.subtitle_active, inputs.subtitle_progress),
        (inputs.model_download_active, inputs.model_download_progress),
        (
            inputs.youtube_download_active,
            inputs.youtube_download_progress,
        ),
        (inputs.downloader_active, inputs.downloader_progress),
    ] {
        if active {
            if prog.is_finite() && prog > 0.0 {
                sum += prog.clamp(0.0, 1.0);
                count += 1;
            } else {
                any_indeterminate = true;
            }
        }
    }

    if count > 0 {
        let avg = (sum / (count as f32)).clamp(0.0, 1.0);
        if inputs.has_recent_error {
            TaskbarProgressState::Error(avg)
        } else {
            TaskbarProgressState::Normal(avg)
        }
    } else if any_indeterminate {
        TaskbarProgressState::Indeterminate
    } else {
        TaskbarProgressState::NoProgress
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_enqueue_tab_and_quoted_unicode_paths() {
        let args = [
            "C:\\Program Files\\MPlay\\media_player.exe",
            "--enqueue",
            "--tab=youtube",
            "\"D:\\Film Jepang\\Nonton Episode 1.mp4\"",
            "D:\\Musik\\Lagu Baru.flac",
        ];
        let req = parse_launch_args(args);
        assert!(req.enqueue);
        assert_eq!(req.initial_tab, Some(ActivePageKind::Youtube));
        assert_eq!(
            req.files,
            vec![
                PathBuf::from("D:\\Film Jepang\\Nonton Episode 1.mp4"),
                PathBuf::from("D:\\Musik\\Lagu Baru.flac"),
            ]
        );
    }

    #[test]
    fn handles_double_dash_and_tab_space_syntax() {
        let args = ["mplay.exe", "--tab", "subtitle", "--", "--aneh.mkv"];
        let req = parse_launch_args(args);
        assert!(!req.enqueue);
        assert_eq!(req.initial_tab, Some(ActivePageKind::AutoSubtitle));
        assert_eq!(req.files, vec![PathBuf::from("--aneh.mkv")]);
    }

    #[test]
    fn aggregates_taskbar_progress_cleanly() {
        assert_eq!(
            aggregate_taskbar_progress(BackgroundProgressInputs::default()),
            TaskbarProgressState::NoProgress
        );
        assert_eq!(
            aggregate_taskbar_progress(BackgroundProgressInputs {
                subtitle_active: true,
                subtitle_progress: 0.0,
                ..Default::default()
            }),
            TaskbarProgressState::Indeterminate
        );
        assert_eq!(
            aggregate_taskbar_progress(BackgroundProgressInputs {
                converter_active: true,
                converter_progress: 0.4,
                subtitle_active: true,
                subtitle_progress: 0.8,
                ..Default::default()
            }),
            TaskbarProgressState::Normal(0.6)
        );
    }

    #[test]
    fn deserializes_desktop_settings_with_sane_defaults() {
        let cfg: DesktopIntegrationSettings = serde_json::from_str("{}").unwrap();
        assert!(cfg.single_instance);
        assert!(!cfg.minimize_to_tray);
        assert!(cfg.enable_smtc);
        assert!(cfg.show_taskbar_progress);
        assert!(cfg.prevent_display_sleep_on_video);
        assert!(cfg.notify_on_job_complete);
        assert!(!cfg.explorer_context_menu);
    }
}
