//! Eksekusi aman `ffprobe` berbasis array argumen dengan timeout (Plan 14).

use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::domain::convert::probe::{MediaProbeInfo, parse_ffprobe_json};

use super::{FfmpegError, configure_command};

const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Menjalankan `ffprobe -v quiet -print_format json -show_format -show_streams <path>`
/// menggunakan array argumen (tanpa shell) dengan batas waktu.
pub fn probe_media(
    ffprobe_path: &Path,
    target: &Path,
    timeout: Option<Duration>,
) -> Result<MediaProbeInfo, FfmpegError> {
    let mut cmd = Command::new(ffprobe_path);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ])
    .arg(target)
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    configure_command(&mut cmd, true);

    let mut child = cmd
        .spawn()
        .map_err(|err| FfmpegError::SpawnFailed("ffprobe".into(), err.to_string()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| FfmpegError::Io("stdout ffprobe tidak tersedia".into()))?;

    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout.unwrap_or(DEFAULT_PROBE_TIMEOUT);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().unwrap_or_default();
                if !status.success() {
                    return Err(FfmpegError::ProcessFailed {
                        code: status.code(),
                        log: "ffprobe gagal membaca metadata berkas".into(),
                    });
                }
                let text = String::from_utf8_lossy(&bytes);
                return parse_ffprobe_json(&text).map_err(|e| FfmpegError::Io(e.to_string()));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(FfmpegError::Timeout("ffprobe".into()));
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(FfmpegError::Io(err.to_string()));
            }
        }
    }
}
