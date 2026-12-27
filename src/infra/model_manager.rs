//! Manajer model lokal Whisper (Plan 17): unduh dengan `Range` resume, verifikasi SHA-256,
//! penulisan `.part` atomik, import manual `.bin`, hapus model, dan kalkulasi ruang disk.

use std::{
    fs::{self, File, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use reqwest::{blocking::Client, header::RANGE};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::domain::subtitle::model_catalog::WhisperModelSpec;

const DOWNLOAD_TIMEOUT_SECS: u64 = 600;
const CHUNK_BYTES: usize = 64 * 1024;
const HASH_READ_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadEvent {
    Progress { done: u64, total: u64 },
    Installing,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ModelError {
    #[error("berkas model tidak ditemukan: {0}")]
    NotFound(String),
    #[error("checksum SHA-256 tidak cocok (diharapkan {expected}, didapat {actual})")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("unduhan model dibatalkan")]
    Canceled,
    #[error("gagal mengunduh model: {0}")]
    Network(String),
    #[error("gagal mengakses berkas model: {0}")]
    Io(String),
}

/// Menghitung digest SHA-256 (hex huruf kecil) dari berkas secara streaming.
pub fn compute_sha256(path: &Path) -> Result<String, ModelError> {
    let file = File::open(path).map_err(|e| ModelError::Io(e.to_string()))?;
    let mut reader = BufReader::with_capacity(HASH_READ_BYTES, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_READ_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| ModelError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format_sha256(hasher))
}

fn format_sha256(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn check_digest_or_remove(
    path: &Path,
    actual: String,
    expected_hex: &str,
) -> Result<String, ModelError> {
    if !expected_hex.trim().is_empty() && !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        let _ = fs::remove_file(path);
        return Err(ModelError::ChecksumMismatch {
            expected: expected_hex.trim().to_ascii_lowercase(),
            actual,
        });
    }
    Ok(actual)
}

/// Memverifikasi berkas terhadap checksum SHA-256 yang diharapkan; hapus berkas bila tidak cocok.
pub fn verify_sha256_or_remove(path: &Path, expected_hex: &str) -> Result<String, ModelError> {
    let actual = compute_sha256(path)?;
    check_digest_or_remove(path, actual, expected_hex)
}

/// Mengunduh model Whisper ke `models_dir/<file_name>.part` dengan dukungan `Range` resume
/// lalu melakukan atomic rename setelah verifikasi SHA-256 berhasil.
pub fn download_model(
    spec: &WhisperModelSpec,
    models_dir: &Path,
    cancel: Arc<AtomicBool>,
    mut on_event: impl FnMut(DownloadEvent),
) -> Result<(PathBuf, String), ModelError> {
    fs::create_dir_all(models_dir).map_err(|e| ModelError::Io(e.to_string()))?;
    let final_path = models_dir.join(spec.file_name);
    let part_path = models_dir.join(format!("{}.part", spec.file_name));

    let existing = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    let client = Client::builder()
        .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECS))
        .build()
        .map_err(|e| ModelError::Network(e.to_string()))?;

    let mut req = client.get(spec.download_url);
    if existing > 0 {
        req = req.header(RANGE, format!("bytes={existing}-"));
    }
    let mut resp = req.send().map_err(|e| ModelError::Network(e.to_string()))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(ModelError::Network(format!("HTTP {}", status.as_u16())));
    }

    let resuming = status.as_u16() == 206 && existing > 0;
    let total = resp
        .content_length()
        .map(|len| if resuming { existing + len } else { len })
        .unwrap_or(u64::from(spec.approx_size_mb) * 1024 * 1024);

    let mut file = if resuming {
        OpenOptions::new().append(true).open(&part_path)
    } else {
        File::create(&part_path)
    }
    .map_err(|e| ModelError::Io(e.to_string()))?;

    let mut done = if resuming { existing } else { 0 };
    // Hitung SHA-256 langsung saat streaming unduhan baru agar file multi-GB tidak dibaca ulang.
    let mut live_hasher = (!resuming).then(Sha256::new);
    let mut buf = [0u8; CHUNK_BYTES];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(ModelError::Canceled);
        }
        let n = resp
            .read(&mut buf)
            .map_err(|e| ModelError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| ModelError::Io(e.to_string()))?;
        if let Some(ref mut hasher) = live_hasher {
            hasher.update(&buf[..n]);
        }
        done += u64::try_from(n).unwrap_or(0);
        on_event(DownloadEvent::Progress { done, total });
    }
    drop(file);

    on_event(DownloadEvent::Installing);
    let sha = match live_hasher {
        Some(hasher) => {
            check_digest_or_remove(&part_path, format_sha256(hasher), spec.sha256_hint)?
        }
        None => verify_sha256_or_remove(&part_path, spec.sha256_hint)?,
    };
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path).map_err(|e| ModelError::Io(e.to_string()))?;
    Ok((final_path, sha))
}

/// Mengimpor file model lokal `.bin` dan menghitung checksum SHA-256.
pub fn import_local_model(src: &Path) -> Result<(u64, String), ModelError> {
    if !src.is_file() {
        return Err(ModelError::NotFound(src.display().to_string()));
    }
    let size = fs::metadata(src)
        .map_err(|e| ModelError::Io(e.to_string()))?
        .len();
    let sha = compute_sha256(src)?;
    Ok((size, sha))
}

/// Menghitung total ruang disk (byte) yang dipakai seluruh file model di `models_dir`.
#[must_use]
pub fn total_models_disk_bytes(models_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(models_dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_sha256_and_removes_mismatched_part_file() {
        let dir = std::env::temp_dir().join(format!("mplay_model_mgr_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p = dir.join("tiny.bin.part");
        fs::write(&p, b"hello").unwrap();
        let expected = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert_eq!(verify_sha256_or_remove(&p, expected).unwrap(), expected);
        assert!(p.is_file());

        let (sz, sha) = import_local_model(&p).unwrap();
        assert_eq!(sz, 5);
        assert_eq!(sha, expected);
        assert_eq!(total_models_disk_bytes(&dir), 5);

        let err = verify_sha256_or_remove(&p, "0000");
        assert!(matches!(err, Err(ModelError::ChecksumMismatch { .. })));
        assert!(!p.exists(), "file .part rusak harus dihapus");
        let _ = fs::remove_dir_all(&dir);
    }
}
