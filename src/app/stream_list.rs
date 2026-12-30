//! Pengelolaan model daftar saluran, filter grup/EPG Now-Next, dan submit dialog Radio & TV (Plan 12).

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use slint::{Model, SharedString, VecModel};

use crate::{
    domain::stream::{
        Channel, EpgProgram, StreamKind, StreamStatus,
        filter::{collect_group_counts, filter_channel_indices},
        m3u::is_allowed_stream_url,
    },
    ui::{
        ChannelRow, EpgRow, MainWindow, StatusTone, StreamDialogMode, StreamGroupRow,
        StreamSourceRow, VideoViewState,
    },
};

use super::{AppState, stream_ops, stream_sources, stream_view::StreamUiState};

pub struct DialogSubmitInput {
    pub name: String,
    pub url: String,
    pub kind: String,
    pub group: String,
    pub ua: String,
}

pub fn handle_dialog_submit(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<StreamUiState>>,
    input: DialogSubmitInput,
) {
    let mode = win.get_radio_tv().dialog_mode;
    if input.url.is_empty() {
        set_dialog_error(win, "URL atau path berkas wajib diisi");
        return;
    }
    let ua_opt = (!input.ua.is_empty()).then_some(input.ua.clone());
    match mode {
        StreamDialogMode::AddChannel | StreamDialogMode::EditChannel => {
            submit_channel_dialog(win, st, sref, mode, input);
        }
        StreamDialogMode::ImportM3u => {
            stream_ops::import_m3u_async(
                &st.borrow().storage,
                &sref.borrow().slots,
                input.name,
                input.url,
                ua_opt,
            );
            close_dialog(win);
        }
        StreamDialogMode::ImportEpg => {
            stream_ops::import_epg_async(
                &st.borrow().storage,
                &sref.borrow().slots,
                input.name,
                input.url,
                ua_opt,
            );
            close_dialog(win);
        }
        StreamDialogMode::None => {}
    }
}

fn submit_channel_dialog(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<StreamUiState>>,
    mode: StreamDialogMode,
    input: DialogSubmitInput,
) {
    if !is_allowed_stream_url(&input.url) {
        set_dialog_error(win, "URL harus memakai skema http:// atau https://");
        return;
    }
    let kind = if input.kind == "Radio" {
        StreamKind::Radio
    } else {
        StreamKind::Tv
    };
    let name = if input.name.trim().is_empty() {
        input.url.clone()
    } else {
        input.name.trim().to_string()
    };
    let group = if input.group.trim().is_empty() {
        "Umum".into()
    } else {
        input.group.trim().to_string()
    };
    if mode == StreamDialogMode::EditChannel {
        let channel_id = i64::from(win.get_radio_tv().edit_channel_id);
        stream_sources::edit_channel_async(
            &st.borrow().storage,
            &sref.borrow().slots,
            channel_id,
            name,
            group,
            kind,
            input.url,
        );
    } else {
        let ch = Channel {
            id: 0,
            source_id: None,
            kind,
            name,
            tvg_id: None,
            tvg_name: None,
            group_title: group,
            country: None,
            logo_url: None,
            stream_url: input.url,
            is_favorite: false,
            status: StreamStatus::Unknown,
            last_watched_at: None,
        };
        stream_ops::add_manual_channel_async(&st.borrow().storage, &sref.borrow().slots, ch);
    }
    close_dialog(win);
}

pub fn rebuild_groups(stream: &Rc<RefCell<StreamUiState>>) {
    let s = stream.borrow();
    let mut source_counts: HashMap<i64, i32> = HashMap::new();
    for ch in &s.all_channels {
        if let Some(sid) = ch.source_id {
            let e = source_counts.entry(sid).or_insert(0);
            *e = e.saturating_add(1);
        }
    }
    let source_rows: Vec<StreamSourceRow> = s
        .all_sources
        .iter()
        .filter(|src| src.source_type == "m3u")
        .map(|src| StreamSourceRow {
            id: i32::try_from(src.id).unwrap_or(0),
            name: src.name.clone().into(),
            count: source_counts.get(&src.id).copied().unwrap_or(0),
            active: s.filter.source_id == Some(src.id),
        })
        .collect();
    s.sources_model.set_vec(source_rows);

    let active_group = s.filter.group.as_deref();
    let mut groups = vec![SharedString::from(stream_ops::ALL_GROUPS_LABEL)];
    let mut group_rows = vec![StreamGroupRow {
        name: stream_ops::ALL_GROUPS_LABEL.into(),
        count: -1,
        active: active_group.is_none(),
    }];
    for (g, count) in collect_group_counts(&s.all_channels) {
        groups.push(SharedString::from(g.as_str()));
        let active = active_group.is_some_and(|cur| cur.eq_ignore_ascii_case(&g));
        group_rows.push(StreamGroupRow {
            name: g.into(),
            count: i32::try_from(count).unwrap_or(i32::MAX),
            active,
        });
    }
    s.groups_model.set_vec(groups);
    s.group_rows_model.set_vec(group_rows);
}

