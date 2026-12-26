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
];

pub const TRANSLATOR_MODEL_ID: &str = "gemma-3-4b-abliterated";

const TRANSLATOR_MODELS: &[WhisperModelSpec] = &[
    WhisperModelSpec {
        id: "gemma-3-4b-abliterated",
        display_name: "Gemma 3 4B Abliterated Q4 (Rekomendasi Terjemah ID & 18+)",
        file_name: "mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf",
        approx_size_mb: 2_375,
        min_ram_mb: 4_096,
        sha256_hint: "1b18347ba3e998aa2fd4e21172369daa2f772aa0a228e3ed9136378346ccf3b7",
        download_url: "https://huggingface.co/bartowski/mlabonne_gemma-3-4b-it-abliterated-GGUF/resolve/main/mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf",
        quantized: true,
    },
    WhisperModelSpec {
        id: "qwen2.5-7b-abliterated",
        display_name: "Qwen2.5 7B Abliterated Q4 (Akurasi Tinggi EN/JA/KO -> ID & 18+)",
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
            find_model(TRANSLATOR_MODEL_ID).unwrap().file_name,
            "mlabonne_gemma-3-4b-it-abliterated-Q4_K_M.gguf"
        );
        assert_eq!(all_models().len(), MODELS.len() + TRANSLATOR_MODELS.len());
    }
}
