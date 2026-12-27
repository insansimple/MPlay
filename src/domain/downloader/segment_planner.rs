//! Perencana segmen byte HTTP Range dan parser header `Content-Range`.

use super::task::DownloadSegment;

pub const DEFAULT_SEGMENTS: u8 = 4;
pub const MAX_SEGMENTS: u8 = 16;
pub const MIN_CHUNK_SIZE: u64 = 256 * 1024;

/// Membagi `total_bytes` menjadi daftar segmen byte yang saling lepas dan rapat.
#[must_use]
pub fn plan_segments(
    total_bytes: u64,
    max_segments: u8,
    min_chunk_size: u64,
) -> Vec<DownloadSegment> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let min_chunk = min_chunk_size.max(1);
    let max_by_size = (total_bytes / min_chunk).clamp(1, u64::from(MAX_SEGMENTS)) as u8;
    let count = max_segments.clamp(1, MAX_SEGMENTS).min(max_by_size).max(1);

    let base = total_bytes / u64::from(count);
    let rem = total_bytes % u64::from(count);
    let mut segments = Vec::with_capacity(usize::from(count));
    let mut cursor = 0u64;

    for idx in 0..count {
        let extra = u64::from(u64::from(idx) < rem);
        let len = base + extra;
        let end_byte = cursor + len - 1;
        segments.push(DownloadSegment {
            index: idx,
            start_byte: cursor,
            end_byte,
            downloaded_bytes: 0,
            done: false,
        });
        cursor = end_byte + 1;
    }
    segments
}

/// Menghitung total byte terunduh serta rasio progres gabungan `0.0..=1.0`.
#[must_use]
pub fn merge_progress(segments: &[DownloadSegment], known_total: u64) -> (u64, f32) {
    let mut downloaded = 0u64;
    let mut seg_total = 0u64;
    for seg in segments {
        let cap = seg.total_len();
        downloaded = downloaded.saturating_add(seg.downloaded_bytes.min(cap));
        seg_total = seg_total.saturating_add(cap);
    }
    let total = if known_total > 0 {
        known_total
    } else {
        seg_total
    };
    let ratio = if total > 0 {
        ((downloaded as f64) / (total as f64)).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    (downloaded, ratio)
}

/// Mengekstrak ukuran total dari header `Content-Range: bytes 0-0/123456`.
#[must_use]
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_part) = header_val.trim().rsplit_once('/')?;
    let total_trimmed = total_part.trim();
    if total_trimmed == "*" {
        return None;
    }
    total_trimmed.parse::<u64>().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_contiguous_segments_without_gaps_or_overlaps() {
        let segs = plan_segments(10_000_003, 4, MIN_CHUNK_SIZE);
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[0].start_byte, 0);
        for pair in segs.windows(2) {
            assert_eq!(pair[0].end_byte + 1, pair[1].start_byte);
        }
        assert_eq!(segs.last().unwrap().end_byte, 10_000_002);
        let sum: u64 = segs.iter().map(DownloadSegment::total_len).sum();
        assert_eq!(sum, 10_000_003);
    }

    #[test]
    fn collapses_to_single_segment_for_small_files_and_handles_zero() {
        assert!(plan_segments(0, 8, MIN_CHUNK_SIZE).is_empty());
        let small = plan_segments(120_000, 8, MIN_CHUNK_SIZE);
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].start_byte, 0);
        assert_eq!(small[0].end_byte, 119_999);
    }

    #[test]
    fn parses_content_range_and_merges_progress() {
        assert_eq!(
            parse_content_range_total("bytes 0-0/5242880"),
            Some(5_242_880)
        );
        assert_eq!(parse_content_range_total("bytes 0-10/*"), None);
        let mut segs = plan_segments(2_000_000, 2, MIN_CHUNK_SIZE);
        segs[0].downloaded_bytes = 1_500_000; // Melebihi total_len segmen 0, harus di-clamp ke 1_000_000.
        segs[1].downloaded_bytes = 500_000;
        let (done_partial, _) = merge_progress(&segs, 2_000_000);
        assert_eq!(done_partial, 1_500_000);
        segs[1].downloaded_bytes = 1_000_000;
        let (done, ratio) = merge_progress(&segs, 2_000_000);
        assert_eq!(done, 2_000_000);
        assert!((ratio - 1.0).abs() < f32::EPSILON);
    }
}
