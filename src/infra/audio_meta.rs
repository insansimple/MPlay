//! Pembaca metadata audio ringan & pencari cover art di folder yang sama.
//!
//! Sengaja memakai fallback nama berkas UTF-8 + file sampul folder tanpa menambah dependensi
//! eksternal `lofty` agar waktu kompilasi tetap cepat dan audit lisensi GPLv3 tetap sederhana.

use std::path::{Path, PathBuf};

use crate::domain::audio::AudioMetadata;

const COVER_CANDIDATES: &[&str] = &[
    "cover.jpg",
    "cover.jpeg",
    "cover.png",
    "folder.jpg",
    "folder.png",
    "front.jpg",
    "front.png",
];

#[must_use]
pub fn find_folder_cover(audio_path: &Path) -> Option<PathBuf> {
    let dir = audio_path.parent()?;
    for name in COVER_CANDIDATES {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Mengekstrak judul/artis UTF-8 dari nama berkas (pola `Artis - Judul`) dan mencari cover art folder.
/// Fungsi ini aman dipanggil dari thread background tanpa menyentuh thread UI.
#[must_use]
pub fn extract_fallback_metadata(audio_path: &Path) -> AudioMetadata {
    let stem = audio_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Audio");
    let (artist, title) = match stem.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
            (a.trim().to_string(), t.trim().to_string())
        }
        _ => (String::new(), stem.to_string()),
    };
    let codec = audio_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();

    AudioMetadata {
        title,
        artist,
        album: String::new(),
        year: None,
        duration_secs: 0,
        bitrate_kbps: 0,
        sample_rate_hz: 0,
        codec,
        cover_path: find_folder_cover(audio_path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_utf8_filename_and_finds_folder_cover() {
        let temp_dir =
            std::env::temp_dir().join(format!("mplay_audio_meta_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let cover = temp_dir.join("cover.jpg");
        fs::write(&cover, b"fake").unwrap();

        let song = temp_dir.join("Penyanyi Indonesia - Senja 日暮れ.flac");
        let meta = extract_fallback_metadata(&song);
        assert_eq!(meta.artist, "Penyanyi Indonesia");
        assert_eq!(meta.title, "Senja 日暮れ");
        assert_eq!(meta.codec, "FLAC");
        assert_eq!(meta.cover_path, Some(cover));

        let plain = temp_dir.join("اغنية.mp3");
        let meta2 = extract_fallback_metadata(&plain);
        assert_eq!(meta2.artist, "");
        assert_eq!(meta2.title, "اغنية");
        assert_eq!(meta2.codec, "MP3");

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