pub fn apply_filter_to_ui(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>) {
    let now_ts = stream_ops::now_unix_secs();
    let (rows, ids, active_row_pos, total, empty_all) = {
        let s = stream.borrow();
        let indices = filter_channel_indices(&s.all_channels, &s.filter);
        let mut ids = Vec::with_capacity(indices.len());
        let mut rows = Vec::with_capacity(indices.len());
        let mut active_row_pos = None;
        for i in indices {
            let ch = &s.all_channels[i];
            let (now_txt, next_txt) = now_next_labels(&s.epg_by_tvg_id, ch, now_ts);
            let is_active = s.active_channel_id == Some(ch.id);
            if is_active {
                active_row_pos = Some(ids.len());
            }
            ids.push(ch.id);
            rows.push(to_channel_row(ch, now_txt, next_txt, is_active));
        }
        (
            rows,
            ids,
            active_row_pos,
            s.all_channels.len(),
            s.all_channels.is_empty(),
        )
    };
    let (shown, checking, done, check_total, live_c, fail_c, off_c) = {
        let mut s = stream.borrow_mut();
        s.filtered_ids = ids;
        s.channels_model.set_vec(rows);
        let counts = super::stream_prune::count_channel_statuses(&s.all_channels);
        (
            s.filtered_ids.len(),
            s.checking,
            s.check_done,
            s.check_total,
            counts.live,
            counts.failed,
            counts.offline,
        )
    };
    let active_row_idx = active_row_pos
        .and_then(|pos| i32::try_from(pos).ok())
        .unwrap_or(-1);
    let mut d = ui.get_radio_tv();
    d.view_state = if empty_all {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    };
    d.active_row_index = active_row_idx;
    if shown == 0 {
        d.selected_row_index = -1;
    } else if d.selected_row_index >= shown as i32 {
        d.selected_row_index = (shown as i32) - 1;
    }
    d.live_count = live_c;
    d.failed_count = fail_c;
    d.offline_count = off_c;
    d.count_text = if checking {
        format!(
            "{} {done}/{check_total}",
            crate::domain::i18n::tr("Diperiksa", "Checked")
        )
        .into()
    } else {
        format!(
            "{shown} / {total} {}",
            crate::domain::i18n::tr("saluran", "channels")
        )
        .into()
    };
    ui.set_radio_tv(d);
    ui.set_stream_active_row_index(active_row_idx);
}

pub fn update_active_row(
    model: &Rc<VecModel<ChannelRow>>,
    ids: &[i64],
    prev: Option<i64>,
    next: Option<i64>,
) {
    if prev == next {
        return;
    }
    for (target, active) in [(prev, false), (next, true)] {
        if let Some(id) = target
            && let Some(pos) = ids.iter().position(|cid| *cid == id)
            && let Some(mut row) = model.row_data(pos)
        {
            row.active = active;
            model.set_row_data(pos, row);
        }
    }
}

fn now_next_labels(
    epg: &HashMap<String, Vec<EpgProgram>>,
    ch: &Channel,
    now_ts: i64,
) -> (String, String) {
    let Some(list) = ch.tvg_id.as_deref().and_then(|tid| epg.get(tid)) else {
        return (String::new(), String::new());
    };
    let mut now = String::new();
    let mut next = String::new();
    for p in list {
        if p.start_ts <= now_ts && now_ts < p.end_ts && now.is_empty() {
            now = p.title.clone();
        } else if p.start_ts > now_ts && next.is_empty() {
            next = p.title.clone();
        }
    }
    (now, next)
}

fn set_dialog_error(ui: &MainWindow, msg: &str) {
    let mut d = ui.get_radio_tv();
    d.dialog_error = msg.into();
    ui.set_radio_tv(d);
}

fn close_dialog(ui: &MainWindow) {
    let mut d = ui.get_radio_tv();
    d.dialog_mode = StreamDialogMode::None;
    d.dialog_error = "".into();
    ui.set_radio_tv(d);
}

pub fn next_wrapped_id(ids: &[i64], current: i64, delta: isize) -> Option<i64> {
    let len = isize::try_from(ids.len()).ok()?;
    if len == 0 {
        return None;
    }
    let pos = ids.iter().position(|id| *id == current).unwrap_or(0);
    let next = (isize::try_from(pos).ok()? + delta).rem_euclid(len);
    usize::try_from(next).ok().and_then(|i| ids.get(i).copied())
}

pub fn to_channel_row(
    ch: &Channel,
    now_text: String,
    next_text: String,
    active: bool,
) -> ChannelRow {
    ChannelRow {
        id: i32::try_from(ch.id).unwrap_or(0),
        name: ch.name.clone().into(),
        group: ch.group_title.clone().into(),
        is_radio: ch.kind == StreamKind::Radio,
        is_favorite: ch.is_favorite,
        status_label: ch.status.label_id().into(),
        status_tone: status_tone(ch.status),
        now_text: now_text.into(),
        next_text: next_text.into(),
        has_logo: false,
        logo: slint::Image::default(),
        active,
    }
}

pub fn status_tone(status: StreamStatus) -> StatusTone {
    match status {
        StreamStatus::Live => StatusTone::Ok,
        StreamStatus::Checking | StreamStatus::Buffering => StatusTone::Info,
        StreamStatus::Offline => StatusTone::Warn,
        StreamStatus::Error => StatusTone::Error,
        StreamStatus::Unknown => StatusTone::Neutral,
    }
}

pub fn to_epg_row(p: &EpgProgram) -> EpgRow {
    EpgRow {
        time_range: format!("{} - {}", fmt_hhmm(p.start_ts), fmt_hhmm(p.end_ts)).into(),
        title: p.title.clone().into(),
        description: p.description.clone().unwrap_or_default().into(),
    }
}

fn fmt_hhmm(ts: i64) -> String {
    let day_secs = ts.rem_euclid(86_400);
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_wrapped_id_wraps_forward_and_backward() {
        let ids = [10, 20, 30];
        assert_eq!(next_wrapped_id(&ids, 10, 1), Some(20));
        assert_eq!(next_wrapped_id(&ids, 30, 1), Some(10));
        assert_eq!(next_wrapped_id(&ids, 10, -1), Some(30));
        assert_eq!(next_wrapped_id(&ids, 20, -1), Some(10));
        assert_eq!(next_wrapped_id(&[], 10, 1), None);
    }
}
