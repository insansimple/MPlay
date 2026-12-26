//! Domain setup & katalog unduh awal engine runtime sidecar (`libmpv`, `ffmpeg`, `whisper-cli`, `yt-dlp`).
//! Model Whisper tetap dikelola terpisah lewat katalog model AI.

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineKind {
    LibMpv,
    Ffmpeg,
    WhisperCli,
    LlamaServer,
    YtDlp,
}

impl EngineKind {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::LibMpv => "libmpv",
            Self::Ffmpeg => "ffmpeg",
            Self::WhisperCli => "whisper-cli",
            Self::LlamaServer => "llama-server",
            Self::YtDlp => "yt-dlp",
        }
    }

    #[must_use]
    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "libmpv" => Some(Self::LibMpv),
            "ffmpeg" => Some(Self::Ffmpeg),
            "whisper-cli" => Some(Self::WhisperCli),
            "llama-server" => Some(Self::LlamaServer),
            "yt-dlp" => Some(Self::YtDlp),
            _ => None,
        }
    }

    #[must_use]
    pub const fn subdir_name(self) -> &'static str {
        match self {
            Self::LibMpv => "mpv",
            Self::Ffmpeg => "ffmpeg",
            Self::WhisperCli => "whisper",
            Self::LlamaServer => "llama",
            Self::YtDlp => "yt-dlp",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnginePackageSpec {
    pub kind: EngineKind,
    pub display_name: &'static str,
    pub role_summary: &'static str,
    pub license_label: &'static str,
    pub archive_name: &'static str,
    pub download_url: &'static str,
    pub sha256: &'static str,
    pub approx_size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhisperAcceleration {
    Cpu,
    Vulkan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineInstallStatus {
    Available(String),
    NeedsGpuUpgrade(String),
    Missing,
    Downloading { downloaded: u64, total: u64 },
    Verifying,
    Extracting,
    Failed(String),
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EngineSetupError {
    #[error("unduhan engine dibatalkan")]
    Canceled,
    #[error(
        "unduh otomatis hanya tersedia untuk Windows x64; gunakan paket sistem OS atau pilih manual"
    )]
    UnsupportedPlatform,
    #[error("checksum SHA-256 tidak cocok (diharapkan {expected}, didapat {actual})")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("gagal mengunduh arsip engine: {0}")]
    Network(String),
    #[error("gagal mengekstrak arsip engine: {0}")]
    Extract(String),
    #[error("berkas sumber yang dipilih tidak sesuai komponen ({0})")]
    InvalidManualFile(String),
    #[error("galat sistem berkas: {0}")]
    Io(String),
}

const SPECS: &[EnginePackageSpec] = &[
    EnginePackageSpec {
        kind: EngineKind::LibMpv,
        display_name: "Engine Pemutar (libmpv)",
        role_summary: "Pemutaran video 4K/HW, audio, streaming Radio & TV, serta preview Subtitle Studio.",
        license_label: "GPLv2+ / LGPL",
        archive_name: "mpv-dev-x86_64-20261210-git-afd386480c.7z",
        download_url: "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z",
        sha256: "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5",
        approx_size_bytes: 32_156_873,
    },
    EnginePackageSpec {
        kind: EngineKind::Ffmpeg,
        display_name: "FFmpeg & FFprobe",
        role_summary: "Konverter video/audio/gambar, dekode HEIC, ekstraksi audio WAV, dan waveform.",
        license_label: "GPLv3 (--enable-gpl --enable-version3)",
        archive_name: "ffmpeg-9.1-essentials_build.zip",
        download_url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
        sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
        approx_size_bytes: 119_467_219,
    },
    EnginePackageSpec {
        kind: EngineKind::WhisperCli,
        display_name: "Whisper Engine (CPU)",
        role_summary: "Engine transkripsi suara lokal untuk Subtitle Studio (tanpa bundel file model).",
        license_label: "MIT + SDL2 Zlib",
        archive_name: "whisper-bin-x64.zip",
        download_url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        approx_size_bytes: 9_168_428,
    },
    EnginePackageSpec {
        kind: EngineKind::YtDlp,
        display_name: "YouTube Engine (yt-dlp)",
        role_summary: "Pencarian, resolusi video/audio, streaming YouTube di libmpv, dan unduhan lokal.",
        license_label: "Unlicense",
        archive_name: "yt-dlp.exe",
        download_url: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe",
        sha256: "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
        approx_size_bytes: 23_676_803,
    },
    EnginePackageSpec {
        kind: EngineKind::LlamaServer,
        display_name: "Engine Terjemahan Lokal (llama.cpp)",
        role_summary: "Menjalankan model terjemahan subtitle lokal (Qwen2.5-3B GGUF) untuk mode Terjemahkan ke ID.",
        license_label: "MIT (ggml-org/llama.cpp)",
        archive_name: "llama-b13718-bin-win-cpu-x64.zip",
        download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b13718/llama-b13718-bin-win-cpu-x64.zip",
        sha256: "ca89c205048e38ec40f2408b8b9d1b5092db20c12e1ad4c71596c2c6f96a5c78",
        approx_size_bytes: 27_791_604,
    },
];

const LLAMA_VULKAN_SPEC: EnginePackageSpec = EnginePackageSpec {
    kind: EngineKind::LlamaServer,
    display_name: "Engine Terjemahan Lokal (llama.cpp Vulkan)",
    role_summary: "Akselerasi GPU Vulkan untuk menerjemahkan subtitle lokal (Qwen2.5-3B GGUF) ke Bahasa Indonesia.",
    license_label: "MIT (ggml-org/llama.cpp Vulkan)",
    archive_name: "llama-b13718-bin-win-vulkan-x64.zip",
    download_url: "https://github.com/ggml-org/llama.cpp/releases/download/b13718/llama-b13718-bin-win-vulkan-x64.zip",
    sha256: "5d23e70dfc05201518b05ec7d5b3f475c8a068febf9faf86e79d6d717597f5af",
    approx_size_bytes: 31_191_918,
};

const WHISPER_VULKAN_SPEC: EnginePackageSpec = EnginePackageSpec {
    kind: EngineKind::WhisperCli,
    display_name: "Whisper Engine (GPU Vulkan)",
    role_summary: "Engine transkripsi lokal dengan akselerasi GPU Vulkan (AMD/NVIDIA/Intel) untuk Subtitle Studio.",
    license_label: "MIT (whisper.cpp b5907 Vulkan)",
    archive_name: "whisper-vulkan-b5907-win64.zip",
    download_url: "https://github.com/insansimple/MPlay/releases/download/whisper-vulkan-b5907/whisper-vulkan-b5907-win64.zip",
    sha256: "6ede3fe7a051bc8e95c43590e18da9b31b8ebca2360da44bad5b7f9677be5bc6",
    approx_size_bytes: 17_463_367,
};

#[must_use]
pub fn all_engine_specs() -> &'static [EnginePackageSpec] {
    SPECS
}

/// Menentukan apakah GPU host mendukung akselerasi Vulkan (AMD, NVIDIA, Intel) atau jatuh ke CPU.
#[must_use]
pub fn classify_gpu_for_whisper(gpu_name: Option<&str>) -> WhisperAcceleration {
    let Some(raw) = gpu_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return WhisperAcceleration::Cpu;
    };
    let lower = raw.to_ascii_lowercase();
    let is_virtual = lower.contains("microsoft basic")
        || lower.contains("virtual")
        || lower.contains("parsec")
        || lower.contains("idd")
        || lower.contains("remote")
        || lower.contains("vnc")
        || lower.contains("rdp");
    if is_virtual {
        return WhisperAcceleration::Cpu;
    }
    WhisperAcceleration::Vulkan
}

