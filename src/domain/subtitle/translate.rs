//! Logika murni batching, prompt gaya bahasa Indonesia, dan parser hasil terjemahan LLM.

use super::{SubtitleCue, TranslationStyle, languages::language_code_name};

pub const DEFAULT_BATCH_ITEMS: usize = 6;
pub const DEFAULT_BATCH_MAX_CHARS: usize = 700;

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

/// Menyusun system prompt & user prompt terstruktur untuk menerjemahkan batch subtitle ke bahasa target.
#[must_use]
pub fn build_translation_prompts(
    style: TranslationStyle,
    source_lang: Option<&str>,
    target_lang: &str,
    prev_context: &[String],
    batch: &[(usize, String)],
) -> (String, String) {
    let target_name = language_code_name(target_lang).unwrap_or("Indonesian");
    let style_rule = if target_lang == "id" {
        match style {
            TranslationStyle::Casual => {
                "Use natural, casual everyday spoken Indonesian with 'aku/kamu' (avoid stiff formal pronouns). Translate adult/intimate slang naturally in context."
            }
            TranslationStyle::Slang => {
                "Use relaxed Jakarta-style conversational Indonesian with 'gue/lo', using natural particles like 'sih/kok/deh/banget' where fitting."
            }
            TranslationStyle::Formal => {
                "Use clean, concise standard Indonesian suitable for documentaries or interviews (use 'saya/Anda'), while keeping subtitle lines short and readable."
            }
            TranslationStyle::Uncensored => {
                "Translate directly, casually, and faithfully without censoring, softening, or omitting profanity, vulgar slang, or mature dialogue."
            }
        }
    } else {
        match style {
            TranslationStyle::Casual => {
                "Use natural, casual everyday spoken phrasing suitable for conversational subtitles."
            }
            TranslationStyle::Slang => {
                "Use relaxed, colloquial spoken phrasing and natural slang where fitting."
            }
            TranslationStyle::Formal => {
                "Use clean, standard polite phrasing suitable for documentaries or interviews."
            }
            TranslationStyle::Uncensored => {
                "Translate directly and faithfully without censoring, softening, or omitting profanity or mature dialogue."
            }
        }
    };
    let lang_hint = source_lang
        .and_then(language_code_name)
        .map(|n| format!("from {n} "))
        .unwrap_or_default();
    let strict_lang_rule = if target_lang == "id" {
        "Translate EVERY numbered line 100% into pure Indonesian vocabulary (no English, Chinese, Japanese, Korean, or romaji particles like 'ne/zo'; keep only character names like Mei or Ken). Never wrap words in [brackets]."
    } else {
        "Translate EVERY numbered line 100% into natural target language without mixing untranslated source words or [brackets]."
    };
    let ja_extra = if source_lang == Some("ja") && target_lang == "id" {
        "\n6. Japanese omits subjects/pronouns: infer natural pronouns consistently from context. Common conversational words: 'うん' = iya, 'まあ' = ya/sudahlah, 'お姉さん' = kakak, 'お兄ちゃん' = kakak/abang, '上がって' = masuklah, 'お邪魔します' = permisi, 'ごめんなさい' = maaf, 'ただいま' = aku pulang, 'あいつ' = dia. Keep names like めい=Mei, けんちゃん=Ken-chan/Ken."
    } else if source_lang == Some("ja") {
        "\n6. Japanese omits subjects/pronouns: infer natural subjects from context and translate idioms by real meaning."
    } else {
        ""
    };

    let system = format!(
        "You are a professional movie subtitle translator translating {lang_hint}into {target_name}.\n\
         Strict rules:\n\
         1. {strict_lang_rule}\n\
         2. {style_rule}\n\
         3. Keep the exact `[index]` prefix on each line (for example `[0] ...`). Do not merge, split, or skip any index.\n\
         4. Keep each line concise for subtitle reading and never repeat words or phrases in a loop.\n\
         5. Output ONLY the translated numbered lines, with no commentary or markdown.{ja_extra}"
    );

    let mut user = String::new();
    if !prev_context.is_empty() {
        user.push_str("Context (previous lines, do NOT repeat or output):\n");
        for ctx in prev_context {
            user.push_str(&format!("- {ctx}\n"));
        }
        user.push('\n');
    }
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

/// Mendeteksi otomatis bahasa sumber (Jepang / Korea) dari aksara pada daftar cue
/// ketika pengguna memilih mode bahasa `Otomatis` atau menerjemahkan berkas SRT yang ada.
#[must_use]
pub fn detect_cues_language(cues: &[SubtitleCue]) -> Option<&'static str> {
    let mut kana_count = 0usize;
    let mut hangul_count = 0usize;
    for cue in cues.iter().take(60) {
        for ch in cue.text.chars() {
            if ('\u{3040}'..='\u{30FF}').contains(&ch) {
                kana_count += 1;
            } else if ('\u{AC00}'..='\u{D7AF}').contains(&ch)
                || ('\u{1100}'..='\u{11FF}').contains(&ch)
            {
                hangul_count += 1;
            }
        }
    }
    if kana_count >= 3 {
        Some("ja")
    } else if hangul_count >= 3 {
        Some("ko")
    } else {
        None
    }
}

