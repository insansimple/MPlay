//! Builder argumen array `Vec<String>` FFmpeg yang aman (anti command injection)
//! serta resolusi path output & `.part` sesuai `ConflictPolicy` (Plan 13).

use std::path::{Path, PathBuf};

use super::{
    ConflictPolicy, ConvertError, ConvertMode, HwEncoder, SubtitleHandling, preset::ConvertParams,
};

#[derive(Debug, Clone)]
pub struct ConvertRequest {
    pub input: PathBuf,
    pub output_final: PathBuf,
    pub output_part: PathBuf,
    pub params: ConvertParams,
    pub hw_encoder: HwEncoder,
    pub subtitle: SubtitleHandling,
    pub overwrite_final: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedOutput {
    pub final_path: PathBuf,
    pub part_path: PathBuf,
}

/// Menentukan path output akhir dan file sementara `.part` sesuai `ConflictPolicy`.
pub fn resolve_output_paths(
    desired: &Path,
    policy: ConflictPolicy,
    exists: impl Fn(&Path) -> bool,
) -> Result<ResolvedOutput, ConvertError> {
    if desired.as_os_str().is_empty() {
        return Err(ConvertError::EmptyPath);
    }

    let final_path = match policy {
        ConflictPolicy::Overwrite => desired.to_path_buf(),
        ConflictPolicy::Skip => {
            if exists(desired) {
                return Err(ConvertError::OutputExistsSkip(
                    desired.display().to_string(),
                ));
            }
            desired.to_path_buf()
        }
        ConflictPolicy::AutoSuffix => pick_unique_path(desired, exists),
    };

    let mut part_name = final_path
        .file_name()
        .map(|n| n.to_os_string())
        .ok_or(ConvertError::EmptyPath)?;
    part_name.push(".part");
    let part_path = final_path.with_file_name(part_name);

    Ok(ResolvedOutput {
        final_path,
        part_path,
    })
}

fn pick_unique_path(desired: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if !exists(desired) {
        return desired.to_path_buf();
    }
    let stem = desired
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let ext = desired.extension().and_then(|e| e.to_str());
    let parent = desired.parent().unwrap_or_else(|| Path::new(""));

    for n in 1..10_000u32 {
        let name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = parent.join(name);
        if !exists(&candidate) {
            return candidate;
        }
    }
    desired.to_path_buf()
}

/// Memilih nama encoder video FFmpeg dengan fallback otomatis ke software bila codec tidak didukung HW.
#[must_use]
pub fn resolve_video_encoder(sw_codec: &str, hw: HwEncoder) -> String {
    match (sw_codec, hw) {
        ("libx264", HwEncoder::Nvenc) => "h264_nvenc".into(),
        ("libx264", HwEncoder::Amf) => "h264_amf".into(),
        ("libx264", HwEncoder::Qsv) => "h264_qsv".into(),
        ("libx265", HwEncoder::Nvenc) => "hevc_nvenc".into(),
        ("libx265", HwEncoder::Amf) => "hevc_amf".into(),
        ("libx265", HwEncoder::Qsv) => "hevc_qsv".into(),
        ("libsvtav1" | "libaom-av1", HwEncoder::Nvenc) => "av1_nvenc".into(),
        ("libsvtav1" | "libaom-av1", HwEncoder::Amf) => "av1_amf".into(),
        ("libsvtav1" | "libaom-av1", HwEncoder::Qsv) => "av1_qsv".into(),
        _ => sw_codec.to_string(),
    }
}

/// Membangun argumen FFmpeg dalam bentuk array terpisah agar aman dari shell injection.
pub fn build_ffmpeg_args(req: &ConvertRequest) -> Result<Vec<String>, ConvertError> {
    if req.input.as_os_str().is_empty() || req.output_part.as_os_str().is_empty() {
        return Err(ConvertError::EmptyPath);
    }
    if let (Some(start), Some(end)) = (req.params.trim_start_secs, req.params.trim_end_secs)
        && start >= end
    {
        return Err(ConvertError::InvalidTrimRange {
            start_secs: start.to_string(),
            end_secs: end.to_string(),
        });
    }

    let mut args = vec![
        "-hide_banner".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-y".into(),
    ];

    if let Some(start) = req.params.trim_start_secs {
        args.push("-ss".into());
        args.push(start.to_string());
    }
    args.push("-i".into());
    args.push(req.input.to_string_lossy().into_owned());

    if let SubtitleHandling::MuxExternal(ref sub_path) = req.subtitle {
        args.push("-i".into());
        args.push(sub_path.to_string_lossy().into_owned());
    }
    if let Some(end) = req.params.trim_end_secs {
        args.push("-to".into());
        args.push(end.to_string());
    }

    if let Some(threads) = req.params.threads
        && threads > 0
    {
        args.push("-threads".into());
        args.push(threads.to_string());
    }

    if req.params.mode == ConvertMode::Remux {
        append_remux_args(&mut args, req);
    } else {
        append_transcode_args(&mut args, req);
    }

    if req.params.strip_metadata {
        args.push("-map_metadata".into());
        args.push("-1".into());
    }

    if let Some(fmt) = ffmpeg_muxer_for_container(&req.params.container) {
        args.push("-f".into());
        args.push(fmt.into());
    }

    args.push(req.output_part.to_string_lossy().into_owned());
    Ok(args)
}

/// Memilih nama muxer `-f` FFmpeg secara eksplisit karena file sementara berakhiran `.part`
/// tidak dapat ditebak formatnya oleh FFmpeg dari ekstensi nama berkas.
#[must_use]
pub fn ffmpeg_muxer_for_container(container: &str) -> Option<&'static str> {
    match container
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" => Some("mp4"),
        "m4a" => Some("ipod"),
        "mkv" => Some("matroska"),
        "webm" => Some("webm"),
        "mov" => Some("mov"),
        "avi" => Some("avi"),
        "mp3" => Some("mp3"),
        "flac" => Some("flac"),
        "wav" => Some("wav"),
        "opus" => Some("opus"),
        "ogg" => Some("ogg"),
        "jpg" | "jpeg" | "png" | "webp" | "avif" | "jxl" => Some("image2"),
        _ => None,
    }
}

