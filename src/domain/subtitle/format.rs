//! Formatter, serializer, dan parser `.srt`, `.vtt`, `.txt`, serta `.ass` dasar
//! dengan dukungan UTF-8 penuh dan validasi timestamp monotonik (Plan 16).

use super::{SubtitleCue, SubtitleError, SubtitleFormat, editor::reindex_cues};

#[must_use]
pub fn format_srt_timestamp(ms: u64) -> String {
    let (h, m, s, rem) = split_ms(ms);
    format!("{h:02}:{m:02}:{s:02},{rem:03}")
}

#[must_use]
pub fn format_vtt_timestamp(ms: u64) -> String {
    let (h, m, s, rem) = split_ms(ms);
    format!("{h:02}:{m:02}:{s:02}.{rem:03}")
}

#[must_use]
pub fn format_ass_timestamp(ms: u64) -> String {
    let (h, m, s, rem) = split_ms(ms);
    let cs = rem / 10;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

pub fn parse_timestamp(raw: &str) -> Result<u64, SubtitleError> {
    let trimmed = raw.trim().replace(',', ".");
    let (hms, frac) = trimmed
        .split_once('.')
        .ok_or_else(|| SubtitleError::InvalidTimestamp(raw.into()))?;
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.len() != 3 {
        return Err(SubtitleError::InvalidTimestamp(raw.into()));
    }
    let h: u64 = parts[0]
        .parse()
        .map_err(|_| SubtitleError::InvalidTimestamp(raw.into()))?;
    let m: u64 = parts[1]
        .parse()
        .map_err(|_| SubtitleError::InvalidTimestamp(raw.into()))?;
    let s: u64 = parts[2]
        .parse()
        .map_err(|_| SubtitleError::InvalidTimestamp(raw.into()))?;
    if m >= 60 || s >= 60 {
        return Err(SubtitleError::InvalidTimestamp(raw.into()));
    }
    let ms = match frac.len() {
        2 => frac
            .parse::<u64>()
            .map(|cs| cs * 10)
            .map_err(|_| SubtitleError::InvalidTimestamp(raw.into()))?,
        3 => frac
            .parse::<u64>()
            .map_err(|_| SubtitleError::InvalidTimestamp(raw.into()))?,
        _ => return Err(SubtitleError::InvalidTimestamp(raw.into())),
    };
    if ms >= 1000 {
        return Err(SubtitleError::InvalidTimestamp(raw.into()));
    }
    Ok(((h * 3600) + (m * 60) + s) * 1000 + ms)
}

pub fn validate_monotonic(cues: &[SubtitleCue]) -> Result<(), SubtitleError> {
    let mut prev_end = 0u64;
    for (i, cue) in cues.iter().enumerate() {
        let idx = i + 1;
        if cue.start_ms >= cue.end_ms {
            return Err(SubtitleError::InvalidRange {
                index: idx,
                start_ms: cue.start_ms,
                end_ms: cue.end_ms,
            });
        }
        if i > 0 && cue.start_ms < prev_end {
            return Err(SubtitleError::NonMonotonic {
                index: idx,
                start_ms: cue.start_ms,
                prev_end_ms: prev_end,
            });
        }
        prev_end = cue.end_ms;
    }
    Ok(())
}

#[must_use]
pub fn serialize(cues: &[SubtitleCue], format: SubtitleFormat) -> String {
    match format {
        SubtitleFormat::Srt => serialize_srt(cues),
        SubtitleFormat::Vtt => serialize_vtt(cues),
        SubtitleFormat::Txt => serialize_txt(cues),
        SubtitleFormat::Ass => serialize_ass(cues),
    }
}

pub fn parse(input: &str, format: SubtitleFormat) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    match format {
        SubtitleFormat::Srt => parse_srt(cleaned),
        SubtitleFormat::Vtt => parse_vtt(cleaned),
        SubtitleFormat::Ass => parse_ass(cleaned),
        SubtitleFormat::Txt => Err(SubtitleError::Malformed(
            "berkas .txt tidak memiliki timestamp untuk diparsing sebagai cue".into(),
        )),
    }
}

fn serialize_srt(cues: &[SubtitleCue]) -> String {
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n",
            i + 1,
            format_srt_timestamp(cue.start_ms),
            format_srt_timestamp(cue.end_ms),
            cue.text.trim_end()
        ));
    }
    out
}

fn serialize_vtt(cues: &[SubtitleCue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for cue in cues {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            format_vtt_timestamp(cue.start_ms),
            format_vtt_timestamp(cue.end_ms),
            cue.text.trim_end()
        ));
    }
    out
}

