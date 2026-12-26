//! Pemeriksa rilis terbaru GitHub, pengunduh installer Windows x64, dan peluncur pembaruan.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use reqwest::{
    blocking::Client,
    header::{ACCEPT, USER_AGENT},
};

use crate::domain::app_update::{
    AppReleaseInfo, GITHUB_LATEST_RELEASE_API, ReleaseAssetInfo, parse_github_latest_release,
};

use super::model_manager::{ModelError, verify_sha256_or_remove};

const CHECK_TIMEOUT_SECS: u64 = 15;
const DOWNLOAD_TIMEOUT_SECS: u64 = 600;
const CHUNK_BYTES: usize = 64 * 1024;

/// Memeriksa rilis aplikasi terbaru MPlay dari GitHub Releases API.
pub fn check_latest_release() -> Result<AppReleaseInfo, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(CHECK_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("gagal membuat HTTP client: {e}"))?;
    let ua = format!("MPlay/{}", env!("CARGO_PKG_VERSION"));
    let resp = client
        .get(GITHUB_LATEST_RELEASE_API)
        .header(USER_AGENT, ua)
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .map_err(|e| format!("gagal menghubungi GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status().as_u16()));
    }
    let body = resp
        .text()
        .map_err(|e| format!("gagal membaca respons GitHub: {e}"))?;
    parse_github_latest_release(&body)
}

/// Mengunduh berkas installer update ke `updates_dir` dengan verifikasi SHA-256 bila tersedia.
pub fn download_installer(
    asset: &ReleaseAssetInfo,
    updates_dir: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    fs::create_dir_all(updates_dir).map_err(|e| format!("gagal menyiapkan folder update: {e}"))?;
    let part_path = updates_dir.join(format!("{}.part", asset.name));
    let final_path = updates_dir.join(&asset.name);

    let client = Client::builder()
        .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECS))
        .build()
        .map_err(|e| format!("gagal membuat HTTP client: {e}"))?;
    let ua = format!("MPlay/{}", env!("CARGO_PKG_VERSION"));
    let mut resp = client
        .get(&asset.download_url)
        .header(USER_AGENT, ua)
        .send()
        .map_err(|e| format!("gagal mengunduh installer: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("gagal mengunduh (HTTP {})", resp.status().as_u16()));
    }

    let total = resp.content_length().unwrap_or(asset.size_bytes);
    let mut file =
        File::create(&part_path).map_err(|e| format!("gagal membuat berkas sementara: {e}"))?;
    let mut downloaded = 0u64;
    let mut buf = [0u8; CHUNK_BYTES];
    on_progress(0, total);

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&part_path);
            return Err("unduhan update dibatalkan".into());
        }
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("gagal membaca unduhan: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("gagal menulis berkas update: {e}"))?;
        downloaded += n as u64;
        on_progress(downloaded, total);
    }
    file.flush()
        .map_err(|e| format!("gagal menyelesaikan tulis berkas: {e}"))?;
    drop(file);

    if let Some(expected) = asset.sha256.as_deref()
        && let Err(err) = verify_sha256_or_remove(&part_path, expected)
    {
        return Err(match err {
            ModelError::ChecksumMismatch { expected, actual } => {
                format!("checksum installer tidak cocok (diharapkan {expected}, didapat {actual})")
            }
            other => other.to_string(),
        });
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| format!("gagal menyimpan installer: {e}"))?;
    Ok(final_path)
}

/// Menjalankan installer Windows yang telah diunduh agar pengguna dapat memasang versi baru.
pub fn launch_installer(installer_path: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("pemasang otomatis saat ini hanya tersedia untuk Windows x64".into());
    }
    if !installer_path.is_file() {
        return Err(format!(
            "berkas installer tidak ditemukan: {}",
            installer_path.display()
        ));
    }
    Command::new(installer_path)
        .spawn()
        .map_err(|e| format!("gagal menjalankan installer: {e}"))?;
    Ok(())
}