fn append_remux_args(args: &mut Vec<String>, req: &ConvertRequest) {
    args.push("-c".into());
    args.push("copy".into());
    if matches!(req.subtitle, SubtitleHandling::MuxExternal(_)) {
        args.push("-map".into());
        args.push("0".into());
        args.push("-map".into());
        args.push("1:0".into());
    } else if matches!(req.subtitle, SubtitleHandling::None) {
        args.push("-sn".into());
    }
}

fn append_transcode_args(args: &mut Vec<String>, req: &ConvertRequest) {
    let p = &req.params;
    append_video_args(args, p, req.hw_encoder, &req.subtitle);
    append_audio_args(args, p);
    append_subtitle_args(args, &req.subtitle);
    if let Some(q) = p.image_quality {
        args.push("-q:v".into());
        args.push(q.clamp(1, 100).to_string());
    }
    if ffmpeg_muxer_for_container(&p.container) == Some("image2") {
        args.push("-frames:v".into());
        args.push("1".into());
    }
}

fn append_video_args(
    args: &mut Vec<String>,
    p: &ConvertParams,
    hw: HwEncoder,
    sub: &SubtitleHandling,
) {
    let Some(ref vcodec) = p.video_codec else {
        args.push("-vn".into());
        return;
    };
    let chosen = resolve_video_encoder(vcodec, hw);
    args.push("-c:v".into());
    args.push(chosen.clone());

    let mut filters = Vec::new();
    if let Some(h) = p.scale_height
        && h > 0
    {
        filters.push(format!("scale=-2:{h}"));
    }
    if let SubtitleHandling::BurnIn(sub_path) = sub {
        let escaped = escape_filter_path(sub_path);
        filters.push(format!("subtitles='{escaped}'"));
    }
    if !filters.is_empty() {
        args.push("-vf".into());
        args.push(filters.join(","));
    }
    if let Some(fps) = p.fps
        && fps > 0
    {
        args.push("-r".into());
        args.push(fps.to_string());
    }
    if let Some(crf) = p.crf
        && chosen == *vcodec
    {
        args.push("-crf".into());
        args.push(crf.to_string());
    }
    if let Some(br) = p.video_bitrate_kbps
        && br > 0
    {
        args.push("-b:v".into());
        args.push(format!("{br}k"));
    }
}