fn serialize_txt(cues: &[SubtitleCue]) -> String {
    cues.iter()
        .map(|c| c.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn serialize_ass(cues: &[SubtitleCue]) -> String {
    let mut out = String::from(
        "[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );
    for cue in cues {
        let escaped = cue.text.replace('\n', "\\N");
        out.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            format_ass_timestamp(cue.start_ms),
            format_ass_timestamp(cue.end_ms),
            escaped
        ));
    }
    out
}

fn parse_srt(input: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    parse_cue_blocks(input)
}

fn parse_vtt(input: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let body = input
        .trim_start()
        .strip_prefix("WEBVTT")
        .ok_or_else(|| SubtitleError::Malformed("header WEBVTT tidak ditemukan".into()))?;
    parse_cue_blocks(body)
}

fn parse_cue_blocks(input: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let normalized = input.replace("\r\n", "\n");
    let mut cues = Vec::new();
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(time_pos) = lines.iter().position(|l| l.contains("-->")) else {
            return Err(SubtitleError::Malformed(format!(
                "baris timestamp tidak ditemukan pada blok: {}",
                lines[0]
            )));
        };
        let (start_s, end_s) = lines[time_pos]
            .split_once("-->")
            .ok_or_else(|| SubtitleError::InvalidTimestamp(lines[time_pos].into()))?;
        let end_clean = end_s.split_whitespace().next().unwrap_or(end_s);
        let start_ms = parse_timestamp(start_s)?;
        let end_ms = parse_timestamp(end_clean)?;
        let text = lines[time_pos + 1..].join("\n");
        cues.push(SubtitleCue {
            index: cues.len() + 1,
            start_ms,
            end_ms,
            text,
        });
    }
    reindex_cues(&mut cues);
    validate_monotonic(&cues)?;
    Ok(cues)
}

fn parse_ass(input: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let mut cues = Vec::new();
    for line in input.lines() {
        let Some(rest) = line.trim().strip_prefix("Dialogue:") else {
            continue;
        };
        let parts: Vec<&str> = rest.splitn(10, ',').collect();
        if parts.len() < 10 {
            return Err(SubtitleError::Malformed(format!("baris ASS rusak: {line}")));
        }
        let start_ms = parse_timestamp(parts[1])?;
        let end_ms = parse_timestamp(parts[2])?;
        let text = parts[9].replace("\\N", "\n");
        cues.push(SubtitleCue {
            index: cues.len() + 1,
            start_ms,
            end_ms,
            text,
        });
    }
    reindex_cues(&mut cues);
    validate_monotonic(&cues)?;
    Ok(cues)
}

fn split_ms(ms: u64) -> (u64, u64, u64, u64) {
    let total_secs = ms / 1000;
    let rem = ms % 1000;
    let s = total_secs % 60;
    let m = (total_secs / 60) % 60;
    let h = total_secs / 3600;
    (h, m, s, rem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_srt_vtt_ass_with_unicode_and_over_one_hour() {
        let cues = vec![
            SubtitleCue {
                index: 1,
                start_ms: 0,
                end_ms: 1_999,
                text: "Halo dunia!\nBaris kedua".into(),
            },
            SubtitleCue {
                index: 2,
                start_ms: 3_601_000,
                end_ms: 3_605_500,
                text: "こんにちは مرحبا".into(),
            },
        ];

        let srt = serialize(&cues, SubtitleFormat::Srt);
        assert!(srt.contains("01:00:01,000 --> 01:00:05,500"));
        assert_eq!(parse(&srt, SubtitleFormat::Srt).unwrap(), cues);

        let vtt = serialize(&cues, SubtitleFormat::Vtt);
        assert_eq!(parse(&vtt, SubtitleFormat::Vtt).unwrap(), cues);

        let ass = serialize(&cues, SubtitleFormat::Ass);
        let parsed_ass = parse(&ass, SubtitleFormat::Ass).unwrap();
        assert_eq!(parsed_ass.len(), 2);
        assert_eq!(parsed_ass[0].text, cues[0].text);
        assert_eq!(parsed_ass[1].text, cues[1].text);
        assert_eq!(parsed_ass[0].end_ms, 1_990);

        assert!(matches!(
            parse("bukan vtt", SubtitleFormat::Vtt),
            Err(SubtitleError::Malformed(_))
        ));
        assert!(matches!(
            parse(
                "1\n00:00:05,000 --> 00:00:02,000\nsalah\n",
                SubtitleFormat::Srt
            ),
            Err(SubtitleError::InvalidRange { .. })
        ));
    }
}
