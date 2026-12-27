//! Katalog lengkap bahasa yang didukung Whisper (99 bahasa `whisper.cpp`) dan model translasi lokal.

/// Tuple `(kode_iso, label_indonesia, nama_inggris_prompt, didukung_qwen25, khusus_whisper_v3)`.
const LANGUAGES: &[(&str, &str, &str, bool, bool)] = &[
    // Bahasa utama & Asia Tenggara (urutan teratas agar cepat dipilih).
    ("id", "Indonesia", "Indonesian", true, false),
    ("en", "Inggris", "English", true, false),
    ("ja", "Jepang", "Japanese", true, false),
    ("ko", "Korea", "Korean", true, false),
    ("zh", "Mandarin", "Mandarin Chinese", true, false),
    ("yue", "Kanton", "Cantonese", true, true),
    ("ms", "Melayu", "Malay", true, false),
    ("jw", "Jawa", "Javanese", false, false),
    ("su", "Sunda", "Sundanese", false, false),
    ("ar", "Arab", "Arabic", true, false),
    ("th", "Thailand", "Thai", true, false),
    ("vi", "Vietnam", "Vietnamese", true, false),
    ("tl", "Tagalog", "Tagalog", true, false),
    ("es", "Spanyol", "Spanish", true, false),
    ("fr", "Prancis", "French", true, false),
    ("de", "Jerman", "German", true, false),
    ("ru", "Rusia", "Russian", true, false),
    ("it", "Italia", "Italian", true, false),
    ("pt", "Portugis", "Portuguese", true, false),
    ("nl", "Belanda", "Dutch", true, false),
    ("tr", "Turki", "Turkish", true, false),
    ("hi", "Hindi", "Hindi", true, false),
    // Bahasa dunia lainnya (seluruh tabel `g_lang` Whisper).
    ("af", "Afrikaans", "Afrikaans", false, false),
    ("sq", "Albania", "Albanian", false, false),
    ("am", "Amharik", "Amharic", false, false),
    ("hy", "Armenia", "Armenian", false, false),
    ("as", "Assam", "Assamese", false, false),
    ("az", "Azerbaijan", "Azerbaijani", false, false),
    ("ba", "Bashkir", "Bashkir", false, false),
    ("eu", "Basque", "Basque", false, false),
    ("be", "Belarus", "Belarusian", false, false),
    ("bn", "Bengali", "Bengali", true, false),
    ("bs", "Bosnia", "Bosnian", false, false),
    ("br", "Breton", "Breton", false, false),
    ("bg", "Bulgaria", "Bulgarian", false, false),
    ("cs", "Ceko", "Czech", true, false),
    ("da", "Denmark", "Danish", true, false),
    ("et", "Estonia", "Estonian", false, false),
    ("fo", "Faroe", "Faroese", false, false),
    ("fi", "Finlandia", "Finnish", true, false),
    ("gl", "Galisia", "Galician", false, false),
    ("ka", "Georgia", "Georgian", false, false),
    ("gu", "Gujarati", "Gujarati", false, false),
    ("ht", "Haiti", "Haitian Creole", false, false),
    ("ha", "Hausa", "Hausa", false, false),
    ("hu", "Hongaria", "Hungarian", true, false),
    ("he", "Ibrani", "Hebrew", true, false),
    ("is", "Islandia", "Icelandic", false, false),
    ("kn", "Kannada", "Kannada", false, false),
    ("ca", "Katalan", "Catalan", false, false),
    ("kk", "Kazakh", "Kazakh", false, false),
    ("km", "Khmer", "Khmer", false, false),
    ("hr", "Kroasia", "Croatian", false, false),
    ("lo", "Lao", "Lao", false, false),
    ("la", "Latin", "Latin", false, false),
    ("lv", "Latvia", "Latvian", false, false),
    ("ln", "Lingala", "Lingala", false, false),
    ("lt", "Lituania", "Lithuanian", false, false),
    ("lb", "Luksemburg", "Luxembourgish", false, false),
    ("mk", "Makedonia", "Macedonian", false, false),
    ("mg", "Malagasy", "Malagasy", false, false),
    ("ml", "Malayalam", "Malayalam", false, false),
    ("mt", "Malta", "Maltese", false, false),
    ("mi", "Maori", "Maori", false, false),
    ("mr", "Marathi", "Marathi", false, false),
    ("mn", "Mongolia", "Mongolian", false, false),
    ("my", "Myanmar", "Myanmar", false, false),
    ("ne", "Nepal", "Nepali", false, false),
    ("no", "Norwegia", "Norwegian", true, false),
    ("nn", "Nynorsk", "Norwegian Nynorsk", false, false),
    ("oc", "Oksitan", "Occitan", false, false),
    ("ps", "Pashto", "Pashto", false, false),
    ("fa", "Persia", "Persian", true, false),
    ("pl", "Polandia", "Polish", true, false),
    ("pa", "Punjabi", "Punjabi", false, false),
    ("ro", "Rumania", "Romanian", true, false),
    ("sa", "Sanskerta", "Sanskrit", false, false),
    ("sr", "Serbia", "Serbian", false, false),
    ("sn", "Shona", "Shona", false, false),
    ("sd", "Sindhi", "Sindhi", false, false),
    ("si", "Sinhala", "Sinhala", false, false),
    ("sk", "Slowakia", "Slovak", false, false),
    ("sl", "Slovenia", "Slovenian", false, false),
    ("so", "Somali", "Somali", false, false),
    ("sw", "Swahili", "Swahili", false, false),
    ("sv", "Swedia", "Swedish", true, false),
    ("tg", "Tajik", "Tajik", false, false),
    ("ta", "Tamil", "Tamil", false, false),
    ("tt", "Tatar", "Tatar", false, false),
    ("te", "Telugu", "Telugu", false, false),
    ("bo", "Tibet", "Tibetan", false, false),
    ("tk", "Turkmen", "Turkmen", false, false),
    ("uk", "Ukraina", "Ukrainian", true, false),
    ("ur", "Urdu", "Urdu", true, false),
    ("uz", "Uzbek", "Uzbek", false, false),
    ("cy", "Wales", "Welsh", false, false),
    ("yi", "Yiddish", "Yiddish", false, false),
    ("yo", "Yoruba", "Yoruba", false, false),
    ("el", "Yunani", "Greek", true, false),
];