fn append_audio_args(args: &mut Vec<String>, p: &ConvertParams) {
    let Some(ref acodec) = p.audio_codec else {
        args.push("-an".into());
        return;
    };
    if let Some(idx) = p.audio_stream_index {
        args.push("-map".into());
        args.push("0:v:0?".into());
        args.push("-map".into());
        args.push(format!("0:a:{idx}"));
    }
    args.push("-c:a".into());
    args.push(acodec.clone());
    if let Some(br) = p.audio_bitrate_kbps
        && br > 0
    {
        args.push("-b:a".into());
        args.push(format!("{br}k"));
    }
    if let Some(sr) = p.sample_rate_hz
        && sr > 0
    {
        args.push("-ar".into());
        args.push(sr.to_string());
    }
    if let Some(ch) = p.audio_channels
        && ch > 0
    {
        args.push("-ac".into());
        args.push(ch.to_string());
    }
}

fn append_subtitle_args(args: &mut Vec<String>, sub: &SubtitleHandling) {
    match sub {
        SubtitleHandling::None => {
            args.push("-sn".into());
        }
        SubtitleHandling::Copy => {
            args.push("-c:s".into());
            args.push("copy".into());
        }
        SubtitleHandling::MuxExternal(_) => {
            args.push("-map".into());
            args.push("0:v?".into());
            args.push("-map".into());
            args.push("0:a?".into());
            args.push("-map".into());
            args.push("1:0".into());
            args.push("-c:s".into());
            args.push("mov_text".into());
        }
        SubtitleHandling::BurnIn(_) => {}
    }
}

fn escape_filter_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:")
        .replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::preset::builtin_presets;

    fn preset_params(id: &str) -> ConvertParams {
        builtin_presets()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
            .params
    }

    #[test]
    fn builds_remux_and_transcode_args_with_special_paths() {
        let input = PathBuf::from("C:\\Video Saya\\film (2026) & klip!.mkv");
        let output = PathBuf::from("C:\\Out Dir\\hasil; rm -rf.mp4.part");

        let remux = ConvertRequest {
            input: input.clone(),
            output_final: PathBuf::from("C:\\Out Dir\\hasil.mp4"),
            output_part: output.clone(),
            params: preset_params("video-remux-mp4"),
            hw_encoder: HwEncoder::None,
            subtitle: SubtitleHandling::Copy,
            overwrite_final: false,
        };
        let args = build_ffmpeg_args(&remux).unwrap();
        assert!(args.contains(&input.to_string_lossy().into_owned()));
        assert!(args.contains(&output.to_string_lossy().into_owned()));
        assert!(args.windows(2).any(|w| w == ["-c", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-progress", "pipe:1"]));

        let trans = ConvertRequest {
            params: preset_params("video-mp4-h264"),
            hw_encoder: HwEncoder::Nvenc,
            subtitle: SubtitleHandling::None,
            ..remux
        };
        let t_args = build_ffmpeg_args(&trans).unwrap();
        assert!(t_args.windows(2).any(|w| w == ["-c:v", "h264_nvenc"]));
        assert_eq!(
            resolve_video_encoder("libvpx-vp9", HwEncoder::Nvenc),
            "libvpx-vp9"
        );
    }

    #[test]
    fn validates_trim_and_resolves_conflict_policies() {
        let mut params = preset_params("audio-mp3-192");
        params.trim_start_secs = Some(30);
        params.trim_end_secs = Some(10);
        let req = ConvertRequest {
            input: PathBuf::from("a.wav"),
            output_final: PathBuf::from("a.mp3"),
            output_part: PathBuf::from("a.mp3.part"),
            params,
            hw_encoder: HwEncoder::None,
            subtitle: SubtitleHandling::None,
            overwrite_final: false,
        };
        assert!(matches!(
            build_ffmpeg_args(&req),
            Err(ConvertError::InvalidTrimRange { .. })
        ));

        let desired = Path::new("dir/out.mp4");
        let auto =
            resolve_output_paths(desired, ConflictPolicy::AutoSuffix, |p| p == desired).unwrap();
        assert_eq!(auto.final_path, PathBuf::from("dir/out (1).mp4"));
        assert_eq!(auto.part_path, PathBuf::from("dir/out (1).mp4.part"));

        let skip = resolve_output_paths(desired, ConflictPolicy::Skip, |p| p == desired);
        assert!(matches!(skip, Err(ConvertError::OutputExistsSkip(_))));

        let over =
            resolve_output_paths(desired, ConflictPolicy::Overwrite, |p| p == desired).unwrap();
        assert_eq!(over.final_path, desired);
    }
}