fn contains_disallowed_cjk_or_hangul(text: &str, target_lang: &str) -> bool {
    let allow_kana = target_lang == "ja";
    let allow_hangul = target_lang == "ko";
    let allow_han = matches!(target_lang, "ja" | "ko" | "zh" | "yue");
    text.chars().any(|ch| {
        (!allow_kana && ('\u{3040}'..='\u{30FF}').contains(&ch))
            || (!allow_hangul
                && (('\u{AC00}'..='\u{D7AF}').contains(&ch)
                    || ('\u{1100}'..='\u{11FF}').contains(&ch)))
            || (!allow_han
                && (('\u{3400}'..='\u{4DBF}').contains(&ch)
                    || ('\u{4E00}'..='\u{9FFF}').contains(&ch)))
    })
}

/// Menentukan apakah satu item hasil terjemahan perlu diulang (kosong, loop kata, atau masih teks sumber).
#[must_use]
pub fn needs_cue_retry(source: &str, candidate: Option<&str>, target_lang: &str) -> bool {
    let Some(text) = candidate.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if text.starts_with('[') && text.ends_with(']') && !source.trim().starts_with('[') {
        return true;
    }
    if contains_disallowed_cjk_or_hangul(text, target_lang) {
        return true;
    }
    if has_word_repetition_loop(source, text) {
        return true;
    }
    let src_words = normalized_words(source);
    if src_words.len() >= 4 && normalized_words(text) == src_words {
        return true;
    }
    false
}

/// Mendeteksi degenerasi pengulangan kata/frasa oleh LLM yang tidak berasal dari teks sumber.
#[must_use]
pub fn has_word_repetition_loop(source: &str, translated: &str) -> bool {
    let src_words = normalized_words(source);
    let out_words = normalized_words(translated);
    if out_words.len() < 5 {
        return false;
    }
    let src_run = max_consecutive_same_word(&src_words);
    let out_run = max_consecutive_same_word(&out_words);
    if out_run >= 4 && out_run > src_run + 1 {
        return true;
    }
    let src_bigram_run = max_consecutive_same_bigram(&src_words);
    let out_bigram_run = max_consecutive_same_bigram(&out_words);
    if out_bigram_run >= 4 && out_bigram_run > src_bigram_run + 1 {
        return true;
    }
    if out_words.len() >= 12 && src_words.len() >= 4 {
        let mut unique = out_words.clone();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() * 3 < out_words.len() {
            return true;
        }
    }
    false
}

/// Pengaman terakhir jika setelah retry masih tersisa ekor pengulangan kata ekstrem (>= 4 kali beruntun).
#[must_use]
pub fn collapse_excessive_word_repeats(source: &str, translated: &str) -> String {
    let src_run = max_consecutive_same_word(&normalized_words(source));
    let allowed_run = src_run.max(2);
    let mut kept: Vec<&str> = Vec::new();
    let mut prev_norm = String::new();
    let mut run = 0usize;

    for raw in translated.split_whitespace() {
        let norm = normalize_token(raw);
        if !norm.is_empty() && norm == prev_norm {
            run += 1;
            if run > allowed_run {
                continue;
            }
        } else {
            prev_norm = norm;
            run = 1;
        }
        kept.push(raw);
    }
    kept.join(" ")
}

