//! Pengelolaan model daftar saluran, filter grup/EPG Now-Next, dan submit dialog Radio & TV (Plan 12).

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use slint::{Model, SharedString, VecModel};

use crate::{
    domain::stream::{
        Channel, EpgProgram, StreamKind, StreamStatus,
        filter::{collect_groups, filter_channel_indices},
        m3u::is_allowed_stream_url,
    },
    ui::{ChannelRow, MainWindow, StreamDialogMode, VideoViewState},
};

use super::{AppState, stream_ops, stream_view::StreamUiState};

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
    let ua_opt = (!input.ua.is_empty()).then_some(input.ua);
    match mode {
        StreamDialogMode::AddChannel => {
            if !is_allowed_stream_url(&input.url) {
                set_dialog_error(win, "URL harus memakai skema http:// atau https://");
                return;
            }
            let ch = Channel {
                id: 0,
                source_id: None,
                kind: if input.kind == "Radio" {
                    StreamKind::Radio
                } else {
                    StreamKind::Tv
                },
                name: if input.name.trim().is_empty() {
                    input.url.clone()
                } else {
                    input.name.trim().to_string()
                },
                tvg_id: None,
                tvg_name: None,
                group_title: if input.group.trim().is_empty() {
                    "Umum".into()
                } else {
                    input.group.trim().to_string()
                },
                country: None,
                logo_url: None,
                stream_url: input.url,
                is_favorite: false,
                status: StreamStatus::Unknown,
            };
            stream_ops::add_manual_channel_async(&st.borrow().storage, &sref.borrow().slots, ch);
            close_dialog(win);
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

pub fn rebuild_groups(stream: &Rc<RefCell<StreamUiState>>) {
    let s = stream.borrow();
    let mut groups = vec![SharedString::from(stream_ops::ALL_GROUPS_LABEL)];
    for g in collect_groups(&s.all_channels) {
        groups.push(SharedString::from(g));
    }
    s.groups_model.set_vec(groups);
}

pub fn apply_filter_to_ui(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>) {
    let now_ts = stream_ops::now_unix_secs();
    let (rows, ids, total, empty_all) = {
        let s = stream.borrow();
        let indices = filter_channel_indices(&s.all_channels, &s.filter);
        let mut ids = Vec::with_capacity(indices.len());
        let mut rows = Vec::with_capacity(indices.len());
        for i in indices {
            let ch = &s.all_channels[i];
            let (now_txt, next_txt) = now_next_labels(&s.epg_by_tvg_id, ch, now_ts);
            ids.push(ch.id);
            rows.push(stream_ops::to_channel_row(
                ch,
                now_txt,
                next_txt,
                s.active_channel_id == Some(ch.id),
            ));
        }
        (rows, ids, s.all_channels.len(), s.all_channels.is_empty())
    };
    let (shown, checking, done, check_total) = {
        let mut s = stream.borrow_mut();
        s.filtered_ids = ids;
        s.channels_model.set_vec(rows);
        (
            s.filtered_ids.len(),
            s.checking,
            s.check_done,
            s.check_total,
        )
    };
    let mut d = ui.get_radio_tv();
    d.view_state = if empty_all {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    };
    d.count_text = if checking {
        format!("Diperiksa {done}/{check_total}").into()
    } else {
        format!("{shown} / {total} saluran").into()
    };
    ui.set_radio_tv(d);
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
