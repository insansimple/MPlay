//! Runner `ffmpeg` dengan streaming `-progress pipe:1`, buffer stderr terbatas,
//! penulisan file sementara `.part` + *atomic rename*, dan pembatalan tanpa proses yatim (Plan 14).

use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::domain::convert::progress::ProgressSnapshot;

use super::{FfmpegError, configure_command};

const MAX_STDERR_BYTES: usize = 16 * 1024;
const WAIT_POLL_MS: u64 = 50;

pub struct RunOptions<'a> {
    pub ffmpeg_path: &'a Path,
    pub args: &'a [String],
    pub part_path: &'a Path,
    pub final_path: &'a Path,
    pub cancel: Arc<AtomicBool>,
    pub low_priority: bool,
}

/// Menjalankan proses `ffmpeg`, melaporkan `ProgressSnapshot` ke `on_progress`,
/// serta memastikan file `.part` di-rename secara atomik saat sukses atau dihapus saat gagal/batal.
pub fn run_ffmpeg(
    opts: RunOptions<'_>,
    mut on_progress: impl FnMut(&ProgressSnapshot),
) -> Result<(), FfmpegError> {
    if opts.cancel.load(Ordering::SeqCst) {
        return Err(FfmpegError::Canceled);
    }

    let mut cmd = Command::new(opts.ffmpeg_path);
    cmd.args(opts.args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_command(&mut cmd, opts.low_priority);

    let mut child = cmd
        .spawn()
        .map_err(|err| FfmpegError::SpawnFailed("ffmpeg".into(), err.to_string()))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stderr_handle = thread::spawn(move || read_bounded_stderr(stderr));
    let progress_flag = Arc::clone(&opts.cancel);

    if let Some(out) = stdout {
        let reader = BufReader::new(out);
        let mut snap = ProgressSnapshot::default();
        for line in reader.lines().map_while(Result::ok) {
            if progress_flag.load(Ordering::SeqCst) {
                break;
            }
            snap.apply_line(&line);
            if line.trim_start().starts_with("progress=") {
                on_progress(&snap);
            }
        }
    }

    let exit_status = loop {
        if opts.cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stderr_handle.join();
            cleanup_part_file(opts.part_path);
            return Err(FfmpegError::Canceled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(WAIT_POLL_MS)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                cleanup_part_file(opts.part_path);
                return Err(FfmpegError::Io(err.to_string()));
            }
        }
    };

    let stderr_log = stderr_handle.join().unwrap_or_default();
    if !exit_status.success() {
        cleanup_part_file(opts.part_path);
        return Err(FfmpegError::ProcessFailed {
            code: exit_status.code(),
            log: stderr_log,
        });
    }

    if !opts.part_path.is_file() {
        return Err(FfmpegError::Io(
            "berkas sementara .part tidak ditemukan setelah selesai".into(),
        ));
    }
    fs::rename(opts.part_path, opts.final_path)
        .map_err(|err| FfmpegError::Io(format!("gagal memindahkan berkas .part: {err}")))?;
    Ok(())
}

fn read_bounded_stderr(stderr: Option<std::process::ChildStderr>) -> String {
    let Some(mut err_pipe) = stderr else {
        return String::new();
    };
    let mut ring = Vec::with_capacity(MAX_STDERR_BYTES);
    let mut chunk = [0u8; 2048];
    while let Ok(n) = err_pipe.read(&mut chunk) {
        if n == 0 {
            break;
        }
        let slice = &chunk[..n];
        if ring.len() + slice.len() > MAX_STDERR_BYTES {
            let drop_len = (ring.len() + slice.len()) - MAX_STDERR_BYTES;
            let actual_drop = drop_len.min(ring.len());
            ring.drain(..actual_drop);
        }
        let keep = slice.len().min(MAX_STDERR_BYTES);
        ring.extend_from_slice(&slice[slice.len() - keep..]);
    }
    String::from_utf8_lossy(&ring).into_owned()
}

