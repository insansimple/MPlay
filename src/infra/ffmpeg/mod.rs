//! Deteksi binary `ffmpeg` / `ffprobe`, flag proses tanpa konsol Windows, dan deteksi encoder HW (Plan 14).

pub mod probe;
pub mod runner;

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::RwLock,
};

use thiserror::Error;

use crate::domain::convert::HwEncoder;

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
pub(crate) const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
static MANAGED_FFMPEG_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_managed_ffmpeg_dir(dir: PathBuf) {
    if let Ok(mut g) = MANAGED_FFMPEG_DIR.write() {
        *g = Some(dir);
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FfmpegError {
    #[error(
        "binary {0} tidak ditemukan — atur di Pengaturan, taruh di vendor/ffmpeg, atau tambahkan ke PATH"
    )]
    BinaryNotFound(String),
    #[error("gagal menjalankan proses {0}: {1}")]
    SpawnFailed(String, String),
    #[error("proses {0} melebihi batas waktu")]
    Timeout(String),
    #[error("konversi dibatalkan oleh pengguna")]
    Canceled,
    #[error("proses ffmpeg gagal (kode {code:?}): {log}")]
    ProcessFailed { code: Option<i32>, log: String },
    #[error("gagal memproses output: {0}")]
    Io(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvailableHwEncoders {
    pub nvenc: bool,
    pub amf: bool,
    pub qsv: bool,
}

impl AvailableHwEncoders {
    #[must_use]
    pub fn pick_preferred(&self) -> HwEncoder {
        if self.nvenc {
            HwEncoder::Nvenc
        } else if self.qsv {
            HwEncoder::Qsv
        } else if self.amf {
            HwEncoder::Amf
        } else {
            HwEncoder::None
        }
    }
}

/// Mencari binary `ffmpeg` & `ffprobe` sesuai prioritas:
/// direktori kustom → samping exe (`vendor/ffmpeg`) → `PATH` sistem.
pub fn locate_ffmpeg_paths(custom_dir: Option<&Path>) -> Result<FfmpegPaths, FfmpegError> {
    let ffmpeg = find_binary(exe_name("ffmpeg"), custom_dir)
        .ok_or_else(|| FfmpegError::BinaryNotFound(exe_name("ffmpeg").into()))?;
    let ffprobe = find_binary(exe_name("ffprobe"), custom_dir)
        .ok_or_else(|| FfmpegError::BinaryNotFound(exe_name("ffprobe").into()))?;
    Ok(FfmpegPaths { ffmpeg, ffprobe })
}

fn find_binary(name: &str, custom_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = custom_dir {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for candidate in [
            exe_dir.join(name),
            exe_dir.join("vendor").join("ffmpeg").join(name),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(g) = MANAGED_FFMPEG_DIR.read()
        && let Some(dir) = g.as_ref()
    {
        let managed = dir.join(name);
        if managed.is_file() {
            return Some(managed);
        }
    }
    let cwd_vendor = PathBuf::from("vendor").join("ffmpeg").join(name);
    if cwd_vendor.is_file() {
        return Some(cwd_vendor);
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn exe_name(base: &str) -> &'static str {
    if cfg!(windows) {
        match base {
            "ffmpeg" => "ffmpeg.exe",
            "ffprobe" => "ffprobe.exe",
            _ => "binary.exe",
        }
    } else {
        match base {
            "ffmpeg" => "ffmpeg",
            "ffprobe" => "ffprobe",
            _ => "binary",
        }
    }
}

pub(crate) fn configure_command(cmd: &mut Command, low_priority: bool) {
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut flags = CREATE_NO_WINDOW;
        if low_priority {
            flags |= BELOW_NORMAL_PRIORITY_CLASS;
        }
        cmd.creation_flags(flags);
    }
    #[cfg(not(windows))]
    let _ = low_priority;
}

/// Membaca versi singkat FFmpeg (`ffmpeg -version`).
pub fn read_version(ffmpeg_path: &Path) -> Result<String, FfmpegError> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-version"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_command(&mut cmd, false);
    let out = cmd
        .output()
        .map_err(|err| FfmpegError::SpawnFailed("ffmpeg".into(), err.to_string()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().next().unwrap_or("ffmpeg").trim().to_string())
}

/// Mendeteksi ketersediaan encoder hardware dari output `ffmpeg -encoders`.
pub fn detect_hw_encoders(ffmpeg_path: &Path) -> Result<AvailableHwEncoders, FfmpegError> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args(["-hide_banner", "-encoders"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_command(&mut cmd, false);
    let out = cmd
        .output()
        .map_err(|err| FfmpegError::SpawnFailed("ffmpeg".into(), err.to_string()))?;
    Ok(parse_hw_encoders(&String::from_utf8_lossy(&out.stdout)))
}

#[must_use]
pub fn parse_hw_encoders(encoders_stdout: &str) -> AvailableHwEncoders {
    let lower = encoders_stdout.to_ascii_lowercase();
    AvailableHwEncoders {
        nvenc: lower.contains("_nvenc"),
        amf: lower.contains("_amf"),
        qsv: lower.contains("_qsv"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hw_encoders_and_picks_preferred() {
        let sample = " V..... h264_nvenc NVIDIA NVENC\n V..... hevc_qsv Intel QSV\n";
        let found = parse_hw_encoders(sample);
        assert!(found.nvenc);
        assert!(found.qsv);
        assert!(!found.amf);
        assert_eq!(found.pick_preferred(), HwEncoder::Nvenc);

        let none = parse_hw_encoders(" V..... libx264 H.264");
        assert_eq!(none.pick_preferred(), HwEncoder::None);
    }
}
