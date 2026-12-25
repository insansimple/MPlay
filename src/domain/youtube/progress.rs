//! Parser baris stdout/stderr progres dan path output CLI `yt-dlp`.

/// Pembaruan progres dari satu baris keluaran `--newline` milik `yt-dlp`.
#[derive(Debug, Clone, PartialEq)]
pub struct YoutubeDownloadProgress {
    pub ratio: f32,
    pub speed_label: Option<String>,
    pub eta_label: Option<String>,
    pub merging: bool,
}

/// Mengurai satu baris progres `yt-dlp` (`[download]`, `[Merger]`, `[ExtractAudio]`).
#[must_use]
pub fn parse_ytdlp_progress_line(line: &str) -> Option<YoutubeDownloadProgress> {
    let trimmed = line.trim();
    if trimmed.starts_with("[Merger]")
        || trimmed.starts_with("[ExtractAudio]")
        || trimmed.starts_with("[VideoRemuxer]")
    {
        return Some(YoutubeDownloadProgress {
            ratio: 0.98,
            speed_label: None,
            eta_label: None,
            merging: true,
        });
    }

    let rest = trimmed.strip_prefix("[download]")?.trim();
    let pct_idx = rest.find('%')?;
    let pct_token = rest[..pct_idx].split_whitespace().next_back()?;
    let pct: f32 = pct_token.parse().ok()?;
    let ratio = (pct / 100.0).clamp(0.0, 1.0);

    let speed_label = extract_field_after(rest, " at ");
    let eta_label = extract_field_after(rest, " ETA ");

    Some(YoutubeDownloadProgress {
        ratio,
        speed_label,
        eta_label,
        merging: false,
    })
}

/// Mengurai path berkas tujuan akhir dari baris `[download] Destination:`, `[Merger]`, atau `[ExtractAudio]`.
#[must_use]
pub fn parse_ytdlp_destination_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    for prefix in [
        "[Merger] Merging formats into ",
        "[VideoRemuxer] Remuxing video into ",
        "[ExtractAudio] Destination: ",
        "[download] Destination: ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let cleaned = rest.trim().trim_matches('"');
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
    }
    None
}

fn extract_field_after(text: &str, marker: &str) -> Option<String> {
    let (_, after) = text.split_once(marker)?;
    let token = after.split_whitespace().next()?.trim();
    if token.is_empty() || token.eq_ignore_ascii_case("Unknown") {
        None
    } else {
        Some(token.to_string())
    }
}