#[must_use]
pub fn spec_for_kind_and_gpu(
    kind: EngineKind,
    gpu_name: Option<&str>,
) -> &'static EnginePackageSpec {
    match kind {
        EngineKind::LibMpv => &SPECS[0],
        EngineKind::Ffmpeg => &SPECS[1],
        EngineKind::WhisperCli => match classify_gpu_for_whisper(gpu_name) {
            WhisperAcceleration::Vulkan => &WHISPER_VULKAN_SPEC,
            WhisperAcceleration::Cpu => &SPECS[2],
        },
        EngineKind::LlamaServer => match classify_gpu_for_whisper(gpu_name) {
            WhisperAcceleration::Vulkan => &LLAMA_VULKAN_SPEC,
            WhisperAcceleration::Cpu => &SPECS[4],
        },
        EngineKind::YtDlp => &SPECS[3],
    }
}

#[must_use]
pub fn expected_manual_filename(kind: EngineKind) -> &'static str {
    if cfg!(windows) {
        match kind {
            EngineKind::LibMpv => "libmpv-2.dll",
            EngineKind::Ffmpeg => "ffmpeg.exe",
            EngineKind::WhisperCli => "whisper-cli.exe",
            EngineKind::LlamaServer => "llama-server.exe",
            EngineKind::YtDlp => "yt-dlp.exe",
        }
    } else {
        match kind {
            EngineKind::LibMpv => "libmpv.so",
            EngineKind::Ffmpeg => "ffmpeg",
            EngineKind::WhisperCli => "whisper-cli",
            EngineKind::LlamaServer => "llama-server",
            EngineKind::YtDlp => "yt-dlp",
        }
    }
}

