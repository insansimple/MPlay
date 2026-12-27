//! Katalog model lokal Whisper beserta rekomendasi berbasis RAM/VRAM (Plan 16).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhisperModelSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub file_name: &'static str,
    pub approx_size_mb: u32,
    pub min_ram_mb: u32,
    pub sha256_hint: &'static str,
    pub download_url: &'static str,
    pub quantized: bool,
}

const MODELS: &[WhisperModelSpec] = &[
    WhisperModelSpec {
        id: "tiny",
        display_name: "Tiny (Sangat cepat, akurasi dasar)",
        file_name: "ggml-tiny.bin",
        approx_size_mb: 75,
        min_ram_mb: 1_024,
        sha256_hint: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin",
        quantized: false,
    },
    WhisperModelSpec {
        id: "base",
        display_name: "Base (Cepat, seimbang untuk dialog ringan)",
        file_name: "ggml-base.bin",
        approx_size_mb: 142,
        min_ram_mb: 2_048,
        sha256_hint: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
        quantized: false,
    },
    WhisperModelSpec {
        id: "small",
        display_name: "Small (Akurasi baik, direkomendasikan)",
        file_name: "ggml-small.bin",
        approx_size_mb: 466,
        min_ram_mb: 4_096,
        sha256_hint: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
        quantized: false,
    },
    WhisperModelSpec {
        id: "small-q5_1",
        display_name: "Small Q5 (Hemat RAM/disk)",
        file_name: "ggml-small-q5_1.bin",
        approx_size_mb: 181,
        min_ram_mb: 2_048,
        sha256_hint: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        quantized: true,
    },
    WhisperModelSpec {
        id: "medium-q5_0",
        display_name: "Medium Q5 (Akurasi tinggi, hemat VRAM)",
        file_name: "ggml-medium-q5_0.bin",
        approx_size_mb: 514,
        min_ram_mb: 6_144,
        sha256_hint: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q5_0.bin",
        quantized: true,
    },
    WhisperModelSpec {
        id: "large-v3-turbo-q5_0",
        display_name: "Large v3 Turbo Q5 (Terbaik & cepat di GPU)",
        file_name: "ggml-large-v3-turbo-q5_0.bin",
        approx_size_mb: 547,
        min_ram_mb: 8_192,
        sha256_hint: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        quantized: true,
    },
    WhisperModelSpec {
        id: "large-v3-q5_0",
        display_name: "Large v3 Q5 (Akurasi penuh multi-bahasa)",
        file_name: "ggml-large-v3-q5_0.bin",
        approx_size_mb: 1_031,
        min_ram_mb: 8_192,
        sha256_hint: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
        download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin",
        quantized: true,
    },
    WhisperModelSpec {
        id: "kotoba-whisper-v2.0-q5_0",
        display_name: "Kotoba Whisper v2.0 Q5 (Khusus Bahasa Jepang)",
        file_name: "ggml-kotoba-whisper-v2.0-q5_0.bin",
        approx_size_mb: 513,
        min_ram_mb: 6_144,
        sha256_hint: "4a3b92192b5d3578ff854a5876213e2e27af0c2d357492c2d14271e82c303658",
        download_url: "https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0-q5_0.bin",
        quantized: true,
    },
];

pub const TRANSLATOR_MODEL_ID: &str = "gemma-3-4b-abliterated";

