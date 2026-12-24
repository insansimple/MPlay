//! Cache logo channel di disk menggunakan nama berkas hash aman Windows + batas ukuran gambar (Plan 11).

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::http::HttpClient;

pub const MAX_LOGO_BYTES: usize = 2 * 1024 * 1024;

/// Menghasilkan nama file cache aman (hanya heksadesimal + ekstensi gambar tervalidasi)
/// tanpa karakter ilegal Windows (`\ / : * ? " < > |`).
#[must_use]
pub fn cache_filename_for_url(url: &str) -> String {
    let hash = fnv1a_64(url.as_bytes());
    let ext = extract_safe_image_ext(url);
    format!("logo-{hash:016x}.{ext}")
}

/// Mengambil path logo dari cache disk atau mengunduhnya via `HttpClient` dengan validasi ukuran & konten.
pub fn fetch_or_cached_logo(
    client: &HttpClient,
    cache_dir: &Path,
    logo_url: &str,
) -> Option<PathBuf> {
    if !logo_url.starts_with("http://") && !logo_url.starts_with("https://") {
        return None;
    }
    let path = cache_dir.join(cache_filename_for_url(logo_url));
    if path.is_file() {
        return Some(path);
    }
    let bytes = client
        .fetch_limited(logo_url, MAX_LOGO_BYTES, None, &[])
        .ok()?;
    if !is_likely_image_payload(&bytes) {
        return None;
    }
    if fs::create_dir_all(cache_dir).is_err() {
        return None;
    }
    let tmp = path.with_extension("part");
    if fs::write(&tmp, &bytes).is_err() {
        return None;
    }
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    Some(path)
}

#[must_use]
pub fn is_likely_image_payload(bytes: &[u8]) -> bool {
    if bytes.len() < 8 {
        return false;
    }
    // Tolak HTML/teks halaman error yang sering dikembalikan server dengan status 200.
    let head = &bytes[..bytes.len().min(64)];
    let lower = String::from_utf8_lossy(head).to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<html") {
        return false;
    }
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || lower.contains("<svg")
}

fn extract_safe_image_ext(url: &str) -> &'static str {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    let ext = base.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        "svg" => "svg",
        _ => "img",
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_safe_filenames_and_rejects_html_payloads() {
        let f1 = cache_filename_for_url("https://cdn.test/logos/tv:1?size=lg#top");
        assert!(f1.starts_with("logo-") && f1.ends_with(".img"));
        assert!(!f1.contains(':') && !f1.contains('?') && !f1.contains('/'));

        let f2 = cache_filename_for_url("https://cdn.test/tvri.PNG?v=2");
        assert!(f2.ends_with(".png"));

        assert!(is_likely_image_payload(&[
            0x89, b'P', b'N', b'G', 1, 2, 3, 4
        ]));
        assert!(is_likely_image_payload(&[
            0xFF, 0xD8, 0xFF, 0xE0, 0, 1, 2, 3
        ]));
        assert!(!is_likely_image_payload(
            b"<!DOCTYPE html><html>error</html>"
        ));
        assert!(!is_likely_image_payload(b"tiny"));
    }
}
