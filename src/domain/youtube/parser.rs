//! Parser murni URL, query pencarian, konversi RSS channel, dan pemformat label YouTube.

use super::models::YoutubeError;

const RSS_FEED_PREFIX: &str = "https://www.youtube.com/feeds/videos.xml?channel_id=";

/// Hasil klasifikasi masukan pengguna pada kotak cari / tempel URL YouTube.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YoutubeInputKind {
    SearchQuery(String),
    VideoUrl {
        video_id: Option<String>,
        url: String,
    },
    PlaylistUrl {
        playlist_id: String,
        url: String,
    },
    ChannelUrl {
        channel_id: Option<String>,
        handle: Option<String>,
        url: String,
    },
}

/// Membedakan apakah input berupa URL YouTube (video/playlist/channel) atau kata kunci pencarian.
pub fn parse_youtube_input(raw: &str) -> Result<YoutubeInputKind, YoutubeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(YoutubeError::InvalidUrl("masukan kosong".into()));
    }
    if !looks_like_url(trimmed) {
        return Ok(YoutubeInputKind::SearchQuery(trimmed.to_string()));
    }

    let normalized = normalize_url(trimmed);
    let Some(host) = extract_host(&normalized) else {
        return Err(YoutubeError::InvalidUrl(trimmed.to_string()));
    };
    if !is_youtube_host(&host) {
        return Err(YoutubeError::InvalidUrl(format!(
            "domain bukan YouTube ({host})"
        )));
    }

    if let Some(video_id) = extract_video_id(&normalized) {
        return Ok(YoutubeInputKind::VideoUrl {
            video_id: Some(video_id),
            url: normalized,
        });
    }
    if let Some(playlist_id) = extract_playlist_only_id(&normalized) {
        return Ok(YoutubeInputKind::PlaylistUrl {
            playlist_id,
            url: normalized,
        });
    }
    if let Some(channel_id) = extract_channel_id(&normalized) {
        return Ok(YoutubeInputKind::ChannelUrl {
            channel_id: Some(channel_id),
            handle: None,
            url: normalized,
        });
    }
    if let Some(handle) = extract_channel_handle(&normalized) {
        return Ok(YoutubeInputKind::ChannelUrl {
            channel_id: None,
            handle: Some(handle),
            url: normalized,
        });
    }

    Err(YoutubeError::InvalidUrl(trimmed.to_string()))
}

/// Mengekstrak ID video 11-karakter dari tautan `watch?v=`, `youtu.be/`, `/shorts/`, `/live/`, `/embed/`.
#[must_use]
pub fn extract_video_id(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if let Some(pos) = lower.find("youtu.be/") {
        let rest = &url[pos + "youtu.be/".len()..];
        let candidate = trim_id_segment(rest);
        if is_valid_video_id(candidate) {
            return Some(candidate.to_string());
        }
    }

    for marker in ["/shorts/", "/live/", "/embed/", "/v/"] {
        if let Some(pos) = lower.find(marker) {
            let rest = &url[pos + marker.len()..];
            let candidate = trim_id_segment(rest);
            if is_valid_video_id(candidate) {
                return Some(candidate.to_string());
            }
        }
    }

    if let Some(query_val) = extract_query_param(url, "v")
        && is_valid_video_id(query_val)
    {
        return Some(query_val.to_string());
    }
    None
}

/// Mengekstrak ID channel (`UC...`) dari tautan `/channel/UC...` atau parameter `?channel_id=UC...`.
#[must_use]
pub fn extract_channel_id(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if let Some(pos) = lower.find("/channel/") {
        let rest = &url[pos + "/channel/".len()..];
        let candidate = trim_id_segment(rest);
        if is_valid_channel_id(candidate) {
            return Some(candidate.to_string());
        }
    }
    if let Some(param) = extract_query_param(url, "channel_id")
        && is_valid_channel_id(param)
    {
        return Some(param.to_string());
    }
    None
}

/// Membangun URL feed Atom RSS resmi YouTube dari `channel_id`.
pub fn channel_rss_url(channel_id: &str) -> Result<String, YoutubeError> {
    let clean = channel_id.trim();
    if !is_valid_channel_id(clean) {
        return Err(YoutubeError::InvalidUrl(format!(
            "ID channel tidak valid: {channel_id}"
        )));
    }
    Ok(format!("{RSS_FEED_PREFIX}{clean}"))
}

/// Memformat durasi detik menjadi `MM:SS` atau `HH:MM:SS`.
#[must_use]
pub fn format_duration_secs(secs: u64) -> String {
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        format!("{mins:02}:{rem:02}")
    }
}

/// Memformat jumlah tontonan ringkas berbahasa Indonesia.
#[must_use]
pub fn format_view_count(views: u64) -> String {
    if views >= 1_000_000_000 {
        format!("{:.1} M x ditonton", views as f64 / 1_000_000_000.0)
    } else if views >= 1_000_000 {
        format!("{:.1} jt x ditonton", views as f64 / 1_000_000.0)
    } else if views >= 1_000 {
        format!("{:.1} rb x ditonton", views as f64 / 1_000.0)
    } else {
        format!("{views} x ditonton")
    }
}

/// Membersihkan judul video agar aman menjadi nama berkas di Windows/macOS/Linux.
#[must_use]
pub fn sanitize_download_filename(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.');
    if trimmed.is_empty() {
        "youtube_media".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

fn looks_like_url(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("youtube.com/")
        || lower.starts_with("www.youtube.com/")
        || lower.starts_with("m.youtube.com/")
        || lower.starts_with("music.youtube.com/")
        || lower.starts_with("youtu.be/")
}

fn normalize_url(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    }
}

fn extract_host(url: &str) -> Option<String> {
    let (_, after_scheme) = url.split_once("://")?;
    let host_port = after_scheme.split(['/', '?', '#']).next()?;
    let host = host_port.split('@').next_back()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

fn is_youtube_host(host: &str) -> bool {
    matches!(
        host,
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtu.be"
            | "www.youtu.be"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com"
    )
}

fn extract_playlist_only_id(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if !lower.contains("/playlist") {
        return None;
    }
    let list_id = extract_query_param(url, "list")?;
    let clean = trim_id_segment(list_id);
    (!clean.is_empty()).then(|| clean.to_string())
}

fn extract_channel_handle(url: &str) -> Option<String> {
    let (_, after_scheme) = url.split_once("://")?;
    let path = after_scheme.split_once('/')?.1;
    let first_seg = path.split(['/', '?', '#']).next()?;
    if let Some(handle) = first_seg.strip_prefix('@')
        && !handle.is_empty()
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Some(format!("@{handle}"));
    }
    None
}

fn extract_query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

fn trim_id_segment(raw: &str) -> &str {
    raw.split(['/', '?', '&', '#']).next().unwrap_or("")
}

fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_valid_channel_id(id: &str) -> bool {
    id.len() >= 12
        && id.starts_with("UC")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
