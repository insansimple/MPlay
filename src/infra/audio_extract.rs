//! Ekstraksi audio sementara ke PCM 16 kHz mono WAV untuk Whisper via FFmpeg (Plan 17).
//! Menggunakan guard RAII `TempAudioFile` agar file sementara selalu terhapus.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::{SystemTime, UNIX_EPOCH},
};

use super::ffmpeg::{
    FfmpegError, locate_ffmpeg_paths,
    runner::{RunOptions, run_ffmpeg},
};

pub struct TempAudioFile {
    path: PathBuf,
}

impl TempAudioFile {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempAudioFile {
    fn drop(&mut self) {
        if self.path.exists()
            && let Err(err) = fs::remove_file(&self.path)
        {
            tracing::trace!(error = %err, path = %self.path.display(), "gagal menghapus WAV sementara");
        }
    }
}

/// Mengekstrak track audio dari `input_path` menjadi WAV PCM 16 kHz mono sementara.
pub fn extract_wav_16k_mono(
    input_path: &Path,
    audio_track_index: Option<u32>,
    cancel: Arc<AtomicBool>,
    custom_ffmpeg_dir: Option<&Path>,
) -> Result<TempAudioFile, FfmpegError> {
    let paths = locate_ffmpeg_paths(custom_ffmpeg_dir)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir();
    let final_path = temp_dir.join(format!("mplay_sub_{nonce}.wav"));
    let part_path = temp_dir.join(format!("mplay_sub_{nonce}.wav.part"));

    let mut args = vec![
        "-hide_banner".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-y".into(),
        "-i".into(),
        input_path.to_string_lossy().into_owned(),
    ];
    if let Some(idx) = audio_track_index {
        args.push("-map".into());
        args.push(format!("0:a:{idx}"));
    }
    args.extend([
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "16000".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-f".into(),
        "wav".into(),
        part_path.to_string_lossy().into_owned(),
    ]);

    run_ffmpeg(
        RunOptions {
            ffmpeg_path: &paths.ffmpeg,
            args: &args,
            part_path: &part_path,
            final_path: &final_path,
            cancel,
            low_priority: true,
        },
        |_| {},
    )?;

    Ok(TempAudioFile { path: final_path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_audio_file_is_removed_on_drop() {
        let p = std::env::temp_dir().join(format!("mplay_raii_{}.wav", std::process::id()));
        fs::write(&p, b"wav").unwrap();
        assert!(p.is_file());
        {
            let _guard = TempAudioFile { path: p.clone() };
        }
        assert!(!p.exists());
    }

    #[test]
    fn extracts_real_wav_16k_mono_and_cleans_up_on_drop() {
        let Ok(paths) = locate_ffmpeg_paths(None) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("mplay_extract_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("tone.mkv");
        let status = std::process::Command::new(&paths.ffmpeg)
            .args([
                "-hide_banner",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .unwrap();
        assert!(status.success());

        let wav_path = {
            let wav =
                extract_wav_16k_mono(&src, None, Arc::new(AtomicBool::new(false)), None).unwrap();
            assert!(wav.path().is_file());
            let probe =
                super::super::ffmpeg::probe::probe_media(&paths.ffprobe, wav.path(), None).unwrap();
            assert_eq!(probe.streams.len(), 1);
            assert_eq!(probe.streams[0].codec_name, "pcm_s16le");
            wav.path().to_path_buf()
        };
        assert!(!wav_path.exists(), "WAV sementara harus terhapus saat drop");

        let canceled = extract_wav_16k_mono(&src, None, Arc::new(AtomicBool::new(true)), None);
        assert!(matches!(canceled, Err(FfmpegError::Canceled)));
        let _ = fs::remove_dir_all(&dir);
    }
}