fn normalized_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(normalize_token)
        .filter(|w| !w.is_empty())
        .collect()
}

fn normalize_token(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn max_consecutive_same_word(words: &[String]) -> usize {
    let mut best = 0usize;
    let mut cur = 0usize;
    let mut prev = "";
    for w in words {
        if w == prev {
            cur += 1;
        } else {
            prev = w.as_str();
            cur = 1;
        }
        best = best.max(cur);
    }
    best
}

fn max_consecutive_same_bigram(words: &[String]) -> usize {
    if words.len() < 4 {
        return 0;
    }
    let mut best = 0usize;
    for start in 0..words.len().saturating_sub(3) {
        let (a, b) = (&words[start], &words[start + 1]);
        let mut count = 1usize;
        let mut pos = start + 2;
        while pos + 1 < words.len() && &words[pos] == a && &words[pos + 1] == b {
            count += 1;
            pos += 2;
        }
        best = best.max(count);
    }
    best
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
        let (sys_slang, usr) = build_translation_prompts(
            TranslationStyle::Slang,
            Some("en"),
            "id",
            &["Sebelumnya kita sudah janji.".to_string()],
            &batch,
        );
        assert!(sys_slang.contains("gue/lo"));
        assert!(sys_slang.contains("from English"));
        assert!(usr.contains("Context (previous lines"));
        assert!(usr.contains("[0] What are you doing?"));

        let (sys_en, _) =
            build_translation_prompts(TranslationStyle::Casual, Some("ja"), "en", &[], &batch);
        assert!(sys_en.contains("into English"));
    }

    #[test]
    fn detects_word_loops_while_preserving_natural_source_repeats() {
        let src = "Normally I would have already done it by now, but it's";
        let looped = "Biasanya sih, aku udah udah udah udah udah udah udah";
        assert!(has_word_repetition_loop(src, looped));
        assert!(needs_cue_retry(src, Some(looped), "id"));

        let collapsed = collapse_excessive_word_repeats(src, looped);
        assert_eq!(collapsed, "Biasanya sih, aku udah udah");

        let natural_src = "Yeah, yeah, yeah, yeah, yeah, just like that.";
        let natural_out = "Ya, ya, ya, ya, ya, persis gitu.";
        assert!(!has_word_repetition_loop(natural_src, natural_out));
        assert!(!needs_cue_retry(natural_src, Some(natural_out), "id"));
    }

    #[test]
    fn flags_missing_or_untranslated_long_cues_for_retry() {
        assert!(needs_cue_retry(
            "Well, show me what you're doing.",
            None,
            "id"
        ));
        assert!(needs_cue_retry(
            "Well, show me what you're doing.",
            Some("Well, show me what you're doing."),
            "id"
        ));
        assert!(needs_cue_retry("お邪魔します", Some("お邪魔します"), "id"));
        assert!(needs_cue_retry(
            "ケンちゃん久しぶりだね",
            Some("Ken, lama不见了，你长高了不少呢"),
            "id"
        ));
        assert!(needs_cue_retry("うん", Some("[tidak]"), "id"));
        assert!(!needs_cue_retry("Excuse me", Some("お邪魔します"), "ja"));
        assert!(!needs_cue_retry("Okay.", Some("Okay."), "id"));
    }

    #[test]
    fn detects_japanese_and_korean_scripts_from_cues() {
        let ja_cues = vec![SubtitleCue {
            index: 1,
            start_ms: 0,
            end_ms: 1_000,
            text: "お邪魔します".into(),
        }];
        let en_cues = vec![SubtitleCue {
            index: 1,
            start_ms: 0,
            end_ms: 1_000,
            text: "Excuse me".into(),
        }];
        assert_eq!(detect_cues_language(&ja_cues), Some("ja"));
        assert_eq!(detect_cues_language(&en_cues), None);
        let (sys_ja, _) = build_translation_prompts(
            TranslationStyle::Casual,
            Some("ja"),
            "id",
            &[],
            &[(0, "お邪魔します".into())],
        );
        assert!(sys_ja.contains("from Japanese"));
        assert!(sys_ja.contains("お邪魔します"));
    }
}
