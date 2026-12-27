//! Parser playlist M3U/M3U8 toleran terhadap baris rusak, UTF-8 BOM, dan input besar (≥ 5.000 channel).

use std::collections::HashSet;

use super::{Channel, MAX_PLAYLIST_BYTES, StreamError, StreamKind, StreamStatus};

const ALLOWED_SCHEMES: &[&str] = &["http", "https", "rtsp", "rtmp", "rtmps", "mms", "mmsh"];
const RADIO_AUDIO_EXTS: &[&str] = &[".mp3", ".aac", ".aacp", ".ogg", ".opus", ".flac", ".pls"];
const RADIO_KEYWORDS: &[&str] = &["radio", "fm", "am ", "audio", "music", "musik", "podcast"];

#[derive(Debug, Default)]
struct PendingExtInf {
    tvg_id: Option<String>,
    tvg_name: Option<String>,
    tvg_logo: Option<String>,
    group_title: String,
    display_name: String,
    radio_attr: Option<bool>,
}

#[derive(Debug, Default)]
pub struct M3uParseReport {
    pub channels: Vec<Channel>,
    pub skipped_invalid_urls: usize,
    pub skipped_duplicates: usize,
}

pub fn parse_m3u(
    input: &str,
    default_kind: Option<StreamKind>,
) -> Result<M3uParseReport, StreamError> {
    if input.len() > MAX_PLAYLIST_BYTES {
        return Err(StreamError::InputTooLarge {
            actual: input.len(),
            limit: MAX_PLAYLIST_BYTES,
        });
    }

    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut report = M3uParseReport::default();
    let mut seen_urls = HashSet::new();
    let mut pending: Option<PendingExtInf> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            pending = Some(parse_extinf(rest));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        if !is_allowed_stream_url(line) {
            report.skipped_invalid_urls += 1;
            pending = None;
            continue;
        }
        if !seen_urls.insert(line.to_string()) {
            report.skipped_duplicates += 1;
            pending = None;
            continue;
        }

        let info = pending.take().unwrap_or_default();
        let name = if info.display_name.is_empty() {
            info.tvg_name
                .clone()
                .unwrap_or_else(|| fallback_name_from_url(line))
        } else {
            info.display_name
        };
        let kind = default_kind
            .unwrap_or_else(|| infer_stream_kind(info.radio_attr, &info.group_title, &name, line));

        let id = i64::try_from(report.channels.len() + 1).unwrap_or(i64::MAX);
        report.channels.push(Channel {
            id,
            source_id: None,
            kind,
            name,
            tvg_id: info.tvg_id,
            tvg_name: info.tvg_name,
            group_title: info.group_title,
            country: None,
            logo_url: info.tvg_logo,
            stream_url: line.to_string(),
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        });
    }

    Ok(report)
}

#[must_use]
pub fn is_allowed_stream_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    let lower = scheme.to_ascii_lowercase();
    ALLOWED_SCHEMES.contains(&lower.as_str()) && !rest.is_empty()
}

