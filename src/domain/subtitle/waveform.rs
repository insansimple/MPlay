//! Komputasi puncak waveform audio PCM `s16le` dan rendering gambar RGBA (Plan 18.a).

#[derive(Debug, Clone, PartialEq)]
pub struct WaveformPeaks {
    pub buckets: Vec<f32>,
    pub duration_ms: u64,
}

#[must_use]
pub fn peaks_from_s16le_bytes(
    raw: &[u8],
    target_buckets: usize,
    duration_ms: u64,
) -> WaveformPeaks {
    let total_samples = raw.len() / 2;
    if total_samples == 0 || target_buckets == 0 {
        return WaveformPeaks {
            buckets: Vec::new(),
            duration_ms,
        };
    }

    let bucket_count = target_buckets.min(total_samples).max(1);
    let mut buckets = vec![0.0f32; bucket_count];

    for (sample_idx, chunk) in raw.as_chunks::<2>().0.iter().enumerate() {
        let val = i16::from_le_bytes(*chunk);
        let norm = (f32::from(val).abs() / f32::from(i16::MAX)).clamp(0.0, 1.0);
        let b_idx = (sample_idx * bucket_count) / total_samples;
        if let Some(slot) = buckets.get_mut(b_idx)
            && norm > *slot
        {
            *slot = norm;
        }
    }

    WaveformPeaks {
        buckets,
        duration_ms,
    }
}

/// Merender grafik batang waveform simetris ke buffer RGBA berukuran `width x height`.
#[must_use]
pub fn render_waveform_rgba(
    peaks: &WaveformPeaks,
    width: u32,
    height: u32,
    bar_rgba: [u8; 4],
    center_rgba: [u8; 4],
) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let mut rgba = vec![0u8; w * h * 4];
    let mid_y = h / 2;

    for x in 0..w {
        let off = (mid_y * w + x) * 4;
        rgba[off..off + 4].copy_from_slice(&center_rgba);
    }

    if peaks.buckets.is_empty() {
        return rgba;
    }

    let max_half = (h / 2).saturating_sub(2).max(1);
    for x in 0..w {
        let idx = (x * peaks.buckets.len()) / w;
        let amp = peaks
            .buckets
            .get(idx)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let half = ((amp * max_half as f32).round() as usize).max(1);
        let y_start = mid_y.saturating_sub(half);
        let y_end = (mid_y + half).min(h.saturating_sub(1));
        for y in y_start..=y_end {
            let off = (y * w + x) * 4;
            rgba[off..off + 4].copy_from_slice(&bar_rgba);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_empty_silence_and_clipping_pcm_inputs() {
        let empty = peaks_from_s16le_bytes(&[], 100, 5_000);
        assert!(empty.buckets.is_empty());

        // 4 sampel: 0, +16384 (~0.5), -32768 (1.0 clamped), dan trailing byte ganjil diabaikan.
        let mut raw = Vec::new();
        for s in [0i16, 16_384, -32_768, 0] {
            raw.extend_from_slice(&s.to_le_bytes());
        }
        raw.push(0xFF);
        let peaks = peaks_from_s16le_bytes(&raw, 2, 1_000);
        assert_eq!(peaks.buckets.len(), 2);
        assert!((peaks.buckets[0] - 0.5).abs() < 0.02);
        assert_eq!(peaks.buckets[1], 1.0);
    }

    #[test]
    fn renders_non_empty_rgba_image_matching_dimensions() {
        let peaks = WaveformPeaks {
            buckets: vec![0.2, 0.8, 0.4, 1.0],
            duration_ms: 4_000,
        };
        let rgba = render_waveform_rgba(&peaks, 16, 20, [85, 180, 163, 255], [60, 60, 60, 255]);
        assert_eq!(rgba.len(), 16 * 20 * 4);
        assert!(rgba.as_chunks::<4>().0.contains(&[85, 180, 163, 255]));
    }
}
