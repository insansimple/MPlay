//! Operasi sinkronisasi timeline proporsional, drag/resize cue, edit timestamp, & Undo/Redo (Plan 18.a).

use std::{cell::RefCell, rc::Rc};

use slint::Model;

use crate::{
    domain::{
        playback::{PlaybackEngine, format_time_hms},
        subtitle::{
            editor::{
                merge_next_cue, reindex_cues, shift_all_cues, split_cue, update_cue_text,
                update_cue_time,
            },
            format::{format_srt_timestamp, parse_timestamp},
            timeline::{
                compute_tick_interval_ms, effective_timeline_duration_ms, insert_cue_at,
                move_cue_clamped, ms_to_px, px_to_ms, resize_cue_end_clamped,
                resize_cue_start_clamped,
            },
        },
    },
    ui::{CueRow, MainWindow, StatusTone, TickMark},
};

use super::{AppState, shell, subtitle_view::SubtitleUiState};

const ZOOM_STEPS: &[f32] = &[1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

#[must_use]
pub fn compute_px_per_sec(win: &MainWindow, s: &SubtitleUiState, total_ms: u64) -> f32 {
    let base_w = (win.get_sub_video_w() - 92.0).max(740.0);
    let secs = (total_ms as f32 / 1000.0).max(1.0);
    (base_w / secs) * s.zoom_multiplier.clamp(1.0, 8.0)
}

pub fn sync_timeline_view(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>) {
    let s = sref.borrow();
    let total_ms = effective_timeline_duration_ms(s.media_duration_ms, &s.cues);
    let pps = compute_px_per_sec(win, &s, total_ms);
    let rows: Vec<CueRow> = s
        .cues
        .iter()
        .map(|c| {
            let x = ms_to_px(c.start_ms, pps);
            let w = (ms_to_px(c.end_ms, pps) - x).max(12.0);
            CueRow {
                index: i32::try_from(c.index).unwrap_or(0),
                start_text: format_srt_timestamp(c.start_ms).into(),
                end_text: format_srt_timestamp(c.end_ms).into(),
                text: c.text.clone().into(),
                start_px: x,
                width_px: w,
            }
        })
        .collect();
    s.cues_model.set_vec(rows);

    let ticks = build_tick_marks(total_ms, pps);
    s.ticks_model.set_vec(ticks);

    let mut d = win.get_auto_subtitle();
    d.timeline_width = ms_to_px(total_ms, pps).max(740.0);
    d.zoom_label = if (s.zoom_multiplier - 1.0).abs() < 0.05 {
        "Fit".into()
    } else {
        format!("{}%", (s.zoom_multiplier * 100.0).round() as i32).into()
    };
    d.can_undo = s.undo_stack.can_undo();
    d.can_redo = s.undo_stack.can_redo();
    d.dirty = s.dirty;
    win.set_auto_subtitle(d);
}

fn build_tick_marks(total_ms: u64, pps: f32) -> Vec<TickMark> {
    let interval = compute_tick_interval_ms(total_ms, pps).max(1_000);
    let mut ticks = Vec::new();
    let mut t = 0u64;
    while t <= total_ms {
        let secs = t as f64 / 1000.0;
        ticks.push(TickMark {
            x_px: ms_to_px(t, pps),
            label: format_time_hms(secs).into(),
        });
        t = t.saturating_add(interval);
    }
    ticks
}

pub fn handle_cue_text_edit(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
    text: String,
) {
    let selected = win.get_auto_subtitle().selected_cue_index;
    let mut s = sref.borrow_mut();
    if update_cue_text(&mut s.cues, idx, text.clone()).is_ok() {
        s.dirty = true;
        if let Some(mut row) = s.cues_model.row_data(idx) {
            row.text = text.clone().into();
            s.cues_model.set_row_data(idx, row);
        }
        drop(s);
        let mut d = win.get_auto_subtitle();
        d.dirty = true;
        if selected == i32::try_from(idx).unwrap_or(-2) {
            d.active_cue_text = text.into();
        }
        win.set_auto_subtitle(d);
    }
}

pub fn handle_cue_time_edit(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
    start_raw: &str,
    end_raw: &str,
) {
    let (Ok(start_ms), Ok(end_ms)) = (parse_timestamp(start_raw), parse_timestamp(end_raw)) else {
        shell::set_status(
            win,
            "Format waktu tidak valid (gunakan JJ:MM:DD,mmm)",
            StatusTone::Error,
        );
        sync_timeline_view(win, sref);
        return;
    };
    let mut s = sref.borrow_mut();
    let prev = s.cues.clone();
    match update_cue_time(&mut s.cues, idx, start_ms, end_ms) {
        Ok(()) => {
            s.undo_stack.push(prev);
            s.dirty = true;
            drop(s);
            sync_timeline_view(win, sref);
        }
        Err(err) => {
            drop(s);
            shell::set_status(win, &err.to_string(), StatusTone::Error);
            sync_timeline_view(win, sref);
        }
    }
}

pub fn handle_timeline_op(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
    op: &str,
    delta_px: f32,
) {
    let mut s = sref.borrow_mut();
    let total_ms = effective_timeline_duration_ms(s.media_duration_ms, &s.cues);
    let pps = compute_px_per_sec(win, &s, total_ms);
    let delta_signed_ms = (px_to_ms(delta_px.abs(), pps) as i64) * (delta_px.signum() as i64);
    let Some(cue) = s.cues.get(idx).cloned() else {
        return;
    };
    let snapshot = s.cues.clone();
    let res = match op {
        "move" => move_cue_clamped(
            &mut s.cues,
            idx,
            shift_signed(cue.start_ms, delta_signed_ms),
            total_ms,
        ),
        "resize-start" => resize_cue_start_clamped(
            &mut s.cues,
            idx,
            shift_signed(cue.start_ms, delta_signed_ms),
        ),
        "resize-end" => resize_cue_end_clamped(
            &mut s.cues,
            idx,
            shift_signed(cue.end_ms, delta_signed_ms),
            total_ms,
        ),
        _ => return,
    };
    if res.is_ok() {
        s.undo_stack.push(snapshot);
        s.dirty = true;
        drop(s);
        sync_timeline_view(win, sref);
    }
}

pub fn insert_at_playhead(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let pos_ms = current_preview_ms(st);
    let mut s = sref.borrow_mut();
    let total_ms = effective_timeline_duration_ms(s.media_duration_ms, &s.cues);
    let snapshot = s.cues.clone();
    match insert_cue_at(&mut s.cues, pos_ms, total_ms, "Teks subtitle baru".into()) {
        Ok(idx) => {
            s.undo_stack.push(snapshot);
            s.dirty = true;
            drop(s);
            let mut d = win.get_auto_subtitle();
            d.selected_cue_index = i32::try_from(idx).unwrap_or(-1);
            d.active_cue_text = "Teks subtitle baru".into();
            d.view_state = crate::ui::VideoViewState::Active;
            win.set_auto_subtitle(d);
            sync_timeline_view(win, sref);
        }
        Err(err) => shell::set_status(win, &err.to_string(), StatusTone::Warn),
    }
}

pub fn split_at_playhead(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
) {
    let playhead_ms = current_preview_ms(st);
    let mut s = sref.borrow_mut();
    let Some(c) = s.cues.get(idx).cloned() else {
        return;
    };
    let split_ms = if playhead_ms > c.start_ms + 100 && playhead_ms + 100 < c.end_ms {
        playhead_ms
    } else {
        c.start_ms + (c.end_ms - c.start_ms) / 2
    };
    let mid_ch = c.text.chars().count() / 2;
    let snapshot = s.cues.clone();
    if split_cue(&mut s.cues, idx, split_ms, mid_ch).is_ok() {
        s.undo_stack.push(snapshot);
        s.dirty = true;
        drop(s);
        sync_timeline_view(win, sref);
    }
}

pub fn merge_or_remove(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
    is_merge: bool,
) {
    let mut s = sref.borrow_mut();
    let snapshot = s.cues.clone();
    let changed = if is_merge {
        merge_next_cue(&mut s.cues, idx).is_ok()
    } else if idx < s.cues.len() {
        s.cues.remove(idx);
        reindex_cues(&mut s.cues);
        true
    } else {
        false
    };
    if changed {
        s.undo_stack.push(snapshot);
        s.dirty = true;
        drop(s);
        sync_timeline_view(win, sref);
    }
}

pub fn shift_global(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, delta_ms: i64) {
    let mut s = sref.borrow_mut();
    let snapshot = s.cues.clone();
    shift_all_cues(&mut s.cues, delta_ms);
    s.undo_stack.push(snapshot);
    s.dirty = true;
    drop(s);
    sync_timeline_view(win, sref);
}

pub fn step_zoom(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, act: &str) {
    {
        let mut s = sref.borrow_mut();
        let cur_idx = ZOOM_STEPS
            .iter()
            .position(|&z| (z - s.zoom_multiplier).abs() < 0.05)
            .unwrap_or(0);
        let next_idx = match act {
            "zoom-in" => (cur_idx + 1).min(ZOOM_STEPS.len() - 1),
            "zoom-out" => cur_idx.saturating_sub(1),
            _ => 0,
        };
        s.zoom_multiplier = ZOOM_STEPS[next_idx];
    }
    sync_timeline_view(win, sref);
}

pub fn apply_undo_redo(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, is_redo: bool) {
    let changed = {
        let mut s = sref.borrow_mut();
        let current = std::mem::take(&mut s.cues);
        let next = if is_redo {
            s.undo_stack.redo(current.clone())
        } else {
            s.undo_stack.undo(current.clone())
        };
        if let Some(restored) = next {
            s.cues = restored;
            s.dirty = true;
            true
        } else {
            s.cues = current;
            false
        }
    };
    if changed {
        sync_timeline_view(win, sref);
    }
}

fn current_preview_ms(st: &Rc<RefCell<AppState>>) -> u64 {
    let pos = st
        .borrow()
        .subtitle_player
        .borrow()
        .engine
        .snapshot()
        .position_secs;
    (pos.max(0.0) * 1000.0).round() as u64
}

fn shift_signed(base: u64, delta: i64) -> u64 {
    if delta >= 0 {
        base.saturating_add(delta.unsigned_abs())
    } else {
        base.saturating_sub(delta.unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_monotonic_timeline_ticks_and_clamped_shifts() {
        let ticks = build_tick_marks(120_000, 20.0);
        assert!(ticks.len() >= 3);
        assert_eq!(ticks[0].x_px, 0.0);
        assert_eq!(shift_signed(500, -1_000), 0);
        assert_eq!(shift_signed(500, 250), 750);
    }
}