pub(crate) fn cleanup_part_file(path: &Path) {
    if path.exists()
        && let Err(err) = fs::remove_file(path)
    {
        tracing::trace!(error = %err, path = %path.display(), "gagal menghapus file .part");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::ffmpeg::{
        detect_hw_encoders, locate_ffmpeg_paths, probe::probe_media, read_version,
    };

    #[test]
    #[ignore = "membutuhkan binary ffmpeg & ffprobe di vendor/ffmpeg atau PATH"]
    fn integration_probe_remux_transcode_and_cancel() {
        let paths = locate_ffmpeg_paths(None).unwrap();
        let ver = read_version(&paths.ffmpeg).unwrap();
        assert!(ver.contains("ffmpeg"), "versi tak terduga: {ver}");
        let hw = detect_hw_encoders(&paths.ffmpeg).unwrap();
        eprintln!(
            "[OK] {ver} | hw: nvenc={} amf={} qsv={}",
            hw.nvenc, hw.amf, hw.qsv
        );

        let dir = std::env::temp_dir().join("mplay_plan14_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src_mkv = generate_sample_mkv(&paths.ffmpeg, &dir);

        let info = probe_media(&paths.ffprobe, &src_mkv, None).unwrap();
        assert_eq!(info.primary_resolution(), Some((320, 240)));
        assert!(info.duration_secs.unwrap_or(0.0) >= 1.5);

        assert_remux_and_audio(&paths.ffmpeg, &paths.ffprobe, &src_mkv, &dir);
        assert_cancel_cleans_part(&paths.ffmpeg, &dir);
        let _ = fs::remove_dir_all(&dir);
    }

    fn generate_sample_mkv(ffmpeg: &Path, dir: &Path) -> std::path::PathBuf {
        let src_mkv = dir.join("sample.mkv");
        let status = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=15",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-c:a",
                "aac",
            ])
            .arg(&src_mkv)
            .status()
            .unwrap();
        assert!(status.success());
        src_mkv
    }

    fn assert_remux_and_audio(ffmpeg: &Path, ffprobe: &Path, src_mkv: &Path, dir: &Path) {
        let out_mp4 = dir.join("remux.mp4");
        let part_mp4 = dir.join("remux.mp4.part");
        let remux_args = vec![
            "-hide_banner".into(),
            "-nostats".into(),
            "-progress".into(),
            "pipe:1".into(),
            "-y".into(),
            "-i".into(),
            src_mkv.to_string_lossy().into_owned(),
            "-c".into(),
            "copy".into(),
            "-f".into(),
            "mp4".into(),
            part_mp4.to_string_lossy().into_owned(),
        ];
        let mut saw_progress = false;
        run_ffmpeg(
            RunOptions {
                ffmpeg_path: ffmpeg,
                args: &remux_args,
                part_path: &part_mp4,
                final_path: &out_mp4,
                cancel: Arc::new(AtomicBool::new(false)),
                low_priority: true,
            },
            |_| saw_progress = true,
        )
        .unwrap();
        assert!(saw_progress && out_mp4.is_file() && !part_mp4.exists());
        assert_eq!(
            probe_media(ffprobe, &out_mp4, None)
                .unwrap()
                .primary_resolution(),
            Some((320, 240))
        );

        for (ext, codec) in [("mp3", "libmp3lame"), ("flac", "flac")] {
            let out_a = dir.join(format!("audio.{ext}"));
            let part_a = dir.join(format!("audio.{ext}.part"));
            let args = vec![
                "-hide_banner".into(),
                "-nostats".into(),
                "-progress".into(),
                "pipe:1".into(),
                "-y".into(),
                "-i".into(),
                src_mkv.to_string_lossy().into_owned(),
                "-vn".into(),
                "-c:a".into(),
                codec.into(),
                "-f".into(),
                ext.into(),
                part_a.to_string_lossy().into_owned(),
            ];
            run_ffmpeg(
                RunOptions {
                    ffmpeg_path: ffmpeg,
                    args: &args,
                    part_path: &part_a,
                    final_path: &out_a,
                    cancel: Arc::new(AtomicBool::new(false)),
                    low_priority: true,
                },
                |_| {},
            )
            .unwrap();
            assert!(out_a.is_file() && !part_a.exists());
        }
    }

    fn assert_cancel_cleans_part(ffmpeg: &Path, dir: &Path) {
        let out_c = dir.join("cancel.mp4");
        let part_c = dir.join("cancel.mp4.part");
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let flag_clone = Arc::clone(&cancel_flag);
        let args_c = vec![
            "-hide_banner".into(),
            "-nostats".into(),
            "-progress".into(),
            "pipe:1".into(),
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc=duration=120:size=1280x720:rate=30".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "medium".into(),
            "-f".into(),
            "mp4".into(),
            part_c.to_string_lossy().into_owned(),
        ];
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag_clone.store(true, Ordering::SeqCst);
        });
        let res = run_ffmpeg(
            RunOptions {
                ffmpeg_path: ffmpeg,
                args: &args_c,
                part_path: &part_c,
                final_path: &out_c,
                cancel: cancel_flag,
                low_priority: true,
            },
            |_| {},
        );
        assert_eq!(res, Err(FfmpegError::Canceled));
        assert!(!part_c.exists() && !out_c.exists());
    }

    #[test]
    #[ignore = "membutuhkan binary ffmpeg & ffprobe di vendor/ffmpeg atau PATH"]
    fn integration_all_video_and_audio_presets() {
        use crate::domain::convert::{
            HwEncoder, PresetCategory, SubtitleHandling,
            command_builder::{ConvertRequest, build_ffmpeg_args},
            preset::builtin_presets,
        };
        let paths = locate_ffmpeg_paths(None).unwrap();
        let dir = std::env::temp_dir().join("mplay_preset_matrix");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src_mkv = generate_sample_mkv(&paths.ffmpeg, &dir);

        for p in builtin_presets() {
            if p.category == PresetCategory::Image {
                continue;
            }
            let out = dir.join(format!("{}.{}", p.id, p.params.container));
            let part = dir.join(format!("{}.{}.part", p.id, p.params.container));
            let req = ConvertRequest {
                input: src_mkv.clone(),
                output_final: out.clone(),
                output_part: part.clone(),
                params: p.params.clone(),
                hw_encoder: HwEncoder::None,
                subtitle: SubtitleHandling::None,
                overwrite_final: true,
            };
            let args = build_ffmpeg_args(&req).unwrap();
            let res = run_ffmpeg(
                RunOptions {
                    ffmpeg_path: &paths.ffmpeg,
                    args: &args,
                    part_path: &part,
                    final_path: &out,
                    cancel: Arc::new(AtomicBool::new(false)),
                    low_priority: true,
                },
                |_| {},
            );
            assert!(
                res.is_ok() && out.is_file() && !part.exists(),
                "preset {} gagal: {res:?}",
                p.id
            );
            eprintln!("[OK] preset {} -> {}", p.id, out.display());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
