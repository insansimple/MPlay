//! Pembersihan hasil transkripsi Whisper (Plan 16 FR-SUB-07):
//! hapus segmen kosong, kolaps halusinasi berulang, dan pecah baris panjang.

use super::{SubtitleCue, editor::reindex_cues};

pub const DEFAULT_MAX_LINE_CHARS: usize = 42;

/// Menghapus segmen kosong serta duplikasi berulang berturut-turut (pola halusinasi klasik Whisper).
#[must_use]
pub fn clean_cues(cues: Vec<SubtitleCue>, max_line_chars: usize) -> Vec<SubtitleCue> {
    let mut out: Vec<SubtitleCue> = Vec::new();
    let mut prev_normalized = String::new();
    for mut cue in cues {
        let trimmed = cue.text.trim();
        if trimmed.is_empty() || is_classic_hallucination(trimmed) {
            continue;
        }
        let normalized = trimmed.to_lowercase();
        if !prev_normalized.is_empty() && prev_normalized == normalized {
            continue;
        }
        prev_normalized = normalized;
        cue.text = wrap_long_lines(trimmed, max_line_chars.max(12));
        out.push(cue);
    }
    reindex_cues(&mut out);
    out
}

fn is_classic_hallucination(text: &str) -> bool {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "[music]"
            | "(music)"
            | "[applause]"
            | "(applause)"
            | "thank you for watching."
            | "thanks for watching."
            | "..."
            | "you"
    ) {
        return true;
    }
    let normalized_jp = trimmed.trim_end_matches(['。', '！', '!', '.', '、']);
    if matches!(
        normalized_jp,
        "ご視聴ありがとうございました"
            | "ご視聴ありがとうございます"
            | "お疲れ様でした"
            | "次回予告"
            | "チャンネル登録よろしくお願いします"
            | "字幕制作"
            | "ん"
            | "っ"
            | "ぁ"
            | "시청해주셔서 감사합니다"
    ) {
        return true;
    }
    has_excessive_char_repeat(trimmed)
}

fn has_excessive_char_repeat(text: &str) -> bool {
    let mut prev = None;
    let mut run = 0usize;
    for ch in text.chars().filter(|c| !c.is_whitespace()) {
        if prev == Some(ch) {
            run += 1;
            if run >= 6 {
                return true;
            }
        } else {
            prev = Some(ch);
            run = 1;
        }
    }
    false
}

/// Membungkus teks panjang menjadi beberapa baris agar nyaman dibaca di layar video.
#[must_use]
pub fn wrap_long_lines(text: &str, max_chars: usize) -> String {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let word_len = word.chars().count();
            let cur_len = current.chars().count();
            if cur_len > 0 && cur_len + 1 + word_len > max_chars {
                lines.push(current);
                current = word.to_string();
            } else {
                if cur_len > 0 {
                    current.push(' ');
                }
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_empty_hallucinations_duplicates_and_wraps_lines() {
        let cues = vec![
            SubtitleCue {
                index: 1,
                start_ms: 0,
                end_ms: 1_000,
                text: "   ".into(),
            },
            SubtitleCue {
                index: 2,
                start_ms: 1_000,
                end_ms: 2_000,
                text: "[Music]".into(),
            },
            SubtitleCue {
                index: 3,
                start_ms: 2_000,
                end_ms: 3_000,
                text: "ご視聴ありがとうございました。".into(),
            },
            SubtitleCue {
                index: 4,
                start_ms: 3_000,
                end_ms: 4_000,
                text: "いいいいいいい".into(),
            },
            SubtitleCue {
                index: 5,
                start_ms: 4_000,
                end_ms: 5_000,
                text: "Halo semua selamat datang".into(),
            },
            SubtitleCue {
                index: 6,
                start_ms: 5_000,
                end_ms: 6_000,
                text: "halo semua selamat datang".into(),
            },
        ];

        let cleaned = clean_cues(cues, 14);
        assert_eq!(cleaned.len(), 1);
        assert_eq!(cleaned[0].index, 1);
        assert!(cleaned[0].text.contains('\n'));
    }
}
