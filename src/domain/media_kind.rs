//! Klasifikasi tipe media dari ekstensi berkas dan pemetaan pintasan keyboard per konteks halaman.

use std::path::Path;

pub use crate::domain::storage::ActivePageKind as ActivePage;

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "flv", "wmv", "ts", "m2ts", "ogv",
];

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "aac", "m4a", "ogg", "opus", "alac", "wma", "ape", "aiff", "mka",
];

// Termasuk format profesional PSD, EXR, dan HDR sesuai docs/keputusan-awal.md (#4).
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "bmp", "tiff", "tif", "ico", "avif", "heic", "heif",
    "jxl", "svg", "cr2", "nef", "arw", "dng", "psd", "exr", "hdr",
];

pub const PLAYLIST_EXTENSIONS: &[&str] = &["m3u", "m3u8"];
pub const DOCUMENT_EXTENSIONS: &[&str] = &["pdf"];
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "txt"];
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub", "idx"];

/// Mengembalikan `true` jika berkas berekstensi subtitle yang didukung pemutar video.
#[must_use]
pub fn is_subtitle_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    SUBTITLE_EXTENSIONS.contains(&lower.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    Playlist,
    Document,
    Markdown,
    Unsupported,
}

impl MediaKind {
    #[must_use]
    pub const fn label_id(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Image => "Gambar",
            Self::Playlist => "Playlist",
            Self::Document => "Dokumen PDF",
            Self::Markdown => "Dokumen Teks",
            Self::Unsupported => "Tidak didukung",
        }
    }

    #[must_use]
    pub const fn is_convertible(self) -> bool {
        matches!(self, Self::Video | Self::Audio | Self::Image)
    }

    #[must_use]
    pub const fn target_page(self) -> Option<ActivePage> {
        match self {
            Self::Video | Self::Audio => Some(ActivePage::NowPlaying),
            Self::Image => Some(ActivePage::ImageViewer),
            Self::Playlist => Some(ActivePage::RadioTv),
            Self::Document => Some(ActivePage::DocumentViewer),
            Self::Markdown => Some(ActivePage::MarkdownViewer),
            Self::Unsupported => None,
        }
    }
}

#[must_use]
pub fn classify_path(path: &Path) -> MediaKind {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return MediaKind::Unsupported;
    };
    classify_extension(ext)
}

#[must_use]
pub fn classify_extension(ext: &str) -> MediaKind {
    let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Video
    } else if AUDIO_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Audio
    } else if IMAGE_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Image
    } else if PLAYLIST_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Playlist
    } else if DOCUMENT_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Document
    } else if MARKDOWN_EXTENSIONS.contains(&lower.as_str()) {
        MediaKind::Markdown
    } else {
        MediaKind::Unsupported
    }
}

#[must_use]
pub fn is_network_url(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("rtmp://")
        || lower.starts_with("rtsp://")
}

#[must_use]
pub fn all_supported_extensions() -> Vec<&'static str> {
    let mut out = Vec::with_capacity(
        VIDEO_EXTENSIONS.len()
            + AUDIO_EXTENSIONS.len()
            + IMAGE_EXTENSIONS.len()
            + PLAYLIST_EXTENSIONS.len()
            + DOCUMENT_EXTENSIONS.len()
            + MARKDOWN_EXTENSIONS.len(),
    );
    out.extend_from_slice(VIDEO_EXTENSIONS);
    out.extend_from_slice(AUDIO_EXTENSIONS);
    out.extend_from_slice(IMAGE_EXTENSIONS);
    out.extend_from_slice(PLAYLIST_EXTENSIONS);
    out.extend_from_slice(DOCUMENT_EXTENSIONS);
    out.extend_from_slice(MARKDOWN_EXTENSIONS);
    out
}