const TRANSLATOR_MODELS: &[WhisperModelSpec] = &[
    WhisperModelSpec {
        id: "gemma-3-4b-abliterated",
        display_name: "Gemma 3 4B Abliterated Q4 (Rekomendasi Terjemah ID)",
        file_name: "mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf",
        approx_size_mb: 2_375,
        min_ram_mb: 4_096,
        sha256_hint: "1b18347ba3e998aa2fd4e21172369daa2f772aa0a228e3ed9136378346ccf3b7",
        download_url: "https://huggingface.co/bartowski/mlabonne_gemma-3-4b-it-abliterated-GGUF/resolve/main/mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf",
        quantized: true,
    },
    WhisperModelSpec {
        id: "qwen2.5-7b-abliterated",
        display_name: "Qwen2.5 7B Abliterated Q4 (Akurasi Tinggi EN/JA/KO -> ID)",
        file_name: "Qwen2.5-7B-Instruct-abliterated-v2.Q4_K_M.gguf",
        approx_size_mb: 4_466,
        min_ram_mb: 6_144,
        sha256_hint: "da9272f09cd51d27aaadf37c1a2a3e079763682688aa1601d7406062b0caa5aa",
        download_url: "https://huggingface.co/QuantFactory/Qwen2.5-7B-Instruct-abliterated-v2-GGUF/resolve/main/Qwen2.5-7B-Instruct-abliterated-v2.Q4_K_M.gguf",
        quantized: true,
    },
    WhisperModelSpec {
        id: "qwen2.5-3b-abliterated",
        display_name: "Qwen2.5 3B Abliterated Q4 (Ringan; kurang akurat untuk JA/KO)",
        file_name: "Qwen2.5-3B-Instruct-abliterated.Q4_K_M.gguf",
        approx_size_mb: 1_841,
        min_ram_mb: 4_096,
        sha256_hint: "c771d34ef5ad81f3a2ffb44a747c61de35b7ea2cc1fa522d9613e872a6dfe9eb",
        download_url: "https://huggingface.co/mradermacher/Qwen2.5-3B-Instruct-abliterated-GGUF/resolve/main/Qwen2.5-3B-Instruct-abliterated.Q4_K_M.gguf",
        quantized: true,
    },
];

impl WhisperModelSpec {
    /// Mengembalikan judul ringkas dan deskripsi peran 1 baris untuk dropdown Model 2 baris.
    #[must_use]
    pub fn ui_option_meta(&self) -> (&'static str, &'static str) {
        match self.id {
            "tiny" => ("Tiny", "Sangat cepat, akurasi dasar"),
            "base" => ("Base", "Cepat, dialog ringan"),
            "small" => ("Small", "Akurasi baik, standar"),
            "small-q5_1" => ("Small Q5", "Hemat RAM dan disk"),
            "medium-q5_0" => ("Medium Q5", "Akurasi tinggi, hemat VRAM"),
            "large-v3-turbo-q5_0" => ("Large v3 Turbo Q5", "Cepat di GPU, multi-bahasa"),
            "large-v3-q5_0" => ("Large v3 Q5", "Akurasi penuh, multi-bahasa"),
            "kotoba-whisper-v2.0-q5_0" => ("Kotoba v2.0 Q5", "Khusus Bahasa Jepang"),
            "gemma-3-4b-abliterated" => ("Gemma 3 4B Q4", "Translasi cepat EN dan umum"),
            "qwen2.5-7b-abliterated" => ("Qwen 2.5 7B Q4", "Akurasi tinggi EN/JA/KO"),
            "qwen2.5-3b-abliterated" => ("Qwen 2.5 3B Q4", "Translasi ringan, dasar"),
            _ => (self.display_name, ""),
        }
    }

    #[must_use]
    pub fn is_translator(&self) -> bool {
        TRANSLATOR_MODELS.iter().any(|m| m.id == self.id)
    }
}

pub use super::languages::{
    language_label_to_code, stt_language_options, translator_source_language_options,
    translator_target_language_options,
};

#[must_use]
pub const fn catalog() -> &'static [WhisperModelSpec] {
    MODELS
}

#[must_use]
pub const fn translator_catalog() -> &'static [WhisperModelSpec] {
    TRANSLATOR_MODELS
}

#[must_use]
pub fn all_models() -> Vec<&'static WhisperModelSpec> {
    MODELS.iter().chain(TRANSLATOR_MODELS.iter()).collect()
}

#[must_use]
pub fn find_model(id: &str) -> Option<&'static WhisperModelSpec> {
    MODELS
        .iter()
        .chain(TRANSLATOR_MODELS.iter())
        .find(|m| m.id == id)
}

/// Merekomendasikan model terbaik berdasarkan RAM/VRAM yang tersedia dalam MB.
#[must_use]
pub fn recommend_model(available_ram_mb: u32, has_gpu: bool) -> &'static WhisperModelSpec {
    let target_id = if has_gpu && available_ram_mb >= 8_192 {
        "large-v3-turbo-q5_0"
    } else if available_ram_mb >= 6_144 {
        "medium-q5_0"
    } else if available_ram_mb >= 4_096 {
        "small"
    } else if available_ram_mb >= 2_048 {
        "base"
    } else {
        "tiny"
    };
    find_model(target_id).unwrap_or(&MODELS[0])
}

