//! Pengunduh awal, verifikasi SHA-256, ekstraksi arsip, dan import manual sidecar runtime
//! (`libmpv-2.dll`, `ffmpeg`/`ffprobe`, `whisper-cli` + DLL, `yt-dlp`) tanpa membundel file model Whisper.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use reqwest::{blocking::Client, header::RANGE};

use crate::domain::runtime_setup::{
    EngineInstallStatus, EngineKind, EnginePackageSpec, EngineSetupError, WhisperAcceleration,
    classify_gpu_for_whisper, expected_manual_filename, spec_for_kind_and_gpu,
};

use super::{
    ffmpeg::{self, locate_ffmpeg_paths},
    hardware_probe::detect_hardware_profile,
    llama_translate::{self, locate_llama_server},
    model_manager,
    mpv::{self, locate_libmpv_dll},
    whisper::{self, locate_whisper_cli},
    youtube::{self, locate_ytdlp_binary},
};

const DOWNLOAD_TIMEOUT_SECS: u64 = 900;
const CHUNK_BYTES: usize = 64 * 1024;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Mendaftarkan direktori managed sidecar di `AppPaths.bin_dir` ke seluruh resolver modul.
pub fn register_managed_bin_dirs(bin_dir: &Path) {
    mpv::set_managed_mpv_dir(bin_dir.join(EngineKind::LibMpv.subdir_name()));
    ffmpeg::set_managed_ffmpeg_dir(bin_dir.join(EngineKind::Ffmpeg.subdir_name()));
    whisper::set_managed_whisper_dir(bin_dir.join(EngineKind::WhisperCli.subdir_name()));
    llama_translate::set_managed_llama_dir(bin_dir.join(EngineKind::LlamaServer.subdir_name()));
    youtube::set_managed_ytdlp_dir(bin_dir.join(EngineKind::YtDlp.subdir_name()));
}

#[must_use]
pub fn detect_engine_status(
    kind: EngineKind,
    custom_ffmpeg_dir: Option<&Path>,
) -> EngineInstallStatus {
    match kind {
        EngineKind::LibMpv => match locate_libmpv_dll() {
            Some(p) => EngineInstallStatus::Available(p.display().to_string()),
            None => EngineInstallStatus::Missing,
        },
        EngineKind::Ffmpeg => match locate_ffmpeg_paths(custom_ffmpeg_dir) {
            Ok(p) => EngineInstallStatus::Available(p.ffmpeg.display().to_string()),
            Err(_) => EngineInstallStatus::Missing,
        },
        EngineKind::WhisperCli => detect_gpu_capable_status(locate_whisper_cli()),
        EngineKind::LlamaServer => detect_gpu_capable_status(locate_llama_server()),
        EngineKind::YtDlp => match locate_ytdlp_binary() {
            Some(p) => EngineInstallStatus::Available(p.display().to_string()),
            None => EngineInstallStatus::Missing,
        },
    }
}

fn detect_gpu_capable_status(bin: Option<PathBuf>) -> EngineInstallStatus {
    let Some(p) = bin else {
        return EngineInstallStatus::Missing;
    };
    let hw = detect_hardware_profile(p.parent());
    if hw.sidecar_gpu_backend.is_none()
        && classify_gpu_for_whisper(hw.gpu_name.as_deref()) == WhisperAcceleration::Vulkan
    {
        let gpu = hw.gpu_name.unwrap_or_else(|| "GPU Vulkan".into());
        EngineInstallStatus::NeedsGpuUpgrade(gpu)
    } else {
        EngineInstallStatus::Available(p.display().to_string())
    }
}

