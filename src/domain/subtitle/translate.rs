//! Logika murni batching, prompt gaya bahasa Indonesia, dan parser hasil terjemahan LLM.

use super::{SubtitleCue, TranslationStyle};

pub const DEFAULT_BATCH_ITEMS: usize = 10;
pub const DEFAULT_BATCH_MAX_CHARS: usize = 1_200;

/// Memecah daftar segmen menjadi batch kontekstual dengan batas jumlah segmen & panjang karakter.
#[must_use]
pub fn chunk_cue_batches(
    cues: &[SubtitleCue],
    max_items: usize,
    max_chars: usize,
) -> Vec<Vec<(usize, String)>> {
    let limit_items = max_items.max(1);
    let limit_chars = max_chars.max(120);
    let mut batches = Vec::new();
    let mut current: Vec<(usize, String)> = Vec::new();
    let mut cur_chars = 0usize;

    for (idx, cue) in cues.iter().enumerate() {
        let text = cue.text.trim().replace('\n', " ");
        if text.is_empty() {
            continue;
        }
        let len = text.chars().count();
        if !current.is_empty() && (current.len() >= limit_items || cur_chars + len > limit_chars) {
            batches.push(std::mem::take(&mut current));
            cur_chars = 0;
        }
        cur_chars += len;
        current.push((idx, text));
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// Menyusun system prompt & user prompt terstruktur untuk menerjemahkan batch subtitle ke Bahasa Indonesia.
#[must_use]
pub fn build_translation_prompts(
    style: TranslationStyle,
    source_lang: Option<&str>,
    batch: &[(usize, String)],
) -> (String, String) {
    let style_rule = match style {
        TranslationStyle::Casual => {
            "Use natural, casual everyday spoken Indonesian (use 'aku/kamu', natural conversational phrasing, never stiff textbook Indonesian). Translate adult/intimate slang naturally in context."
        }
        TranslationStyle::Slang => {
            "Use relaxed slangy Jakarta-style conversational Indonesian (use 'gue/lo', natural spoken particles like 'sih/kok/deh/banget' where fitting). Match swearing and slang naturally."
        }
        TranslationStyle::Formal => {
            "Use clean, concise standard Indonesian suitable for documentaries or interviews (use 'saya/Anda'), while keeping subtitle lines short and readable."
        }
        TranslationStyle::Uncensored => {
            "Translate directly, casually, and faithfully without censoring, softening, or omitting profanity, vulgar slang, or explicit 18+ adult dialogue."
        }
    };
    let lang_hint = match source_lang {
        Some("en") => "from English ",
        Some("ja") => "from Japanese ",
        Some("ko") => "from Korean ",
        _ => "",
    };

    let system = format!(
        "You are a professional movie subtitle translator translating {lang_hint}into Indonesian.\n\
         Strict rules:\n\
         1. Translate EVERY numbered line into natural Indonesian. NEVER output English, romaji, Japanese, or Korean text.\n\
         2. {style_rule}\n\
         3. Keep the exact `[index]` prefix on each line (for example `[0] ...`). Do not merge, split, or skip any index.\n\
         4. Keep each line concise for subtitle reading.\n\
         5. Output ONLY the translated numbered lines, with no commentary or markdown."
    );

    let mut user = String::new();
    for (local_i, (_, text)) in batch.iter().enumerate() {
        user.push_str(&format!("[{local_i}] {text}\n"));
    }
    (system, user)
}

/// Mengurai output LLM yang memakai format `[0] ...` menjadi vector opsi teks per item batch.
#[must_use]
pub fn parse_translated_batch(raw: &str, expected_count: usize) -> Vec<Option<String>> {
    let mut out = vec![None; expected_count];
    if expected_count == 0 {
        return out;
    }
    let cleaned = strip_think_and_fences(raw);
    let mut active_idx: Option<usize> = None;

    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((idx, rest)) = parse_indexed_line(trimmed)
            && idx < expected_count
        {
            active_idx = Some(idx);
            let val = rest.trim();
            if !val.is_empty() {
                out[idx] = Some(val.to_string());
            }
            continue;
        }
        if let Some(idx) = active_idx {
            let slot = &mut out[idx];
            match slot {
                Some(prev) => {
                    prev.push(' ');
                    prev.push_str(trimmed);
                }
                None => *slot = Some(trimmed.to_string()),
            }
        }
    }

    if out.iter().all(Option::is_none) {
        let non_empty: Vec<&str> = cleaned
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if non_empty.len() == expected_count {
            for (i, line) in non_empty.into_iter().enumerate() {
                out[i] = Some(line.to_string());
            }
        }
    }
    out
}

fn strip_think_and_fences(raw: &str) -> String {
    let without_think = if let Some(start) = raw.find("<think>")
        && let Some(end) = raw[start..].find("</think>")
    {
        format!("{}{}", &raw[..start], &raw[start + end + 8..])
    } else {
        raw.to_string()
    };
    without_think
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_indexed_line(line: &str) -> Option<(usize, &str)> {
    let rest = line.strip_prefix('[')?;
    let (num_str, tail) = rest.split_once(']')?;
    let idx = num_str.trim().parse::<usize>().ok()?;
    let content = tail.trim_start().strip_prefix(':').unwrap_or(tail).trim();
    Some((idx, content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_cues_respecting_item_and_char_limits() {
        let cues = (0..5)
            .map(|i| SubtitleCue {
                index: i + 1,
                start_ms: (i as u64) * 1_000,
                end_ms: (i as u64 + 1) * 1_000,
                text: "Kalimat dialog cukup panjang untuk uji".into(),
            })
            .collect::<Vec<_>>();
        let batches = chunk_cue_batches(&cues, 2, 120);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0].len(), 2);
        assert_eq!(batches[2].len(), 1);
    }

    #[test]
    fn parses_indexed_translation_and_strips_fences() {
        let raw = "```\n[0] Kamu mau ke mana?\n[1] Aku cuma mau keluar sebentar.\n```";
        let parsed = parse_translated_batch(raw, 2);
        assert_eq!(parsed[0].as_deref(), Some("Kamu mau ke mana?"));
        assert_eq!(parsed[1].as_deref(), Some("Aku cuma mau keluar sebentar."));
    }

    #[test]
    fn builds_distinct_style_prompts() {
        let batch = vec![(0, "What are you doing?".to_string())];
        let (sys_slang, usr) =
            build_translation_prompts(TranslationStyle::Slang, Some("en"), &batch);
        assert!(sys_slang.contains("gue/lo"));
        assert!(sys_slang.contains("from English"));
        assert!(usr.contains("[0] What are you doing?"));
    }
}