/// Memilih ID model transkripsi awal terbaik yang sudah terpasang (mendahulukan model multi-bahasa
/// sebelum model khusus satu bahasa seperti `kotoba-whisper-v2.0-q5_0`).
#[must_use]
pub fn default_installed_stt_model_id<F>(mut is_installed: F) -> &'static str
where
    F: FnMut(&str) -> bool,
{
    const PRIORITY: &[&str] = &[
        "small",
        "large-v3-q5_0",
        "large-v3-turbo-q5_0",
        "medium-q5_0",
        "small-q5_1",
        "base",
        "tiny",
        "kotoba-whisper-v2.0-q5_0",
    ];
    PRIORITY
        .iter()
        .copied()
        .find(|id| find_model(id).is_some_and(|m| is_installed(m.file_name)))
        .unwrap_or("small")
}

/// Memilih ID model translasi awal terbaik yang sudah terpasang (7B -> Gemma 4B -> 3B).
#[must_use]
pub fn default_installed_translator_model_id<F>(mut is_installed: F) -> &'static str
where
    F: FnMut(&str) -> bool,
{
    const PRIORITY: &[&str] = &[
        "qwen2.5-7b-abliterated",
        "gemma-3-4b-abliterated",
        "qwen2.5-3b-abliterated",
    ];
    PRIORITY
        .iter()
        .copied()
        .find(|id| find_model(id).is_some_and(|m| is_installed(m.file_name)))
        .unwrap_or(TRANSLATOR_MODEL_ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommends_models_for_low_mid_and_high_memory() {
        assert_eq!(recommend_model(1_024, false).id, "tiny");
        assert_eq!(recommend_model(2_500, false).id, "base");
        assert_eq!(recommend_model(4_096, false).id, "small");
        assert_eq!(recommend_model(6_144, false).id, "medium-q5_0");
        assert_eq!(recommend_model(12_288, true).id, "large-v3-turbo-q5_0");
        assert!(find_model("small-q5_1").unwrap().quantized);
        assert_eq!(
            find_model("kotoba-whisper-v2.0-q5_0")
                .unwrap()
                .ui_option_meta(),
            ("Kotoba v2.0 Q5", "Khusus Bahasa Jepang")
        );
        assert_eq!(
            stt_language_options("kotoba-whisper-v2.0-q5_0"),
            &["Otomatis", "Jepang"]
        );
        assert!(stt_language_options("small").contains(&"Inggris"));
        assert_eq!(
            translator_target_language_options("qwen2.5-7b-abliterated")[0],
            "Indonesia"
        );
        assert_eq!(language_label_to_code("Jepang"), Some("ja"));
        assert_eq!(language_label_to_code("Otomatis"), None);
        assert!(
            find_model("gemma-3-4b-abliterated")
                .unwrap()
                .is_translator()
        );
        assert!(!find_model("small").unwrap().is_translator());
        assert!(find_model("large-v3-q5_0").is_some());
        assert_eq!(
            find_model(TRANSLATOR_MODEL_ID).unwrap().file_name,
            "mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf"
        );
        assert_eq!(
            default_installed_stt_model_id(|f| {
                f == "ggml-kotoba-whisper-v2.0-q5_0.bin" || f == "ggml-large-v3-turbo-q5_0.bin"
            }),
            "large-v3-turbo-q5_0"
        );
        assert_eq!(
            default_installed_stt_model_id(|f| f == "ggml-kotoba-whisper-v2.0-q5_0.bin"),
            "kotoba-whisper-v2.0-q5_0"
        );
        assert_eq!(
            default_installed_translator_model_id(|f| {
                f == "mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf"
                    || f == "Qwen2.5-7B-Instruct-abliterated-v2.Q4_K_M.gguf"
            }),
            "qwen2.5-7b-abliterated"
        );
        assert_eq!(all_models().len(), MODELS.len() + TRANSLATOR_MODELS.len());
    }
}
