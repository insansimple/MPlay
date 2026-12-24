//! Ekstraksi grafik waveform audio streaming (`pipe:1`) dan thumbnail video via FFmpeg (Plan 18.a).

use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::domain::{convert::probe::StreamCodecKind, subtitle::waveform::WaveformPeaks};

use super::ffmpeg::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, FfmpegError, locate_ffmpeg_paths,
    probe::probe_media,
};

const WAVEFORM_SAMPLE_RATE: u64 = 4_000;

/// Mengekstrak puncak amplitudo audio secara streaming dari `input_path`.
/// Mengembalikan `Ok(None)` bila berkas tidak memiliki stream audio sama sekali.
pub fn extract_waveform_peaks(
    input_path: &Path,
    audio_track_index: Option<u32>,
    target_buckets: usize,
    cancel: Arc<AtomicBool>,
    custom_ffmpeg_dir: Option<&Path>,
) -> Result<Option<WaveformPeaks>, FfmpegError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(FfmpegError::Canceled);
    }
    let paths = locate_ffmpeg_paths(custom_ffmpeg_dir)?;
    let info = probe_media(&paths.ffprobe, input_path, None)?;
    let has_audio = info
        .streams
        .iter()
        .any(|s| s.kind == StreamCodecKind::Audio);
    if !has_audio {
        return Ok(None);
    }

    let duration_ms = info
        .duration_secs
        .map(|s| (s.max(0.0) * 1000.0).round() as u64)
        .unwrap_or(0);
    let est_samples = ((duration_ms / 1_000).max(1) * WAVEFORM_SAMPLE_RATE).max(1);
    let mut cmd = build_waveform_cmd(&paths.ffmpeg, input_path, audio_track_index);
    let mut child = cmd
        .spawn()
        .map_err(|e| FfmpegError::SpawnFailed("ffmpeg".into(), e.to_string()))?;

    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| FfmpegError::Io("gagal membuka pipe stdout ffmpeg".into()))?;
    let bucket_count = target_buckets.max(1);
    let mut buckets =
        read_streaming_peaks(&mut stdout, est_samples, bucket_count, &cancel, &mut child)?;
    let _ = child.wait();
    normalize_soft_peaks(&mut buckets);
    Ok(Some(WaveformPeaks {
        buckets,
        duration_ms,
    }))
}

fn normalize_soft_peaks(buckets: &mut [f32]) {
    let max_peak = buckets.iter().copied().fold(0.0f32, f32::max);
    if max_peak > 0.02 && max_peak < 0.9 {
        let gain = (0.95 / max_peak).min(4.0);
        for b in buckets {
            *b = (*b * gain).clamp(0.0, 1.0);
        }
    }
}

fn build_waveform_cmd(ffmpeg: &Path, input_path: &Path, track_idx: Option<u32>) -> Command {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(input_path);
    if let Some(idx) = track_idx {
        cmd.args(["-map", &format!("0:a:{idx}")]);
    }
    cmd.args(["-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    cmd
}

fn read_streaming_peaks(
    reader: &mut impl Read,
    est_samples: u64,
    bucket_count: usize,
    cancel: &AtomicBool,
    child: &mut std::process::Child,
) -> Result<Vec<f32>, FfmpegError> {
    let mut buckets = vec![0.0f32; bucket_count];
    let mut buf = [0u8; 8_192];
    let mut leftover: Option<u8> = None;
    let mut sample_idx = 0u64;

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(FfmpegError::Canceled);
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| FfmpegError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if let Some(lo) = leftover.take() {
                let sample = i16::from_le_bytes([lo, b]);
                let norm = (f32::from(sample).abs() / f32::from(i16::MAX)).clamp(0.0, 1.0);
                let idx = ((sample_idx * bucket_count as u64) / est_samples)
                    .min((bucket_count - 1) as u64) as usize;
                if norm > buckets[idx] {
                    buckets[idx] = norm;
                }
                sample_idx = sample_idx.saturating_add(1);
            } else {
                leftover = Some(b);
            }
        }
    }
    Ok(buckets)
}

/// Mengekstrak 1 frame thumbnail video ke buffer RGBA `(width, height, bytes)`.
pub fn extract_video_thumbnail_rgba(
    input_path: &Path,
    max_width: u32,
    cancel: Arc<AtomicBool>,
    custom_ffmpeg_dir: Option<&Path>,
) -> Result<Option<(u32, u32, Vec<u8>)>, FfmpegError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(FfmpegError::Canceled);
    }
    let paths = locate_ffmpeg_paths(custom_ffmpeg_dir)?;
    let scale = format!("scale={}:-2", max_width.clamp(48, 320));
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-ss", "1", "-i"])
        .arg(input_path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);

    let out = cmd
        .output()
        .map_err(|e| FfmpegError::SpawnFailed("ffmpeg".into(), e.to_string()))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Ok(None);
    }
    let Ok(img) = image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png) else {
        return Ok(None);
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(Some((w, h, rgba.into_raw())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn extracts_real_waveform_peaks_from_synthetic_audio() {
        let Ok(paths) = locate_ffmpeg_paths(None) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("mplay_wf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        let ok = Command::new(&paths.ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
            ])
            .arg(&wav)
            .status()
            .unwrap()
            .success();
        assert!(ok);

        let peaks = extract_waveform_peaks(&wav, None, 64, Arc::new(AtomicBool::new(false)), None)
            .unwrap()
            .expect("harus memiliki audio");
        assert_eq!(peaks.buckets.len(), 64);
        assert!(peaks.buckets.iter().any(|&p| p > 0.2));

        // Video tanpa stream audio harus mengembalikan Ok(None) dengan aman.
        let video_only = dir.join("silent.mkv");
        let v_ok = Command::new(&paths.ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=64x64:d=1",
                "-an",
            ])
            .arg(&video_only)
            .status()
            .unwrap()
            .success();
        assert!(v_ok);
        assert!(
            extract_waveform_peaks(
                &video_only,
                None,
                64,
                Arc::new(AtomicBool::new(false)),
                None
            )
            .unwrap()
            .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
