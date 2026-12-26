//! Pencarian subtitle sidecar otomatis dan fallback seleksi track pada pemutar video `libmpv`.

use std::path::{Path, PathBuf};

use libmpv2::Mpv;

use crate::domain::{
    media_kind::{is_network_url, is_subtitle_path},
    playback::{PlaybackSnapshot, PlaybackState, TrackKind},
};

const MAX_AUTO_SUBTITLES: usize = 8;

/// Mencari berkas subtitle di folder yang sama dengan video (cocok persis terlebih dulu,
/// lalu varian seperti `<nama>.id.srt` atau `<nama> (1).srt`).
#[must_use]
pub(super) fn find_matching_subtitles(video_path: &Path) -> Vec<PathBuf> {
    let raw = video_path.to_string_lossy();
    if is_network_url(&raw) || !video_path.is_file() {
        return Vec::new();
    }
    let Some(parent) = video_path.parent() else {
        return Vec::new();
    };
    let Some(video_stem) = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
    else {
        return Vec::new();
    };

    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };

    let mut ranked: Vec<(u8, u8, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_subtitle_path(&path) {
            continue;
        }
        let Some(sub_stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_lowercase())
        else {
            continue;
        };
        if let Some(match_rank) = stem_match_rank(&video_stem, &sub_stem) {
            ranked.push((match_rank, extension_rank(&path), path));
        }
    }

    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    ranked.truncate(MAX_AUTO_SUBTITLES);
    ranked.into_iter().map(|(_, _, p)| p).collect()
}

/// Memastikan subtitle sidecar termuat dan terpilih saat pemutaran video lokal dimulai,
/// sebagai pengaman apabila `sub-auto` internal `libmpv` melewatkan berkas yang cocok.
pub(super) fn ensure_loaded_and_selected(
    mpv: &Mpv,
    pending: &mut Vec<PathBuf>,
    snap: &PlaybackSnapshot,
) {
    let media_ready = !matches!(
        snap.state,
        PlaybackState::Idle | PlaybackState::Loading | PlaybackState::Failed(_)
    ) && (snap.duration_secs > 0.0 || snap.width > 0);
    if !media_ready {
        return;
    }

    let candidates = std::mem::take(pending);
    let sub_tracks: Vec<_> = snap
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .collect();

    if sub_tracks.is_empty() {
        if candidates.is_empty() {
            return;
        }
        let _ = mpv.set_property("sub-visibility", "yes");
        for (idx, path) in candidates.into_iter().enumerate() {
            let p = path.to_string_lossy();
            let flag = if idx == 0 { "select" } else { "auto" };
            if let Err(err) = mpv.command("sub-add", &[p.as_ref(), flag]) {
                tracing::debug!(path = %p, error = %err, "gagal memuat subtitle otomatis");
            }
        }
        return;
    }

    if !sub_tracks.iter().any(|t| t.is_selected)
        && let Some(first) = sub_tracks.first()
    {
        let _ = mpv.set_property("sub-visibility", "yes");
        if let Err(err) = mpv.set_property("sid", first.id) {
            tracing::debug!(sid = first.id, error = %err, "gagal mengaktifkan track subtitle");
        }
    }
}

fn stem_match_rank(video_stem_lower: &str, sub_stem_lower: &str) -> Option<u8> {
    if sub_stem_lower == video_stem_lower {
        return Some(0);
    }
    let rest = sub_stem_lower.strip_prefix(video_stem_lower)?;
    let first = rest.chars().next()?;
    if matches!(first, '.' | ' ' | '_' | '-' | '[' | '(') {
        Some(1)
    } else {
        None
    }
}

fn extension_rank(path: &Path) -> u8 {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("srt") => 0,
        Some("ass") => 1,
        Some("ssa") => 2,
        Some("vtt") => 3,
        Some("sub") => 4,
        Some("idx") => 5,
        _ => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_exact_and_fuzzy_matching_subtitles_and_ignores_unrelated() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("mplay_sub_scan_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = TempDirGuard(dir.clone());

        let video = dir.join("Film Bagus.mp4");
        let exact_srt = dir.join("Film Bagus.srt");
        let fuzzy_id = dir.join("Film Bagus (1).srt");
        let fuzzy_ass = dir.join("Film Bagus.id.ass");
        let unrelated = dir.join("Film Lain.srt");
        let non_sub = dir.join("Film Bagus.txt");

        for f in [
            &video, &exact_srt, &fuzzy_id, &fuzzy_ass, &unrelated, &non_sub,
        ] {
            std::fs::write(f, b"test").unwrap();
        }

        let found = find_matching_subtitles(&video);
        assert_eq!(found, vec![exact_srt, fuzzy_id, fuzzy_ass]);
    }
}
