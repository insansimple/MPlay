//! Deteksi dinamis CPU, RAM, GPU host, dan kapabilitas backend sidecar `whisper.cpp`.

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::domain::subtitle::planner::{HardwareProfile, SidecarGpuBackend};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
struct HostHardwareSnapshot {
    physical_cores: u16,
    logical_threads: u16,
    available_ram_mb: u64,
    total_ram_mb: u64,
    gpu_name: Option<String>,
}

static HOST_HW_CACHE: OnceLock<HostHardwareSnapshot> = OnceLock::new();

/// Mendeteksi profil perangkat keras host (di-cache sekali) serta kapabilitas sidecar aktual.
#[must_use]
pub fn detect_hardware_profile(whisper_dir: Option<&Path>) -> HardwareProfile {
    let host = HOST_HW_CACHE.get_or_init(probe_host_hardware);
    let (sidecar_gpu_backend, has_whisper_server) =
        whisper_dir.map(scan_whisper_dir).unwrap_or((None, false));

    HardwareProfile {
        physical_cores: host.physical_cores,
        logical_threads: host.logical_threads,
        available_ram_mb: host.available_ram_mb,
        total_ram_mb: host.total_ram_mb,
        gpu_name: host.gpu_name.clone(),
        sidecar_gpu_backend,
        has_whisper_server,
    }
}

/// Memindai direktori sidecar Whisper untuk mengecek DLL akselerasi GPU & keberadaan `whisper-server`.
#[must_use]
pub fn scan_whisper_dir(dir: &Path) -> (Option<SidecarGpuBackend>, bool) {
    let server_name = if cfg!(windows) {
        "whisper-server.exe"
    } else {
        "whisper-server"
    };
    let has_server = dir.join(server_name).is_file();

    let Ok(entries) = fs::read_dir(dir) else {
        return (None, has_server);
    };
    let mut found_gpu: Option<SidecarGpuBackend> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let backend = if name.contains("ggml-cuda") || name.starts_with("cublas64") {
            Some(SidecarGpuBackend::Cuda)
        } else if name.contains("ggml-vulkan") {
            Some(SidecarGpuBackend::Vulkan)
        } else if name.contains("ggml-opencl") {
            Some(SidecarGpuBackend::OpenCl)
        } else if name.contains("ggml-sycl") {
            Some(SidecarGpuBackend::Sycl)
        } else {
            None
        };
        if let Some(b) = backend {
            found_gpu = match (found_gpu, b) {
                (Some(SidecarGpuBackend::Cuda), _) => Some(SidecarGpuBackend::Cuda),
                _ => Some(b),
            };
        }
    }
    (found_gpu, has_server)
}