/// Ekstensi yang valid untuk diproses di Media Converter (video, audio, dan gambar saja).
#[must_use]
pub fn convertible_extensions() -> Vec<&'static str> {
    let mut out = Vec::with_capacity(
        VIDEO_EXTENSIONS.len() + AUDIO_EXTENSIONS.len() + IMAGE_EXTENSIONS.len(),
    );
    out.extend_from_slice(VIDEO_EXTENSIONS);
    out.extend_from_slice(AUDIO_EXTENSIONS);
    out.extend_from_slice(IMAGE_EXTENSIONS);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutKey {
    Space,
    Char(char),
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    F3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutInput {
    pub key: ShortcutKey,
    pub ctrl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    OpenFile,
    ToggleSidebar,
    TogglePlay,
    ToggleFullscreen,
    ToggleMute,
    SeekBackward,
    SeekForward,
    PrevItem,
    NextItem,
    VolumeDown,
    VolumeUp,
    SpeedDown,
    SpeedUp,
    Screenshot,
}

#[must_use]
pub fn resolve_shortcut(page: ActivePage, input: ShortcutInput) -> Option<AppCommand> {
    if input.ctrl {
        return match input.key {
            ShortcutKey::Char('o' | 'O') => Some(AppCommand::OpenFile),
            ShortcutKey::Char('b' | 'B') => Some(AppCommand::ToggleSidebar),
            _ => None,
        };
    }

    match (page, input.key) {
        (ActivePage::ImageViewer, ShortcutKey::Left) => Some(AppCommand::PrevItem),
        (ActivePage::ImageViewer, ShortcutKey::Right) => Some(AppCommand::NextItem),
        (_, ShortcutKey::Space) => Some(AppCommand::TogglePlay),
        (_, ShortcutKey::Char('f' | 'F')) => Some(AppCommand::ToggleFullscreen),
        (_, ShortcutKey::Char('m' | 'M')) => Some(AppCommand::ToggleMute),
        (_, ShortcutKey::Left) => Some(AppCommand::SeekBackward),
        (_, ShortcutKey::Right) => Some(AppCommand::SeekForward),
        (_, ShortcutKey::Up) => Some(AppCommand::VolumeUp),
        (_, ShortcutKey::Down) => Some(AppCommand::VolumeDown),
        (_, ShortcutKey::Char('[')) => Some(AppCommand::SpeedDown),
        (_, ShortcutKey::Char(']')) => Some(AppCommand::SpeedUp),
        (ActivePage::NowPlaying, ShortcutKey::Char('s' | 'S')) => Some(AppCommand::Screenshot),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_prd_extensions_case_insensitively() {
        for ext in VIDEO_EXTENSIONS {
            assert_eq!(classify_extension(ext), MediaKind::Video, "{ext}");
            assert_eq!(
                classify_extension(&ext.to_ascii_uppercase()),
                MediaKind::Video,
                "{ext}"
            );
        }
        for ext in AUDIO_EXTENSIONS {
            assert_eq!(classify_extension(ext), MediaKind::Audio, "{ext}");
            assert_eq!(
                classify_extension(&format!(".{}", ext.to_ascii_uppercase())),
                MediaKind::Audio,
                "{ext}"
            );
        }
        for ext in IMAGE_EXTENSIONS {
            assert_eq!(classify_extension(ext), MediaKind::Image, "{ext}");
        }
        for ext in ["psd", "PSD", "exr", "EXR", "hdr", "HDR"] {
            assert_eq!(classify_extension(ext), MediaKind::Image, "{ext}");
        }
        for ext in PLAYLIST_EXTENSIONS {
            assert_eq!(classify_extension(ext), MediaKind::Playlist, "{ext}");
        }
    }

    #[test]
    fn handles_missing_and_unsupported_extensions() {
        assert_eq!(classify_path(Path::new("README")), MediaKind::Unsupported);
        assert_eq!(
            classify_path(Path::new("arsip.zip")),
            MediaKind::Unsupported
        );
        assert_eq!(classify_path(Path::new("dokumen.pdf")), MediaKind::Document);
        assert_eq!(classify_path(Path::new("LAPORAN.PDF")), MediaKind::Document);
        assert_eq!(classify_path(Path::new("README.md")), MediaKind::Markdown);
        assert_eq!(
            classify_path(Path::new("GUIDE.MARKDOWN")),
            MediaKind::Markdown
        );
        assert_eq!(classify_path(Path::new("catatan.txt")), MediaKind::Markdown);
        assert_eq!(classify_path(Path::new("clip.MKV")), MediaKind::Video);
        assert_eq!(MediaKind::Video.target_page(), Some(ActivePage::NowPlaying));
        assert_eq!(
            MediaKind::Image.target_page(),
            Some(ActivePage::ImageViewer)
        );
        assert_eq!(MediaKind::Playlist.target_page(), Some(ActivePage::RadioTv));
        assert_eq!(
            MediaKind::Document.target_page(),
            Some(ActivePage::DocumentViewer)
        );
        assert_eq!(
            MediaKind::Markdown.target_page(),
            Some(ActivePage::MarkdownViewer)
        );
        assert_eq!(MediaKind::Unsupported.target_page(), None);
    }

    #[test]
    fn converter_only_accepts_video_audio_image() {
        assert!(MediaKind::Video.is_convertible());
        assert!(MediaKind::Audio.is_convertible());
        assert!(MediaKind::Image.is_convertible());
        assert!(!MediaKind::Document.is_convertible());
        assert!(!MediaKind::Markdown.is_convertible());
        assert!(!MediaKind::Playlist.is_convertible());
        assert!(!MediaKind::Unsupported.is_convertible());

        let exts = convertible_extensions();
        assert!(exts.contains(&"mp4"));
        assert!(exts.contains(&"flac"));
        assert!(exts.contains(&"png"));
        assert!(!exts.contains(&"pdf"));
        assert!(!exts.contains(&"md"));
        assert!(!exts.contains(&"txt"));
        assert!(!exts.contains(&"m3u"));
    }

    #[test]
    fn recognizes_network_stream_urls_safely() {
        assert!(is_network_url("https://tv.test/live/index.m3u8?token=abc"));
        assert!(is_network_url("HTTP://radio.test:8000/stream"));
        assert!(is_network_url("rtsp://cam.test/live"));
        assert!(!is_network_url("D:\\Video\\clip.mp4"));
        assert!(!is_network_url("file:///C:/test.mp4"));
    }

    #[test]
    fn resolves_shortcuts_by_page_context() {
        let left = ShortcutInput {
            key: ShortcutKey::Left,
            ctrl: false,
        };
        let right = ShortcutInput {
            key: ShortcutKey::Right,
            ctrl: false,
        };
        assert_eq!(
            resolve_shortcut(ActivePage::NowPlaying, left),
            Some(AppCommand::SeekBackward)
        );
        assert_eq!(
            resolve_shortcut(ActivePage::ImageViewer, left),
            Some(AppCommand::PrevItem)
        );
        assert_eq!(
            resolve_shortcut(ActivePage::ImageViewer, right),
            Some(AppCommand::NextItem)
        );
        assert_eq!(
            resolve_shortcut(
                ActivePage::Converter,
                ShortcutInput {
                    key: ShortcutKey::Char('o'),
                    ctrl: true,
                }
            ),
            Some(AppCommand::OpenFile)
        );
        assert_eq!(
            resolve_shortcut(
                ActivePage::Settings,
                ShortcutInput {
                    key: ShortcutKey::Char('b'),
                    ctrl: true,
                }
            ),
            Some(AppCommand::ToggleSidebar)
        );
        assert_eq!(
            resolve_shortcut(
                ActivePage::NowPlaying,
                ShortcutInput {
                    key: ShortcutKey::Char('['),
                    ctrl: false,
                }
            ),
            Some(AppCommand::SpeedDown)
        );
        assert!(is_subtitle_path(Path::new("video/sub.SRT")));
        assert!(is_subtitle_path(Path::new("track.ass")));
        assert!(!is_subtitle_path(Path::new("video.mp4")));
    }
}
