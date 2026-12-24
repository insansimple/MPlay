//! Logika murni timeline subtitle proporsional, anti-overlap drag/resize, dan Undo/Redo (Plan 18.a).

use super::{SubtitleCue, SubtitleError, editor::reindex_cues};

pub const MIN_CUE_DURATION_MS: u64 = 200;
pub const DEFAULT_NEW_CUE_MS: u64 = 2_000;
pub const DEFAULT_TIMELINE_MIN_MS: u64 = 10_000;
pub const DEFAULT_TIMELINE_PAD_MS: u64 = 2_000;
pub const MAX_UNDO_SNAPSHOTS: usize = 50;

#[derive(Debug, Clone, Default)]
pub struct UndoStack {
    undo: Vec<Vec<SubtitleCue>>,
    redo: Vec<Vec<SubtitleCue>>,
}

impl UndoStack {
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn push(&mut self, snapshot: Vec<SubtitleCue>) {
        if self.undo.len() >= MAX_UNDO_SNAPSHOTS {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
        self.redo.clear();
    }

    pub fn undo(&mut self, current: Vec<SubtitleCue>) -> Option<Vec<SubtitleCue>> {
        let prev = self.undo.pop()?;
        self.redo.push(current);
        Some(prev)
    }

    pub fn redo(&mut self, current: Vec<SubtitleCue>) -> Option<Vec<SubtitleCue>> {
        let next = self.redo.pop()?;
        if self.undo.len() >= MAX_UNDO_SNAPSHOTS {
            self.undo.remove(0);
        }
        self.undo.push(current);
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[must_use]
pub fn effective_timeline_duration_ms(media_duration_ms: u64, cues: &[SubtitleCue]) -> u64 {
    let last_end = cues.iter().map(|c| c.end_ms).max().unwrap_or(0);
    if media_duration_ms > 0 {
        media_duration_ms.max(last_end)
    } else {
        last_end
            .saturating_add(DEFAULT_TIMELINE_PAD_MS)
            .max(DEFAULT_TIMELINE_MIN_MS)
    }
}

#[must_use]
pub fn compute_tick_interval_ms(duration_ms: u64, px_per_sec: f32) -> u64 {
    let pps = if px_per_sec.is_finite() && px_per_sec > 0.1 {
        px_per_sec
    } else {
        1.0
    };
    let min_ms = ((80.0 / pps) * 1000.0).ceil() as u64;
    let candidates = [
        1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000,
    ];
    for c in candidates {
        if c >= min_ms {
            return c;
        }
    }
    if duration_ms > 3_600_000 {
        600_000
    } else {
        300_000
    }
}

#[must_use]
pub fn ms_to_px(ms: u64, px_per_sec: f32) -> f32 {
    if !px_per_sec.is_finite() || px_per_sec <= 0.0 {
        return 0.0;
    }
    (ms as f64 / 1000.0) as f32 * px_per_sec
}

#[must_use]
pub fn px_to_ms(px: f32, px_per_sec: f32) -> u64 {
    if !px.is_finite() || !px_per_sec.is_finite() || px <= 0.0 || px_per_sec <= 0.0 {
        return 0;
    }
    ((f64::from(px) / f64::from(px_per_sec)) * 1000.0)
        .round()
        .max(0.0) as u64
}

pub fn move_cue_clamped(
    cues: &mut [SubtitleCue],
    idx: usize,
    requested_start_ms: u64,
    total_duration_ms: u64,
) -> Result<(), SubtitleError> {
    if idx >= cues.len() {
        return Err(SubtitleError::InvalidIndex(idx));
    }
    let dur = cues[idx]
        .end_ms
        .saturating_sub(cues[idx].start_ms)
        .max(MIN_CUE_DURATION_MS);
    let min_start = if idx > 0 { cues[idx - 1].end_ms } else { 0 };
    let max_end = if idx + 1 < cues.len() {
        cues[idx + 1].start_ms
    } else {
        total_duration_ms.max(min_start.saturating_add(dur))
    };
    let max_start = max_end.saturating_sub(dur).max(min_start);
    let clamped_start = requested_start_ms.clamp(min_start, max_start);
    let clamped_end = clamped_start.saturating_add(dur).min(max_end);
    cues[idx].start_ms = clamped_start;
    cues[idx].end_ms = clamped_end.max(clamped_start.saturating_add(1));
    Ok(())
}

pub fn resize_cue_start_clamped(
    cues: &mut [SubtitleCue],
    idx: usize,
    requested_start_ms: u64,
) -> Result<(), SubtitleError> {
    if idx >= cues.len() {
        return Err(SubtitleError::InvalidIndex(idx));
    }
    let min_start = if idx > 0 { cues[idx - 1].end_ms } else { 0 };
    let max_start = cues[idx]
        .end_ms
        .saturating_sub(MIN_CUE_DURATION_MS)
        .max(min_start);
    cues[idx].start_ms = requested_start_ms.clamp(min_start, max_start);
    Ok(())
}

pub fn resize_cue_end_clamped(
    cues: &mut [SubtitleCue],
    idx: usize,
    requested_end_ms: u64,
    total_duration_ms: u64,
) -> Result<(), SubtitleError> {
    if idx >= cues.len() {
        return Err(SubtitleError::InvalidIndex(idx));
    }
    let min_end = cues[idx].start_ms.saturating_add(MIN_CUE_DURATION_MS);
    let max_end = if idx + 1 < cues.len() {
        cues[idx + 1].start_ms
    } else {
        total_duration_ms.max(min_end)
    };
    let clamped_end = requested_end_ms.clamp(min_end, max_end.max(min_end));
    cues[idx].end_ms = clamped_end;
    Ok(())
}

pub fn insert_cue_at(
    cues: &mut Vec<SubtitleCue>,
    at_ms: u64,
    total_duration_ms: u64,
    text: String,
) -> Result<usize, SubtitleError> {
    let eff_total = total_duration_ms.max(at_ms.saturating_add(DEFAULT_NEW_CUE_MS));
    let insert_pos = cues.partition_point(|c| c.start_ms <= at_ms);
    let prev_end = if insert_pos > 0 {
        cues[insert_pos - 1].end_ms
    } else {
        0
    };
    let next_start = if insert_pos < cues.len() {
        cues[insert_pos].start_ms
    } else {
        eff_total
    };
    let start_ms = at_ms.max(prev_end);
    if next_start.saturating_sub(start_ms) < MIN_CUE_DURATION_MS {
        return Err(SubtitleError::InvalidEdit(
            "ruang waktu terlalu sempit (< 200 ms) untuk menyisipkan segmen baru".into(),
        ));
    }
    let end_ms = start_ms.saturating_add(DEFAULT_NEW_CUE_MS).min(next_start);
    cues.insert(
        insert_pos,
        SubtitleCue {
            index: insert_pos + 1,
            start_ms,
            end_ms,
            text,
        },
    );
    reindex_cues(cues);
    Ok(insert_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cues() -> Vec<SubtitleCue> {
        vec![
            SubtitleCue {
                index: 1,
                start_ms: 1_000,
                end_ms: 3_000,
                text: "Satu".into(),
            },
            SubtitleCue {
                index: 2,
                start_ms: 5_000,
                end_ms: 7_000,
                text: "Dua".into(),
            },
        ]
    }

    #[test]
    fn move_and_resize_clamp_against_neighbors_and_bounds() {
        let mut cues = sample_cues();
        // Geser cue 1 menabrak cue 2 → berhenti tepat di 5_000 - 2_000 = 3_000.
        move_cue_clamped(&mut cues, 0, 4_500, 10_000).unwrap();
        assert_eq!(cues[0].start_ms, 3_000);
        assert_eq!(cues[0].end_ms, 5_000);

        // Resize awal cue 2 tidak boleh menembus cue 1.
        resize_cue_start_clamped(&mut cues, 1, 2_000).unwrap();
        assert_eq!(cues[1].start_ms, 5_000);

        // Resize akhir cue 1 tidak boleh lebih pendek dari MIN_CUE_DURATION_MS.
        resize_cue_end_clamped(&mut cues, 0, 3_050, 10_000).unwrap();
        assert_eq!(cues[0].end_ms, 3_200);
    }

    #[test]
    fn insert_and_undo_redo_maintain_monotonic_order() {
        let mut cues = sample_cues();
        let mut stack = UndoStack::default();
        stack.push(cues.clone());

        let idx = insert_cue_at(&mut cues, 3_200, 10_000, "Tengah".into()).unwrap();
        assert_eq!(idx, 1);
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[1].end_ms, 5_000);
        assert_eq!(cues[2].index, 3);

        // Celah < 200ms harus ditolak.
        assert!(insert_cue_at(&mut cues, 3_200, 10_000, "Sempit".into()).is_err());

        let prev = stack.undo(cues.clone()).unwrap();
        assert_eq!(prev.len(), 2);
        let redone = stack.redo(prev).unwrap();
        assert_eq!(redone.len(), 3);
    }

    #[test]
    fn computes_duration_fallback_ticks_and_scale_conversions() {
        let cues = sample_cues();
        assert_eq!(effective_timeline_duration_ms(0, &cues), 10_000);
        assert_eq!(effective_timeline_duration_ms(60_000, &cues), 60_000);
        assert!(compute_tick_interval_ms(120_000, 20.0) >= 5_000);
        let px = ms_to_px(2_500, 40.0);
        assert_eq!(px_to_ms(px, 40.0), 2_500);
    }
}