/// Mengunduh arsip komponen runtime dengan `Range` resume, memverifikasi SHA-256, mengekstrak
/// berkas biner yang dibutuhkan, lalu mendaftarkannya secara atomik di `bin_dir`.
pub fn download_and_install_engine(
    kind: EngineKind,
    bin_dir: &Path,
    cancel: Arc<AtomicBool>,
    mut on_stage: impl FnMut(EngineInstallStatus),
) -> Result<String, EngineSetupError> {
    if !cfg!(windows) {
        return Err(EngineSetupError::UnsupportedPlatform);
    }
    let gpu_name = if matches!(kind, EngineKind::WhisperCli | EngineKind::LlamaServer) {
        detect_hardware_profile(None).gpu_name
    } else {
        None
    };
    let spec = spec_for_kind_and_gpu(kind, gpu_name.as_deref());
    let target_dir = bin_dir.join(kind.subdir_name());
    fs::create_dir_all(&target_dir).map_err(|e| EngineSetupError::Io(e.to_string()))?;

    let archive_path = target_dir.join(spec.archive_name);
    let part_path = target_dir.join(format!("{}.part", spec.archive_name));
    download_archive(spec, &part_path, &cancel, &mut on_stage)?;

    // Verifikasi SHA-256 pada berkas .part sebelum mengganti biner yang sudah terpasang.
    on_stage(EngineInstallStatus::Verifying);
    if let Err(err) = model_manager::verify_sha256_or_remove(&part_path, spec.sha256) {
        return Err(match err {
            model_manager::ModelError::ChecksumMismatch { expected, actual } => {
                EngineSetupError::ChecksumMismatch { expected, actual }
            }
            other => EngineSetupError::Io(other.to_string()),
        });
    }

    if archive_path.exists() {
        let _ = fs::remove_file(&archive_path);
    }
    fs::rename(&part_path, &archive_path).map_err(|e| EngineSetupError::Io(e.to_string()))?;

    let installed_main = if is_archive_file(spec.archive_name) {
        on_stage(EngineInstallStatus::Extracting);
        let main = extract_engine_files(kind, &archive_path, &target_dir)?;
        let _ = fs::remove_file(&archive_path);
        main
    } else {
        archive_path
    };
    register_managed_bin_dirs(bin_dir);
    let location = installed_main.display().to_string();
    on_stage(EngineInstallStatus::Available(location.clone()));
    Ok(location)
}

fn is_archive_file(name: &str) -> bool {
    name.ends_with(".zip") || name.ends_with(".7z")
}

/// Mengimpor manual biner lokal yang dipilih pengguna ke `bin_dir/<subdir>`.
pub fn import_local_engine(
    kind: EngineKind,
    source_file: &Path,
    bin_dir: &Path,
) -> Result<PathBuf, EngineSetupError> {
    if !source_file.is_file() {
        return Err(EngineSetupError::InvalidManualFile(
            source_file.display().to_string(),
        ));
    }
    let expected = expected_manual_filename(kind);
    let file_name = source_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !file_name.eq_ignore_ascii_case(expected) {
        return Err(EngineSetupError::InvalidManualFile(format!(
            "harus memilih {expected}, bukan {file_name}"
        )));
    }
    let target_dir = bin_dir.join(kind.subdir_name());
    fs::create_dir_all(&target_dir).map_err(|e| EngineSetupError::Io(e.to_string()))?;
    let dest = target_dir.join(file_name);
    fs::copy(source_file, &dest).map_err(|e| EngineSetupError::Io(e.to_string()))?;

    if let Some(src_dir) = source_file.parent() {
        copy_companion_files(kind, src_dir, &target_dir)?;
    }
    register_managed_bin_dirs(bin_dir);
    Ok(dest)
}

fn copy_companion_files(
    kind: EngineKind,
    src_dir: &Path,
    target_dir: &Path,
) -> Result<(), EngineSetupError> {
    match kind {
        EngineKind::LibMpv | EngineKind::YtDlp => Ok(()),
        EngineKind::Ffmpeg => {
            let probe_name = if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            };
            let src_probe = src_dir.join(probe_name);
            if src_probe.is_file() {
                fs::copy(&src_probe, target_dir.join(probe_name))
                    .map_err(|e| EngineSetupError::Io(e.to_string()))?;
            }
            Ok(())
        }
        EngineKind::WhisperCli | EngineKind::LlamaServer => {
            let server_name = if cfg!(windows) {
                "whisper-server.exe"
            } else {
                "whisper-server"
            };
            let entries = fs::read_dir(src_dir).map_err(|e| EngineSetupError::Io(e.to_string()))?;
            for entry in entries.filter_map(Result::ok) {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let is_lib = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("dll") || e.eq_ignore_ascii_case("so"));
                let is_server = kind == EngineKind::WhisperCli
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case(server_name));
                if (is_lib || is_server)
                    && let Some(name) = p.file_name()
                {
                    fs::copy(&p, target_dir.join(name))
                        .map_err(|e| EngineSetupError::Io(e.to_string()))?;
                }
            }
            Ok(())
        }
    }
}

