//! Perencanaan eksekusi transkripsi dinamis berdasarkan CPU, RAM, dan kemampuan GPU sidecar.

use super::ComputeBackend;

pub const DEFAULT_SEGMENT_SECS: u64 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidecarGpuBackend {
    Cuda,
    Vulkan,
    OpenCl,
    Sycl,
}

impl SidecarGpuBackend {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cuda => "CUDA",
            Self::Vulkan => "Vulkan",
            Self::OpenCl => "OpenCL",
            Self::Sycl => "SYCL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareProfile {
    pub physical_cores: u16,
    pub logical_threads: u16,
    pub available_ram_mb: u64,
    pub total_ram_mb: u64,
    pub gpu_name: Option<String>,
    pub sidecar_gpu_backend: Option<SidecarGpuBackend>,
    pub has_whisper_server: bool,
}

impl Default for HardwareProfile {
    fn default() -> Self {
        Self {
            physical_cores: 4,
            logical_threads: 4,
            available_ram_mb: 0,
            total_ram_mb: 0,
            gpu_name: None,
            sidecar_gpu_backend: None,
            has_whisper_server: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionPlan {
    pub use_gpu: bool,
    pub workers: usize,
    pub threads_per_worker: u16,
    pub chunk_secs: u64,
    pub prefer_server: bool,
    pub device_summary: String,
    pub fallback_warning: Option<String>,
}

/// Mengurai input durasi segmen transkripsi dalam detik; kosong/tidak valid kembali ke 90 dtk.
#[must_use]
pub fn parse_segment_secs(raw: &str) -> u64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_SEGMENT_SECS;
    }
    trimmed.parse::<u64>().unwrap_or(DEFAULT_SEGMENT_SECS)
}

/// Menimpa ukuran segmen pada rencana eksekusi agar mengikuti isian pengguna dan memperbarui ringkasan.
#[must_use]
pub fn apply_segment_override(mut plan: ExecutionPlan, segment_secs: Option<u64>) -> ExecutionPlan {
    let Some(secs) = segment_secs else {
        return plan;
    };
    plan.chunk_secs = secs;
    let seg_label = if secs == 0 {
        "segmen utuh".to_string()
    } else {
        format!("segmen {secs} dtk")
    };
    if let Some(prefix) = plan
        .device_summary
        .strip_suffix("segmen 90 dtk")
        .or_else(|| plan.device_summary.strip_suffix("segmen 15 mnt"))
    {
        plan.device_summary = format!("{prefix}{seg_label}");
    } else {
        plan.device_summary = format!("{} · {seg_label}", plan.device_summary);
    }
    plan
}

/// Menghitung rencana eksekusi optimal secara dinamis dari profil perangkat keras host & sidecar.
#[must_use]
pub fn plan_execution(
    profile: &HardwareProfile,
    requested: ComputeBackend,
    user_threads: u16,
    model_size_mb: u64,
    audio_duration_secs: u64,
) -> ExecutionPlan {
    let gpu_ready = profile.sidecar_gpu_backend.is_some();
    if gpu_ready && !matches!(requested, ComputeBackend::Cpu { .. }) {
        let gpu_kind = profile
            .sidecar_gpu_backend
            .map_or("GPU", SidecarGpuBackend::label);
        let threads = profile.physical_cores.clamp(2, 6);
        let prefer_server = profile.has_whisper_server;
        let chunk_secs = if prefer_server { 90 } else { 900 };
        let seg_label = if prefer_server {
            "segmen 90 dtk"
        } else {
            "segmen 15 mnt"
        };
        let gpu_label = profile
            .gpu_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or_else(
                || format!("GPU {gpu_kind}"),
                |n| format!("GPU {gpu_kind} ({n})"),
            );
        return ExecutionPlan {
            use_gpu: true,
            workers: 1,
            threads_per_worker: threads,
            chunk_secs,
            prefer_server,
            device_summary: format!("{gpu_label} · {seg_label}"),
            fallback_warning: None,
        };
    }

    let fallback_warning = if !gpu_ready && matches!(requested, ComputeBackend::Gpu) {
        Some(match profile.gpu_name.as_deref() {
            Some(g) if !g.is_empty() => format!(
                "GPU ({g}) terdeteksi, tetapi sidecar whisper belum membawa backend CUDA/Vulkan; beralih otomatis ke CPU paralel"
            ),
            _ => "Sidecar GPU tidak tersedia; beralih otomatis ke CPU paralel".into(),
        })
    } else if !gpu_ready && matches!(requested, ComputeBackend::Auto) {
        Some(build_cpu_auto_notice(profile))
    } else {
        None
    };

    plan_cpu_execution(
        profile,
        requested,
        user_threads,
        model_size_mb,
        audio_duration_secs,
        fallback_warning,
    )
}

fn build_cpu_auto_notice(profile: &HardwareProfile) -> String {
    let cores = profile.physical_cores.max(1);
    match profile.gpu_name.as_deref().filter(|s| !s.is_empty()) {
        Some(gpu) => format!(
            "CPU {cores} core otomatis (sidecar tanpa DLL GPU untuk {gpu}); paralel & server RAM aktif"
        ),
        None => format!("CPU {cores} core otomatis (mode paralel & cache model RAM)"),
    }
}

fn plan_cpu_execution(
    profile: &HardwareProfile,
    requested: ComputeBackend,
    user_threads: u16,
    model_size_mb: u64,
    audio_duration_secs: u64,
    fallback_warning: Option<String>,
) -> ExecutionPlan {
    let budget = resolve_cpu_budget(profile, requested, user_threads);
    let per_worker_mb = model_size_mb.saturating_mul(2).saturating_add(256).max(384);
    let max_by_ram = if profile.available_ram_mb == 0 {
        2
    } else {
        (profile.available_ram_mb.saturating_sub(1_024) / per_worker_mb).max(1) as usize
    };

    let prefer_server = profile.has_whisper_server;
    let short_audio = audio_duration_secs > 0 && audio_duration_secs <= 300;
    let target_workers = if short_audio {
        1
    } else if budget >= 16 {
        4
    } else if budget >= 12 {
        3
    } else if budget >= 4 {
        2
    } else {
        1
    };

    let mut workers = target_workers.min(max_by_ram).max(1);
    if !prefer_server && model_size_mb >= 400 {
        workers = workers.min(2);
    }
    let threads_per_worker = (budget / (workers as u16)).max(if workers > 1 { 2 } else { 1 });
    let chunk_secs = if prefer_server { 90 } else { 900 };

    let mode_tag = if prefer_server {
        "model di RAM"
    } else {
        "segmen 15 mnt"
    };
    let device_summary = if workers > 1 {
        format!(
            "CPU {} core · {workers} worker × {threads_per_worker} thread ({mode_tag})",
            profile.physical_cores.max(1)
        )
    } else {
        format!(
            "CPU {} core · {threads_per_worker} thread ({mode_tag})",
            profile.physical_cores.max(1)
        )
    };

    ExecutionPlan {
        use_gpu: false,
        workers,
        threads_per_worker,
        chunk_secs,
        prefer_server,
        device_summary,
        fallback_warning,
    }
}

fn resolve_cpu_budget(
    profile: &HardwareProfile,
    requested: ComputeBackend,
    user_threads: u16,
) -> u16 {
    if user_threads > 0 {
        return user_threads.clamp(1, 32);
    }
    if let ComputeBackend::Cpu { threads } = requested
        && threads > 0
    {
        return threads.clamp(1, 32);
    }
    let auto_cores = profile
        .physical_cores
        .max(profile.logical_threads / 2)
        .max(1);
    auto_cores.clamp(2, 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_gpu_when_sidecar_backend_is_present() {
        let profile = HardwareProfile {
            physical_cores: 8,
            logical_threads: 16,
            available_ram_mb: 16_000,
            total_ram_mb: 32_000,
            gpu_name: Some("RTX 4060".into()),
            sidecar_gpu_backend: Some(SidecarGpuBackend::Cuda),
            has_whisper_server: true,
        };
        let plan = plan_execution(&profile, ComputeBackend::Auto, 0, 547, 6_120);
        assert!(plan.use_gpu);
        assert_eq!(plan.workers, 1);
        assert_eq!(plan.chunk_secs, 90);
        assert!(plan.fallback_warning.is_none());
    }

    #[test]
    fn adapts_parallel_workers_to_cores_ram_and_duration() {
        let mid = HardwareProfile {
            physical_cores: 4,
            logical_threads: 8,
            available_ram_mb: 12_000,
            total_ram_mb: 24_000,
            gpu_name: Some("Intel UHD 620".into()),
            sidecar_gpu_backend: None,
            has_whisper_server: true,
        };
        let p_long = plan_execution(&mid, ComputeBackend::Auto, 0, 142, 6_120);
        assert!(!p_long.use_gpu);
        assert_eq!(p_long.workers, 2);
        assert_eq!(p_long.threads_per_worker, 2);
        assert_eq!(p_long.chunk_secs, 90);

        let p_short = plan_execution(&mid, ComputeBackend::Auto, 0, 142, 180);
        assert_eq!(p_short.workers, 1);
        assert_eq!(p_short.threads_per_worker, 4);

        let low_ram = HardwareProfile {
            available_ram_mb: 1_400,
            ..mid.clone()
        };
        let p_low = plan_execution(&low_ram, ComputeBackend::Auto, 0, 500, 6_120);
        assert_eq!(p_low.workers, 1);
    }

    #[test]
    fn uses_fifteen_minute_chunks_when_server_missing() {
        let p = HardwareProfile {
            physical_cores: 8,
            logical_threads: 16,
            available_ram_mb: 16_000,
            total_ram_mb: 32_000,
            gpu_name: None,
            sidecar_gpu_backend: None,
            has_whisper_server: false,
        };
        let plan = plan_execution(&p, ComputeBackend::Cpu { threads: 0 }, 0, 142, 6_120);
        assert_eq!(plan.chunk_secs, 900);
        assert!(!plan.prefer_server);
    }

    #[test]
    fn parses_and_applies_dynamic_segment_duration() {
        assert_eq!(parse_segment_secs(""), 90);
        assert_eq!(parse_segment_secs("abc"), 90);
        assert_eq!(parse_segment_secs("0"), 0);
        assert_eq!(parse_segment_secs(" 240 "), 240);

        let base = ExecutionPlan {
            use_gpu: true,
            workers: 1,
            threads_per_worker: 6,
            chunk_secs: 90,
            prefer_server: true,
            device_summary: "GPU Vulkan (RX 6800 XT) · segmen 90 dtk".into(),
            fallback_warning: None,
        };
        let custom = apply_segment_override(base.clone(), Some(180));
        assert_eq!(custom.chunk_secs, 180);
        assert!(custom.device_summary.ends_with("segmen 180 dtk"));

        let whole = apply_segment_override(base, Some(0));
        assert_eq!(whole.chunk_secs, 0);
        assert!(whole.device_summary.ends_with("segmen utuh"));
    }
}