fn parse_extinf(raw: &str) -> PendingExtInf {
    let (meta_part, title_part) = split_extinf_title(raw);
    let mut info = PendingExtInf {
        display_name: title_part.trim().to_string(),
        ..PendingExtInf::default()
    };

    for (key, val) in parse_attributes(meta_part) {
        match key.as_str() {
            "tvg-id" if !val.is_empty() => info.tvg_id = Some(val),
            "tvg-name" if !val.is_empty() => info.tvg_name = Some(val),
            "tvg-logo" if !val.is_empty() => info.tvg_logo = Some(val),
            "group-title" => info.group_title = val,
            "radio" => {
                info.radio_attr = match val.to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" => Some(true),
                    "false" | "0" | "no" => Some(false),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    info
}

/// Memisahkan header atribut `#EXTINF` dari nama tampil pada koma pertama **di luar tanda kutip**.
fn split_extinf_title(raw: &str) -> (&str, &str) {
    let mut in_quotes = false;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => return (&raw[..idx], &raw[idx + 1..]),
            _ => {}
        }
    }
    (raw, "")
}

fn parse_attributes(meta: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = meta.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = meta[key_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let v = &meta[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            v.trim().to_string()
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            meta[val_start..i].trim().to_string()
        };
        if !key.is_empty() {
            out.push((key, val));
        }
    }
    out
}

fn infer_stream_kind(
    radio_attr: Option<bool>,
    group_title: &str,
    name: &str,
    url: &str,
) -> StreamKind {
    if let Some(is_radio) = radio_attr {
        return if is_radio {
            StreamKind::Radio
        } else {
            StreamKind::Tv
        };
    }
    let lower_url = url.to_ascii_lowercase();
    if RADIO_AUDIO_EXTS.iter().any(|ext| lower_url.ends_with(ext)) {
        return StreamKind::Radio;
    }
    let combined = format!(
        "{} {}",
        group_title.to_ascii_lowercase(),
        name.to_ascii_lowercase()
    );
    if RADIO_KEYWORDS.iter().any(|kw| combined.contains(kw)) {
        StreamKind::Radio
    } else {
        StreamKind::Tv
    }
}

fn fallback_name_from_url(url: &str) -> String {
    url.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("Saluran")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bom_crlf_quotes_commas_and_skips_invalid_or_duplicate() {
        let m3u = "\u{feff}#EXTM3U\r\n\
#EXTINF:-1 tvg-id=\"tvri.id\" tvg-name=\"TVRI, Nasional\" tvg-logo=\"https://img/tvri.png\" group-title=\"Berita, ID\",TVRI HD, Jakarta\r\n\
https://stream.example.com/tvri.m3u8\r\n\
#EXTINF:-1 radio=\"true\" group-title=\"Musik\",Prambors FM\r\n\
https://stream.example.com/prambors.mp3\r\n\
#EXTINF:-1,Bad Scheme\r\n\
file:///etc/passwd\r\n\
#EXTINF:-1,Duplikat\r\n\
https://stream.example.com/tvri.m3u8\r\n";

        let report = parse_m3u(m3u, None).unwrap();
        assert_eq!(report.channels.len(), 2);
        assert_eq!(report.skipped_invalid_urls, 1);
        assert_eq!(report.skipped_duplicates, 1);

        let tv = &report.channels[0];
        assert_eq!(tv.kind, StreamKind::Tv);
        assert_eq!(tv.tvg_id.as_deref(), Some("tvri.id"));
        assert_eq!(tv.group_title, "Berita, ID");
        assert_eq!(tv.name, "TVRI HD, Jakarta");

        let radio = &report.channels[1];
        assert_eq!(radio.kind, StreamKind::Radio);
        assert_eq!(radio.name, "Prambors FM");
    }

    #[test]
    fn validates_schemes_and_parses_five_thousand_channels_fast() {
        assert!(is_allowed_stream_url("https://a.test/live.m3u8"));
        assert!(is_allowed_stream_url("rtsp://cam.test/stream"));
        assert!(!is_allowed_stream_url("javascript:alert(1)"));
        assert!(!is_allowed_stream_url("http://has space.test/live"));
        assert!(!is_allowed_stream_url("not-a-url"));

        let mut buf = String::with_capacity(550_000);
        buf.push_str("#EXTM3U\n");
        for i in 0..5_000 {
            buf.push_str(&format!(
                "#EXTINF:-1 tvg-id=\"ch{i}\" group-title=\"Grp{}\",Channel {i}\nhttps://s.test/{i}.m3u8\n",
                i % 10
            ));
        }
        let report = parse_m3u(&buf, None).unwrap();
        assert_eq!(report.channels.len(), 5_000);
        assert_eq!(report.skipped_invalid_urls, 0);
        assert_eq!(report.skipped_duplicates, 0);
    }
}