/// Mengembalikan daftar lengkap pilihan bahasa transkripsi sesuai model Whisper yang dipilih.
#[must_use]
pub fn stt_language_options(model_id: &str) -> Vec<&'static str> {
    if model_id == "kotoba-whisper-v2.0-q5_0" {
        return vec!["Otomatis", "Jepang"];
    }
    let allow_v3_only = model_id.starts_with("large-v3");
    let mut out = Vec::with_capacity(LANGUAGES.len() + 1);
    out.push("Otomatis");
    for &(.., label, _, _, v3_only) in LANGUAGES {
        if v3_only && !allow_v3_only {
            continue;
        }
        out.push(label);
    }
    out
}

/// Daftar bahasa sumber yang didukung oleh model translasi GGUF yang dipilih.
#[must_use]
pub fn translator_source_language_options(model_id: &str) -> Vec<&'static str> {
    let mut out = vec!["Otomatis"];
    out.extend(translator_target_language_options(model_id));
    out
}

/// Daftar bahasa target translasi yang didukung oleh model GGUF yang dipilih (default: `Indonesia`).
#[must_use]
pub fn translator_target_language_options(model_id: &str) -> Vec<&'static str> {
    let qwen_only = model_id.starts_with("qwen2.5");
    LANGUAGES
        .iter()
        .filter(|&&(_, _, _, qwen_ok, _)| !qwen_only || qwen_ok)
        .map(|&(_, label, ..)| label)
        .collect()
}

#[must_use]
pub fn language_label_to_code(label: &str) -> Option<&'static str> {
    let trimmed = label.trim();
    if trimmed.eq_ignore_ascii_case("Otomatis") {
        return None;
    }
    LANGUAGES
        .iter()
        .find(|&&(_, lbl, ..)| lbl.eq_ignore_ascii_case(trimmed))
        .map(|&(code, ..)| code)
}

#[must_use]
pub fn language_code_name(code: &str) -> Option<&'static str> {
    let trimmed = code.trim();
    LANGUAGES
        .iter()
        .find(|&&(c, ..)| c.eq_ignore_ascii_case(trimmed))
        .map(|&(_, _, name, ..)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stt_and_translator_languages_match_model_capabilities() {
        assert_eq!(
            stt_language_options("kotoba-whisper-v2.0-q5_0"),
            vec!["Otomatis", "Jepang"]
        );
        let small_langs = stt_language_options("small");
        assert_eq!(small_langs[0], "Otomatis");
        assert_eq!(small_langs.len(), 99);
        assert!(!small_langs.contains(&"Kanton"));
        let v3_langs = stt_language_options("large-v3-turbo-q5_0");
        assert_eq!(v3_langs.len(), 100);
        assert!(v3_langs.contains(&"Kanton"));

        let qwen_targets = translator_target_language_options("qwen2.5-7b-abliterated");
        assert_eq!(qwen_targets[0], "Indonesia");
        assert!(qwen_targets.len() >= 29);
        let gemma_targets = translator_target_language_options("gemma-3-4b-abliterated");
        assert_eq!(gemma_targets.len(), LANGUAGES.len());
        assert_eq!(language_label_to_code("Melayu"), Some("ms"));
        assert_eq!(language_code_name("jw"), Some("Javanese"));
    }
}
