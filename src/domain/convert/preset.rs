//! Katalog preset bawaan dan parameter konversi untuk Video, Audio, dan Gambar (Plan 13).

use serde::{Deserialize, Serialize};

use super::{ConvertMode, PresetCategory};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertParams {
    pub container: String,
    pub mode: ConvertMode,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub scale_height: Option<u32>,
    pub fps: Option<u32>,
    pub crf: Option<u8>,
    pub video_bitrate_kbps: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub audio_channels: Option<u8>,
    pub audio_stream_index: Option<u32>,
    pub trim_start_secs: Option<u64>,
    pub trim_end_secs: Option<u64>,
    pub strip_metadata: bool,
    pub image_quality: Option<u8>,
    pub threads: Option<u16>,
}

impl Default for ConvertParams {
    fn default() -> Self {
        Self {
            container: "mp4".into(),
            mode: ConvertMode::Transcode,
            video_codec: Some("libx264".into()),
            audio_codec: Some("aac".into()),
            scale_height: None,
            fps: None,
            crf: Some(22),
            video_bitrate_kbps: None,
            audio_bitrate_kbps: Some(192),
            sample_rate_hz: None,
            audio_channels: None,
            audio_stream_index: None,
            trim_start_secs: None,
            trim_end_secs: None,
            strip_metadata: false,
            image_quality: None,
            threads: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertPreset {
    pub id: String,
    pub name: String,
    pub category: PresetCategory,
    pub params: ConvertParams,
    pub is_builtin: bool,
}

#[must_use]
pub fn builtin_presets() -> Vec<ConvertPreset> {
    let mut list = Vec::new();
    list.extend(video_presets());
    list.extend(audio_presets());
    list.extend(image_presets());
    list
}

fn vid_preset(id: &str, name: &str, spec: (&str, &str, &str, u8, u32)) -> ConvertPreset {
    let (container, vcodec, acodec, crf, abr) = spec;
    preset(
        id,
        name,
        PresetCategory::Video,
        ConvertParams {
            container: container.into(),
            video_codec: Some(vcodec.into()),
            audio_codec: Some(acodec.into()),
            crf: Some(crf),
            audio_bitrate_kbps: Some(abr),
            ..ConvertParams::default()
        },
    )
}

fn video_presets() -> Vec<ConvertPreset> {
    vec![
        vid_preset(
            "video-mp4-h264",
            "MP4 (H.264 + AAC)",
            ("mp4", "libx264", "aac", 22, 192),
        ),
        vid_preset(
            "video-mkv-hevc",
            "MKV (H.265/HEVC + AAC)",
            ("mkv", "libx265", "aac", 24, 192),
        ),
        vid_preset(
            "video-webm-vp9",
            "WebM (VP9 + Opus)",
            ("webm", "libvpx-vp9", "libopus", 30, 128),
        ),
        vid_preset(
            "video-mkv-av1",
            "MKV (AV1 + Opus)",
            ("mkv", "libaom-av1", "libopus", 30, 128),
        ),
        preset(
            "video-remux-mp4",
            "Remux cepat ke MP4",
            PresetCategory::Video,
            ConvertParams {
                container: "mp4".into(),
                mode: ConvertMode::Remux,
                video_codec: None,
                audio_codec: None,
                crf: None,
                audio_bitrate_kbps: None,
                ..ConvertParams::default()
            },
        ),
        preset(
            "video-extract-audio",
            "Ekstrak Audio (M4A/AAC)",
            PresetCategory::Video,
            ConvertParams {
                container: "m4a".into(),
                video_codec: None,
                audio_codec: Some("aac".into()),
                crf: None,
                audio_bitrate_kbps: Some(192),
                ..ConvertParams::default()
            },
        ),
    ]
}

fn audio_presets() -> Vec<ConvertPreset> {
    let mp3 = |id: &str, kbps: u32| {
        preset(
            id,
            &format!("MP3 ({kbps} kbps)"),
            PresetCategory::Audio,
            ConvertParams {
                container: "mp3".into(),
                video_codec: None,
                audio_codec: Some("libmp3lame".into()),
                crf: None,
                audio_bitrate_kbps: Some(kbps),
                ..ConvertParams::default()
            },
        )
    };
    vec![
        mp3("audio-mp3-128", 128),
        mp3("audio-mp3-192", 192),
        mp3("audio-mp3-320", 320),
        preset(
            "audio-aac",
            "AAC / M4A (192 kbps)",
            PresetCategory::Audio,
            ConvertParams {
                container: "m4a".into(),
                video_codec: None,
                audio_codec: Some("aac".into()),
                crf: None,
                audio_bitrate_kbps: Some(192),
                ..ConvertParams::default()
            },
        ),
        preset(
            "audio-flac",
            "FLAC (Lossless)",
            PresetCategory::Audio,
            ConvertParams {
                container: "flac".into(),
                video_codec: None,
                audio_codec: Some("flac".into()),
                crf: None,
                audio_bitrate_kbps: None,
                ..ConvertParams::default()
            },
        ),
        preset(
            "audio-wav",
            "WAV (PCM 16-bit)",
            PresetCategory::Audio,
            ConvertParams {
                container: "wav".into(),
                video_codec: None,
                audio_codec: Some("pcm_s16le".into()),
                crf: None,
                audio_bitrate_kbps: None,
                ..ConvertParams::default()
            },
        ),
        preset(
            "audio-opus",
            "Opus (128 kbps)",
            PresetCategory::Audio,
            ConvertParams {
                container: "opus".into(),
                video_codec: None,
                audio_codec: Some("libopus".into()),
                crf: None,
                audio_bitrate_kbps: Some(128),
                ..ConvertParams::default()
            },
        ),
    ]
}

fn image_presets() -> Vec<ConvertPreset> {
    let img = |id: &str, name: &str, ext: &str, codec: &str, quality: Option<u8>| {
        preset(
            id,
            name,
            PresetCategory::Image,
            ConvertParams {
                container: ext.into(),
                video_codec: Some(codec.into()),
                audio_codec: None,
                crf: None,
                audio_bitrate_kbps: None,
                image_quality: quality,
                ..ConvertParams::default()
            },
        )
    };
    vec![
        img("image-jpg", "JPEG (Kualitas 88)", "jpg", "mjpeg", Some(88)),
        img("image-png", "PNG (Lossless)", "png", "png", None),
        img(
            "image-webp",
            "WebP (Kualitas 85)",
            "webp",
            "libwebp",
            Some(85),
        ),
        img(
            "image-avif",
            "AVIF (Kualitas 75)",
            "avif",
            "libaom-av1",
            Some(75),
        ),
    ]
}

fn preset(id: &str, name: &str, category: PresetCategory, params: ConvertParams) -> ConvertPreset {
    ConvertPreset {
        id: id.into(),
        name: name.into(),
        category,
        params,
        is_builtin: true,
    }
}
