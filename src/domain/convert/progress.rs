//! Parser baris `-progress pipe:1` FFmpeg dan kalkulasi persentase/ETA (Plan 13).

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressSnapshot {
    pub out_time_secs: f64,
    pub speed: Option<f64>,
    pub frame: u64,
    pub finished: bool,
}

impl ProgressSnapshot {
    /// Menerapkan satu baris `key=value` dari output `-progress pipe:1`.
    pub fn apply_line(&mut self, line: &str) {
        let Some((raw_key, raw_val)) = line.trim().split_once('=') else {
            return;
        };
        let key = raw_key.trim();
        let val = raw_val.trim();
        match key {
            "out_time_us" | "out_time_ms" => {
                if let Ok(us) = val.parse::<i64>()
                    && us >= 0
                {
                    self.out_time_secs = (us as f64) / 1_000_000.0;
                }
            }
            "frame" => {
                if let Ok(f) = val.parse::<u64>() {
                    self.frame = f;
                }
            }
            "speed" => {
                let cleaned = val.trim_end_matches('x').trim();
                self.speed = if cleaned.eq_ignore_ascii_case("N/A") || cleaned.is_empty() {
                    None
                } else {
                    cleaned
                        .parse::<f64>()
                        .ok()
                        .filter(|s| *s > 0.0 && s.is_finite())
                };
            }
            "progress" if val.eq_ignore_ascii_case("end") => {
                self.finished = true;
            }
            _ => {}
        }
    }

    /// Menghitung rasio kemajuan dalam rentang `0.0..=1.0` berdasarkan durasi total sumber.
    #[must_use]
    pub fn ratio(&self, total_duration_secs: f64) -> f64 {
        if self.finished {
            return 1.0;
        }
        if total_duration_secs <= 0.0 || !total_duration_secs.is_finite() {
            return 0.0;
        }
        (self.out_time_secs / total_duration_secs).clamp(0.0, 1.0)
    }

    /// Mengestimasi sisa waktu dalam detik bila durasi sumber dan `speed` diketahui.
    #[must_use]
    pub fn eta_secs(&self, total_duration_secs: f64) -> Option<f64> {
        if self.finished {
            return Some(0.0);
        }
        let speed = self.speed?;
        if total_duration_secs <= 0.0 || speed <= 0.0 {
            return None;
        }
        let remaining = (total_duration_secs - self.out_time_secs).max(0.0);
        Some(remaining / speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_progress_lines_clamps_ratio_and_handles_na_speed() {
        let mut p = ProgressSnapshot::default();
        p.apply_line("frame=120");
        p.apply_line("out_time_us=15000000");
        p.apply_line("speed=2.5x");
        p.apply_line("progress=continue");
        assert_eq!(p.frame, 120);
        assert!((p.out_time_secs - 15.0).abs() < 1e-6);
        assert!((p.ratio(60.0) - 0.25).abs() < 1e-6);
        assert!((p.eta_secs(60.0).unwrap() - 18.0).abs() < 1e-6);

        // speed=N/A dan baris korup tidak boleh memicu panic.
        p.apply_line("speed=N/A");
        p.apply_line("garbage line without eq");
        p.apply_line("out_time_us=999000000");
        assert!(p.speed.is_none());
        assert!(p.eta_secs(60.0).is_none());
        assert_eq!(p.ratio(60.0), 1.0);
        assert_eq!(p.ratio(0.0), 0.0);

        p.apply_line("progress=end");
        assert!(p.finished);
        assert_eq!(p.ratio(0.0), 1.0);
        assert_eq!(p.eta_secs(60.0), Some(0.0));
    }
}