#[must_use]
pub fn progress_ratio(downloaded: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    ((downloaded as f64) / (total as f64)).clamp(0.0, 1.0) as f32
}

#[must_use]
pub fn missing_engines_count(statuses: &[EngineInstallStatus]) -> usize {
    statuses
        .iter()
        .filter(|s| {
            matches!(
                s,
                EngineInstallStatus::Missing | EngineInstallStatus::Failed(_)
            )
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_all_four_engines_with_valid_sha256_and_ids() {
        let specs = all_engine_specs();
        assert_eq!(specs.len(), 5);
        for spec in specs {
            assert_eq!(EngineKind::from_id(spec.kind.id()), Some(spec.kind));
            assert_eq!(spec.sha256.len(), 64, "{}", spec.kind.id());
            assert!(spec.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(spec.download_url.starts_with("https://"));
        }
        assert_eq!(EngineKind::from_id("unknown"), None);
        assert_eq!(
            classify_gpu_for_whisper(Some("AMD Radeon RX 6800 XT")),
            WhisperAcceleration::Vulkan
        );
        assert_eq!(
            classify_gpu_for_whisper(Some("NVIDIA GeForce RTX 4060")),
            WhisperAcceleration::Vulkan
        );
        assert_eq!(
            classify_gpu_for_whisper(Some("Intel(R) Arc(TM) A770 Graphics")),
            WhisperAcceleration::Vulkan
        );
        assert_eq!(
            classify_gpu_for_whisper(Some("Microsoft Basic Display Adapter")),
            WhisperAcceleration::Cpu
        );
        assert_eq!(classify_gpu_for_whisper(None), WhisperAcceleration::Cpu);
        assert_eq!(
            spec_for_kind_and_gpu(EngineKind::WhisperCli, Some("AMD Radeon RX 6800 XT")).sha256,
            WHISPER_VULKAN_SPEC.sha256
        );
        assert_eq!(
            spec_for_kind_and_gpu(EngineKind::WhisperCli, None).sha256,
            SPECS[2].sha256
        );
    }

    #[test]
    fn computes_progress_and_missing_count_safely() {
        assert_eq!(progress_ratio(50, 0), 0.0);
        assert!((progress_ratio(50, 100) - 0.5).abs() < 0.001);
        assert_eq!(progress_ratio(200, 100), 1.0);

        let statuses = vec![
            EngineInstallStatus::Available("ok".into()),
            EngineInstallStatus::Missing,
            EngineInstallStatus::Failed("timeout".into()),
        ];
        assert_eq!(missing_engines_count(&statuses), 2);
    }
}