fn download_archive(
    spec: &EnginePackageSpec,
    part_path: &Path,
    cancel: &AtomicBool,
    on_stage: &mut impl FnMut(EngineInstallStatus),
) -> Result<(), EngineSetupError> {
    let existing = fs::metadata(part_path).map(|m| m.len()).unwrap_or(0);
    let client = Client::builder()
        .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECS))
        .build()
        .map_err(|e| EngineSetupError::Network(e.to_string()))?;

    let mut req = client.get(spec.download_url);
    if existing > 0 {
        req = req.header(RANGE, format!("bytes={existing}-"));
    }
    let mut resp = req
        .send()
        .map_err(|e| EngineSetupError::Network(e.to_string()))?;
    let status = resp.status();
    if status.as_u16() == 416 && existing >= spec.approx_size_bytes {
        on_stage(EngineInstallStatus::Downloading {
            downloaded: existing,
            total: existing,
        });
        return Ok(());
    }
    if !status.is_success() {
        return Err(EngineSetupError::Network(format!(
            "HTTP {}",
            status.as_u16()
        )));
    }

    let resuming = status.as_u16() == 206 && existing > 0;
    let total = resp
        .content_length()
        .map(|len| if resuming { existing + len } else { len })
        .unwrap_or(spec.approx_size_bytes);
    let mut file = if resuming {
        OpenOptions::new().append(true).open(part_path)
    } else {
        File::create(part_path)
    }
    .map_err(|e| EngineSetupError::Io(e.to_string()))?;

    let mut downloaded = if resuming { existing } else { 0 };
    on_stage(EngineInstallStatus::Downloading { downloaded, total });

    let mut buf = [0u8; CHUNK_BYTES];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineSetupError::Canceled);
        }
        let n = resp
            .read(&mut buf)
            .map_err(|e| EngineSetupError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| EngineSetupError::Io(e.to_string()))?;
        downloaded += n as u64;
        on_stage(EngineInstallStatus::Downloading { downloaded, total });
    }
    file.flush()
        .map_err(|e| EngineSetupError::Io(e.to_string()))?;
    Ok(())
}

fn extract_engine_files(
    kind: EngineKind,
    archive_path: &Path,
    dest_dir: &Path,
) -> Result<PathBuf, EngineSetupError> {
    let staging = dest_dir.join("_extract_tmp");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| EngineSetupError::Io(e.to_string()))?;

    let mut cmd = Command::new("tar.exe");
    cmd.args(["-xf"])
        .arg(archive_path)
        .args(["-C"])
        .arg(&staging)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| EngineSetupError::Extract(format!("tar.exe gagal dijalankan: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let _ = fs::remove_dir_all(&staging);
        return Err(EngineSetupError::Extract(err));
    }

    let res = match kind {
        EngineKind::LibMpv => collect_single_file(&staging, dest_dir, "libmpv-2.dll"),
        EngineKind::Ffmpeg => {
            let ff = collect_single_file(&staging, dest_dir, "ffmpeg.exe")?;
            let _ = collect_single_file(&staging, dest_dir, "ffprobe.exe")?;
            Ok(ff)
        }
        EngineKind::WhisperCli => collect_whisper_files(&staging, dest_dir),
        EngineKind::LlamaServer => collect_llama_files(&staging, dest_dir),
        EngineKind::YtDlp => collect_single_file(&staging, dest_dir, "yt-dlp.exe"),
    };
    let _ = fs::remove_dir_all(&staging);
    res
}

fn collect_single_file(
    root: &Path,
    dest_dir: &Path,
    target_name: &str,
) -> Result<PathBuf, EngineSetupError> {
    let found = find_file_recursive(root, |p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
    })
    .into_iter()
    .next()
    .ok_or_else(|| EngineSetupError::Extract(format!("{target_name} tidak ditemukan di arsip")))?;

    let dest = dest_dir.join(target_name);
    fs::copy(&found, &dest).map_err(|e| EngineSetupError::Io(e.to_string()))?;
    Ok(dest)
}

