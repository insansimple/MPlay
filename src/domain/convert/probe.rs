//! Parser JSON output `ffprobe -of json -show_format -show_streams` (Plan 13).

use serde::Deserialize;

use super::ConvertError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamCodecKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeStream {
    pub index: u32,
    pub kind: StreamCodecKind,
    pub codec_name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub language: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaProbeInfo {
    pub format_name: String,
    pub duration_secs: Option<f64>,
    pub size_bytes: Option<u64>,
    pub streams: Vec<ProbeStream>,
}

impl MediaProbeInfo {
    #[must_use]
    pub fn primary_resolution(&self) -> Option<(u32, u32)> {
        self.streams.iter().find_map(|s| {
            if s.kind == StreamCodecKind::Video {
                Some((s.width?, s.height?))
            } else {
                None
            }
        })
    }
}

#[derive(Deserialize)]
struct RawProbeOutput {
    #[serde(default)]
    format: Option<RawFormat>,
    #[serde(default)]
    streams: Vec<RawStream>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    size: Option<String>,
}

#[derive(Deserialize)]
struct RawStream {
    #[serde(default)]
    index: u32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    tags: Option<RawTags>,
}

#[derive(Deserialize)]
struct RawTags {
    language: Option<String>,
    title: Option<String>,
}

pub fn parse_ffprobe_json(raw: &str) -> Result<MediaProbeInfo, ConvertError> {
    let parsed: RawProbeOutput =
        serde_json::from_str(raw).map_err(|err| ConvertError::ProbeParse(err.to_string()))?;

    let (format_name, duration_secs, size_bytes) = match parsed.format {
        Some(f) => (
            f.format_name.unwrap_or_default(),
            f.duration
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|d| *d >= 0.0 && d.is_finite()),
            f.size.and_then(|s| s.parse::<u64>().ok()),
        ),
        None => (String::new(), None, None),
    };

    let streams = parsed
        .streams
        .into_iter()
        .map(|s| {
            let kind = match s.codec_type.as_deref() {
                Some("video") => StreamCodecKind::Video,
                Some("audio") => StreamCodecKind::Audio,
                Some("subtitle") => StreamCodecKind::Subtitle,
                _ => StreamCodecKind::Other,
            };
            let (language, title) = match s.tags {
                Some(t) => (t.language, t.title),
                None => (None, None),
            };
            ProbeStream {
                index: s.index,
                kind,
                codec_name: s.codec_name.unwrap_or_default(),
                width: s.width,
                height: s.height,
                language,
                title,
            }
        })
        .collect();

    Ok(MediaProbeInfo {
        format_name,
        duration_secs,
        size_bytes,
        streams,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_audio_only_no_duration_and_malformed_ffprobe_json() {
        let full = r#"{
            "format": { "format_name": "matroska,webm", "duration": "123.45", "size": "4096" },
            "streams": [
                { "index": 0, "codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080 },
                { "index": 1, "codec_type": "audio", "codec_name": "aac", "tags": { "language": "ind" } },
                { "index": 2, "codec_type": "subtitle", "codec_name": "subrip", "tags": { "title": "ID" } }
            ]
        }"#;
        let info = parse_ffprobe_json(full).unwrap();
        assert_eq!(info.format_name, "matroska,webm");
        assert_eq!(info.duration_secs, Some(123.45));
        assert_eq!(info.size_bytes, Some(4096));
        assert_eq!(info.primary_resolution(), Some((1920, 1080)));
        assert_eq!(info.streams.len(), 3);

        let audio_only = r#"{
            "format": { "format_name": "mp3" },
            "streams": [{ "index": 0, "codec_type": "audio", "codec_name": "mp3" }]
        }"#;
        let a = parse_ffprobe_json(audio_only).unwrap();
        assert_eq!(a.duration_secs, None);
        assert_eq!(a.primary_resolution(), None);

        assert!(matches!(
            parse_ffprobe_json("{bukan json"),
            Err(ConvertError::ProbeParse(_))
        ));
    }
}