fn probe_host_hardware() -> HostHardwareSnapshot {
    let logical_threads = thread::available_parallelism()
        .map(|n| n.get().clamp(1, 256) as u16)
        .unwrap_or(4);
    let fallback_cores = (logical_threads / 2).max(1);

    #[cfg(windows)]
    {
        if let Some(snap) = probe_windows_cim(logical_threads) {
            return snap;
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(snap) = probe_linux_proc(logical_threads) {
            return snap;
        }
    }

    HostHardwareSnapshot {
        physical_cores: fallback_cores,
        logical_threads,
        available_ram_mb: 0,
        total_ram_mb: 0,
        gpu_name: None,
    }
}

#[cfg(windows)]
fn probe_windows_cim(logical_threads: u16) -> Option<HostHardwareSnapshot> {
    let script = concat!(
        "$c=(Get-CimInstance Win32_Processor | Measure-Object -Property NumberOfCores -Sum).Sum;",
        "$o=Get-CimInstance Win32_OperatingSystem;",
        "$g=(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }) -join ';';",
        "Write-Output \"$c|$([math]::Round($o.FreePhysicalMemory/1024))|$([math]::Round($o.TotalVisibleMemorySize/1024))|$g\""
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_windows_probe_line(text.trim(), logical_threads)
}

fn parse_windows_probe_line(line: &str, logical_threads: u16) -> Option<HostHardwareSnapshot> {
    let mut parts = line.splitn(4, '|');
    let cores = parts
        .next()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&c| c > 0)
        .unwrap_or_else(|| (logical_threads / 2).max(1));
    let avail = parts.next()?.trim().parse::<u64>().unwrap_or(0);
    let total = parts.next()?.trim().parse::<u64>().unwrap_or(0);
    let gpu = parts.next().and_then(pick_primary_gpu_name);

    Some(HostHardwareSnapshot {
        physical_cores: cores,
        logical_threads,
        available_ram_mb: avail,
        total_ram_mb: total,
        gpu_name: gpu,
    })
}

/// Memilih nama GPU utama (memprioritaskan GPU diskrit AMD/NVIDIA/Intel Arc dibanding adapter virtual/iGPU).
fn pick_primary_gpu_name(raw: &str) -> Option<String> {
    let candidates: Vec<&str> = raw
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates
        .iter()
        .copied()
        .max_by_key(|name| gpu_priority_score(name))
        .map(str::to_string)
}

fn gpu_priority_score(name: &str) -> i32 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("microsoft basic")
        || lower.contains("virtual")
        || lower.contains("parsec")
        || lower.contains("idd")
        || lower.contains("remote")
    {
        return 0;
    }
    if lower.contains("rx ")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("geforce")
        || lower.contains("quadro")
        || lower.contains("firepro")
        || lower.contains("arc ")
    {
        return 30;
    }
    if lower.contains("radeon") || lower.contains("nvidia") {
        return 20;
    }
    10
}

#[cfg(target_os = "linux")]
fn probe_linux_proc(logical_threads: u16) -> Option<HostHardwareSnapshot> {
    let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next()?.parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next()?.parse().unwrap_or(0);
        }
    }
    Some(HostHardwareSnapshot {
        physical_cores: (logical_threads / 2).max(1),
        logical_threads,
        available_ram_mb: avail_kb / 1024,
        total_ram_mb: total_kb / 1024,
        gpu_name: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_probe_snapshot_safely() {
        let snap = parse_windows_probe_line("4|14034|24426|Intel(R) UHD Graphics 620", 8).unwrap();
        assert_eq!(snap.physical_cores, 4);
        assert_eq!(snap.logical_threads, 8);
        assert_eq!(snap.available_ram_mb, 14_034);
        assert_eq!(snap.total_ram_mb, 24_426);
        assert_eq!(snap.gpu_name.as_deref(), Some("Intel(R) UHD Graphics 620"));
    }

    #[test]
    fn prefers_discrete_gpu_over_virtual_and_integrated_adapters() {
        let multi =
            "Microsoft Basic Display Adapter;Intel(R) UHD Graphics 770;AMD Radeon RX 6800 XT";
        assert_eq!(
            pick_primary_gpu_name(multi).as_deref(),
            Some("AMD Radeon RX 6800 XT")
        );
        assert_eq!(pick_primary_gpu_name(" ; "), None);
    }

    #[test]
    fn scans_gpu_dlls_and_whisper_server_in_temp_dir() {
        let dir = std::env::temp_dir().join(format!("mplay_hw_scan_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let server_name = if cfg!(windows) {
            "whisper-server.exe"
        } else {
            "whisper-server"
        };
        fs::write(dir.join(server_name), b"").unwrap();
        fs::write(dir.join("ggml-vulkan.dll"), b"").unwrap();

        let (gpu, has_srv) = scan_whisper_dir(&dir);
        assert_eq!(gpu, Some(SidecarGpuBackend::Vulkan));
        assert!(has_srv);

        fs::write(dir.join("ggml-cuda.dll"), b"").unwrap();
        let (gpu2, _) = scan_whisper_dir(&dir);
        assert_eq!(gpu2, Some(SidecarGpuBackend::Cuda));

        let _ = fs::remove_dir_all(&dir);
    }
}
