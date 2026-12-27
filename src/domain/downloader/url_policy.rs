//! Validasi URL ketat (anti-SSRF loopback/skema berbahaya), sanitasi nama berkas, dan pemilihan engine.

use super::task::DownloadError;

const MAX_FILENAME_CHARS: usize = 160;
const RESERVED_WIN_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Memvalidasi URL unduhan: hanya mengizinkan `http://` dan `https://`, serta menolak target loopback lokal.
pub fn validate_download_url(raw: &str) -> Result<String, DownloadError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DownloadError::InvalidUrl("URL kosong".into()));
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return Err(DownloadError::InvalidUrl(
            "hanya protokol http:// dan https:// yang diizinkan".into(),
        ));
    };

    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_part = host_port.rsplit('@').next().unwrap_or(host_port);
    let host = if host_part.starts_with('[') {
        host_part
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or("")
    } else {
        host_part.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(DownloadError::InvalidUrl(
            "nama host URL tidak valid".into(),
        ));
    }
    if matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1") {
        return Err(DownloadError::InvalidUrl(
            "host loopback lokal tidak diperbolehkan sebagai target unduhan".into(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Menentukan apakah URL sebaiknya diproses lewat `yt-dlp`/stream grabber alih-alih HTTP langsung.
#[must_use]
pub fn should_use_ytdlp_for_url(url: &str, quality_preset: Option<&str>) -> bool {
    let lower = url.to_ascii_lowercase();
    let clean_path = lower.split(['?', '#']).next().unwrap_or(&lower);
    if clean_path.ends_with(".m3u8") || clean_path.ends_with(".mpd") {
        return true;
    }
    if quality_preset.is_some_and(|q| {
        let qt = q.trim();
        !qt.is_empty() && !qt.eq_ignore_ascii_case("direct")
    }) {
        return true;
    }
    [
        "youtube.com/",
        "youtu.be/",
        "vimeo.com/",
        "dailymotion.com/",
        "twitch.tv/",
        "tiktok.com/",
        "bilibili.com/",
    ]
    .iter()
    .any(|h| lower.contains(h))
}

/// Menyimpulkan nama berkas dari `Content-Disposition` atau segmen path URL secara aman.
#[must_use]
pub fn infer_filename_from_headers_or_url(
    url: &str,
    content_disposition: Option<&str>,
    fallback_ext: Option<&str>,
) -> String {
    if let Some(cd) = content_disposition
        && let Some(raw_name) = parse_content_disposition_filename(cd)
    {
        return sanitize_filename_strict(&raw_name, fallback_ext);
    }

    let path_only = url.split(['?', '#']).next().unwrap_or(url);
    let last_seg = path_only.rsplit('/').next().unwrap_or("");
    let decoded = percent_decode_lossy(last_seg);
    sanitize_filename_strict(&decoded, fallback_ext)
}

/// Membersihkan nama berkas agar bebas dari *path traversal*, karakter terlarang Windows, dan nama perangkat OS.
#[must_use]
pub fn sanitize_filename_strict(raw: &str, fallback_ext: Option<&str>) -> String {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    let mut cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    cleaned = cleaned.trim_matches([' ', '.']).to_string();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }

    if cleaned.is_empty() {
        cleaned = "unduhan_mplay".into();
    }

    let stem_upper = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    if RESERVED_WIN_NAMES.contains(&stem_upper.as_str()) {
        cleaned = format!("file_{cleaned}");
    }

    if let Some(ext) = fallback_ext.map(str::trim).filter(|e| !e.is_empty()) {
        let ext_clean = ext.trim_start_matches('.');
        if !cleaned.contains('.') && !ext_clean.is_empty() {
            cleaned.push('.');
            cleaned.push_str(ext_clean);
        }
    }

    if cleaned.chars().count() > MAX_FILENAME_CHARS {
        let truncated: String = cleaned.chars().take(MAX_FILENAME_CHARS).collect();
        return truncated.trim_matches([' ', '.']).to_string();
    }
    cleaned
}

fn parse_content_disposition_filename(header: &str) -> Option<String> {
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed
            .strip_prefix("filename*=")
            .or_else(|| trimmed.strip_prefix("FILENAME*="))
        {
            let after_charset = val.split("''").nth(1).unwrap_or(val);
            let stripped = after_charset.trim_matches('"');
            let decoded = percent_decode_lossy(stripped);
            if !decoded.trim().is_empty() {
                return Some(decoded);
            }
        }
        if let Some(val) = trimmed
            .strip_prefix("filename=")
            .or_else(|| trimmed.strip_prefix("FILENAME="))
        {
            let stripped = val.trim_matches('"').trim();
            if !stripped.is_empty() {
                return Some(stripped.to_string());
            }
        }
    }
    None
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_schemes_and_loopback_urls() {
        assert!(validate_download_url("").is_err());
        assert!(validate_download_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_download_url("javascript:alert(1)").is_err());
        assert!(validate_download_url("http://127.0.0.1:47831/api/bridge").is_err());
        assert!(validate_download_url("http://localhost:8080/test.mp4").is_err());
        assert_eq!(
            validate_download_url("  https://cdn.example.com/video.mp4  ").unwrap(),
            "https://cdn.example.com/video.mp4"
        );
    }

    #[test]
    fn sanitizes_traversal_reserved_windows_names_and_headers() {
        assert_eq!(
            sanitize_filename_strict("../../evil<path>:name?.mp4", None),
            "evil_path__name_.mp4"
        );
        assert_eq!(sanitize_filename_strict("CON.txt", None), "file_CON.txt");
        assert_eq!(
            infer_filename_from_headers_or_url(
                "https://cdn.example.com/dl?id=123",
                Some("attachment; filename*=UTF-8''Film%20Baru%20(1080p).mp4"),
                None
            ),
            "Film Baru (1080p).mp4"
        );
        assert!(should_use_ytdlp_for_url(
            "https://cdn.example.com/live/master.m3u8?t=1",
            None
        ));
        assert!(!should_use_ytdlp_for_url(
            "https://cdn.example.com/files/archive.zip",
            None
        ));
    }
}