fn collect_whisper_files(root: &Path, dest_dir: &Path) -> Result<PathBuf, EngineSetupError> {
    clear_stale_whisper_files(dest_dir);
    let cli = collect_single_file(root, dest_dir, "whisper-cli.exe")?;
    let _ = collect_single_file(root, dest_dir, "whisper-server.exe");
    copy_all_dlls(root, dest_dir);
    Ok(cli)
}

fn collect_llama_files(root: &Path, dest_dir: &Path) -> Result<PathBuf, EngineSetupError> {
    clear_stale_whisper_files(dest_dir);
    let server = collect_single_file(root, dest_dir, "llama-server.exe")?;
    copy_all_dlls(root, dest_dir);
    Ok(server)
}

fn copy_all_dlls(root: &Path, dest_dir: &Path) {
    let dlls = find_file_recursive(root, |p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
    });
    for dll in dlls {
        if let Some(name) = dll.file_name() {
            let _ = fs::copy(&dll, dest_dir.join(name));
        }
    }
}

fn clear_stale_whisper_files(dest_dir: &Path) {
    let Ok(entries) = fs::read_dir(dest_dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let is_old_bin = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dll") || e.eq_ignore_ascii_case("exe"));
        if is_old_bin {
            let _ = fs::remove_file(p);
        }
    }
}

fn find_file_recursive<F: FnMut(&Path) -> bool + Copy>(dir: &Path, mut pred: F) -> Vec<PathBuf> {
    let mut hits = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return hits;
    };
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        if p.is_dir() {
            hits.extend(find_file_recursive(&p, pred));
        } else if p.is_file() && pred(&p) {
            hits.push(p);
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_manual_filename_cleanly() {
        let tmp = std::env::temp_dir().join(format!("mplay_eng_imp_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let dummy = tmp.join("bukan_mpv.txt");
        fs::write(&dummy, b"test").unwrap();
        let err = import_local_engine(EngineKind::LibMpv, &dummy, &tmp).unwrap_err();
        assert!(matches!(err, EngineSetupError::InvalidManualFile(_)));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn manual_import_copies_ffmpeg_and_sibling_ffprobe() {
        let tmp = std::env::temp_dir().join(format!("mplay_ff_imp_{}", std::process::id()));
        let src = tmp.join("src");
        let bin = tmp.join("bin");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&src).unwrap();
        let ff_name = expected_manual_filename(EngineKind::Ffmpeg);
        let probe_name = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        fs::write(src.join(ff_name), b"ff").unwrap();
        fs::write(src.join(probe_name), b"fp").unwrap();

        let dest = import_local_engine(EngineKind::Ffmpeg, &src.join(ff_name), &bin).unwrap();
        assert!(dest.is_file());
        assert!(bin.join("ffmpeg").join(probe_name).is_file());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn recognizes_archive_vs_direct_binary() {
        assert!(is_archive_file("ffmpeg-9.1-essentials_build.zip"));
        assert!(is_archive_file("mpv-dev.7z"));
        assert!(!is_archive_file("yt-dlp.exe"));
    }

    #[test]
    fn manual_import_copies_whisper_dlls_and_server() {
        let tmp = std::env::temp_dir().join(format!("mplay_wh_imp_{}", std::process::id()));
        let src = tmp.join("src");
        let bin = tmp.join("bin");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&src).unwrap();
        let cli_name = expected_manual_filename(EngineKind::WhisperCli);
        let srv_name = if cfg!(windows) {
            "whisper-server.exe"
        } else {
            "whisper-server"
        };
        fs::write(src.join(cli_name), b"cli").unwrap();
        fs::write(src.join(srv_name), b"srv").unwrap();
        fs::write(src.join("ggml-vulkan.dll"), b"vk").unwrap();

        let dest = import_local_engine(EngineKind::WhisperCli, &src.join(cli_name), &bin).unwrap();
        assert!(dest.is_file());
        assert!(bin.join("whisper").join(srv_name).is_file());
        assert!(bin.join("whisper").join("ggml-vulkan.dll").is_file());
        let _ = fs::remove_dir_all(&tmp);
    }
}
