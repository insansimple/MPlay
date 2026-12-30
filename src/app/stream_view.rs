//! Kontroler layar Radio & TV (Plan 12): daftar virtualized, filter/search ter-debounce,
//! dialog tambah URL & import M3U/XMLTV, favorit, health check, dan pemutaran lewat `PlaybackEngine`.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    domain::{
        media_kind::MediaKind,
        playback::PlaybackEngine,
        storage::ActivePageKind,
        stream::{Channel, EpgProgram, StreamKind, filter::ChannelFilter},
    },
    infra::storage::stream_repo::StoredStreamSource,
    ui::{
        ChannelRow, EpgRow, MainWindow, StatusTone, StreamGroupRow, StreamSourceRow, VideoViewState,
    },
};

use super::{AppState, shell, stream_list, stream_ops, stream_sources};

const SEARCH_DEBOUNCE_MS: u64 = 120;

pub struct StreamUiState {
    pub all_channels: Vec<Channel>,
    pub all_sources: Vec<StoredStreamSource>,
    pub epg_by_tvg_id: HashMap<String, Vec<EpgProgram>>,
    pub filter: ChannelFilter,
    pub filtered_ids: Vec<i64>,
    pub channels_model: Rc<VecModel<ChannelRow>>,
    pub sources_model: Rc<VecModel<StreamSourceRow>>,
    pub groups_model: Rc<VecModel<SharedString>>,
    pub group_rows_model: Rc<VecModel<StreamGroupRow>>,
    pub epg_model: Rc<VecModel<EpgRow>>,
    pub active_channel_id: Option<i64>,
    pub health_cancel: Arc<AtomicBool>,
    pub checking: bool,
    pub check_done: usize,
    pub check_total: usize,
    pub search_timer: Timer,
    pub slots: stream_ops::AsyncStreamSlots,
}

impl Default for StreamUiState {
    fn default() -> Self {
        Self {
            all_channels: Vec::new(),
            all_sources: Vec::new(),
            epg_by_tvg_id: HashMap::new(),
            filter: ChannelFilter::default(),
            filtered_ids: Vec::new(),
            channels_model: Rc::new(VecModel::default()),
            sources_model: Rc::new(VecModel::default()),
            groups_model: Rc::new(VecModel::from(vec![SharedString::from(
                stream_ops::ALL_GROUPS_LABEL,
            )])),
            group_rows_model: Rc::new(VecModel::default()),
            epg_model: Rc::new(VecModel::default()),
            active_channel_id: None,
            health_cancel: Arc::new(AtomicBool::new(false)),
            checking: false,
            check_done: 0,
            check_total: 0,
            search_timer: Timer::default(),
            slots: stream_ops::AsyncStreamSlots::default(),
        }
    }
}

pub fn wire_stream_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
) {
    {
        let s = stream.borrow();
        ui.set_stream_channels(ModelRc::from(Rc::clone(&s.channels_model)));
        ui.set_stream_sources(ModelRc::from(Rc::clone(&s.sources_model)));
        ui.set_stream_groups(ModelRc::from(Rc::clone(&s.groups_model)));
        ui.set_stream_group_rows(ModelRc::from(Rc::clone(&s.group_rows_model)));
        ui.set_epg_entries(ModelRc::from(Rc::clone(&s.epg_model)));
        let mut data = ui.get_radio_tv();
        data.selected_group = stream_ops::ALL_GROUPS_LABEL.into();
        data.selected_status = "Semua status".into();
        data.active_source_id = -1;
        data.selected_row_index = -1;
        data.active_row_index = -1;
        data.preview_open = true;
        data.dialog_kind = "TV".into();
        data.view_state = VideoViewState::Loading;
        ui.set_radio_tv(data);
    }

    stream_ops::load_from_db_async(&state.borrow().storage, &stream.borrow().slots);
    wire_toolbar_actions(ui, state, stream);
    wire_row_and_dialog_actions(ui, state, stream);
}

pub fn import_local_m3u(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: &Path) {
    shell::apply_page(ui, ActivePageKind::RadioTv);
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Playlist")
        .to_string();
    let loc = path.to_string_lossy().into_owned();
    let mut data = ui.get_radio_tv();
    data.view_state = VideoViewState::Loading;
    ui.set_radio_tv(data);
    let st = state.borrow();
    stream_ops::import_m3u_async(&st.storage, &st.stream_ui.borrow().slots, name, loc, None);
    shell::set_status(
        ui,
        crate::domain::i18n::tr("Mengimpor playlist M3U...", "Importing M3U playlist..."),
        StatusTone::Info,
    );
}

pub fn set_dialog_picked_path(ui: &MainWindow, path: &Path) {
    let mut data = ui.get_radio_tv();
    data.dialog_url = path.to_string_lossy().into_owned().into();
    if data.dialog_name.is_empty()
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        data.dialog_name = stem.into();
    }
    data.dialog_error = "".into();
    ui.set_radio_tv(data);
}

/// Memutar saluran sebelum (`delta = -1`) atau sesudah (`delta = 1`) pada daftar terfilter aktif.
/// Mengembalikan `true` jika ada saluran streaming yang sedang aktif.
pub fn play_adjacent_channel(ui: &MainWindow, state: &Rc<RefCell<AppState>>, delta: isize) -> bool {
    let stream = Rc::clone(&state.borrow().stream_ui);
    let target_id = {
        let s = stream.borrow();
        let Some(active) = s.active_channel_id else {
            return false;
        };
        stream_list::next_wrapped_id(&s.filtered_ids, active, delta)
    };
    if let Some(id) = target_id {
        play_channel(ui, state, &stream, id);
        return true;
    }
    false
}

pub fn drain_stream_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let stream = Rc::clone(&state.borrow().stream_ui);
    let (loaded, health_batch, epg, err_msg) = {
        let s = stream.borrow();
        let loaded = s.slots.loaded.lock().ok().and_then(|mut g| g.take());
        let health_batch = s
            .slots
            .health
            .lock()
            .ok()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        let epg = s.slots.epg.lock().ok().and_then(|mut g| g.take());
        let err_msg = s.slots.error.lock().ok().and_then(|mut g| g.take());
        (loaded, health_batch, epg, err_msg)
    };

    if let Some(res) = loaded {
        match res {
            Ok(data) => {
                {
                    let mut s = stream.borrow_mut();
                    s.all_channels = data.channels;
                    s.all_sources = data.sources;
                }
                stream_list::rebuild_groups(&stream);
                stream_list::apply_filter_to_ui(ui, &stream);
                if let Some((msg, tone)) = data.notice {
                    shell::set_status(ui, &msg, tone);
                }
            }
            Err(msg) => {
                let mut d = ui.get_radio_tv();
                d.view_state = VideoViewState::Failed;
                d.error_detail = msg.into();
                ui.set_radio_tv(d);
            }
        }
    }

    if !health_batch.is_empty() {
        stream_ops::apply_health_results(ui, state, &stream, health_batch);
    }

    if let Some(programs) = epg {
        let mut map: HashMap<String, Vec<EpgProgram>> = HashMap::new();
        for p in programs {
            map.entry(p.channel_tvg_id.clone()).or_default().push(p);
        }
        stream.borrow_mut().epg_by_tvg_id = map;
        stream_list::apply_filter_to_ui(ui, &stream);
        shell::set_status(ui, "Panduan EPG diperbarui", StatusTone::Ok);
    }

    if let Some(msg) = err_msg {
        let mut d = ui.get_radio_tv();
        d.dialog_error = msg.clone().into();
        if stream.borrow().all_channels.is_empty() {
            d.view_state = VideoViewState::Failed;
            d.error_detail = msg.clone().into();
        }
        ui.set_radio_tv(d);
        shell::set_status(ui, &msg, StatusTone::Error);
    }
}

fn wire_toolbar_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
) {
    let weak = ui.as_weak();
    let sref = Rc::clone(stream);
    ui.on_stream_tab_selected(move |tab| {
        let Some(win) = weak.upgrade() else { return };
        {
            let mut s = sref.borrow_mut();
            s.filter.kind = match tab {
                1 => Some(StreamKind::Tv),
                2 => Some(StreamKind::Radio),
                _ => None,
            };
            s.filter.favorites_only = tab == 3;
            s.filter.recent_only = tab == 4;
        }
        let mut d = win.get_radio_tv();
        d.filter_tab = tab;
        win.set_radio_tv(d);
        stream_list::apply_filter_to_ui(&win, &sref);
    });

    let weak = ui.as_weak();
    let sref = Rc::clone(stream);
    ui.on_stream_search_changed(move |text| {
        let Some(win) = weak.upgrade() else { return };
        let mut d = win.get_radio_tv();
        d.search_text = text.clone();
        win.set_radio_tv(d);

        let w2 = win.as_weak();
        let s2 = Rc::downgrade(&sref);
        let q = text.to_string();
        let timer = &sref.borrow().search_timer;
        timer.stop();
        timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(SEARCH_DEBOUNCE_MS),
            move || {
                let (Some(w), Some(s_rc)) = (w2.upgrade(), s2.upgrade()) else {
                    return;
                };
                s_rc.borrow_mut().filter.query = q.clone();
                stream_list::apply_filter_to_ui(&w, &s_rc);
            },
        );
    });

    let weak = ui.as_weak();
    let sref = Rc::clone(stream);
    ui.on_stream_group_selected(move |group| {
        let Some(win) = weak.upgrade() else { return };
        let g = if group.as_str() == stream_ops::ALL_GROUPS_LABEL {
            None
        } else {
            Some(group.to_string())
        };
        sref.borrow_mut().filter.group = g;
        let mut d = win.get_radio_tv();
        d.selected_group = group;
        win.set_radio_tv(d);
        stream_list::rebuild_groups(&sref);
        stream_list::apply_filter_to_ui(&win, &sref);
    });

    wire_source_actions(ui, state, stream);
}

fn wire_source_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(stream);
    ui.on_stream_source_action(move |act, raw_id| {
        let Some(win) = weak.upgrade() else { return };
        let id = i64::from(raw_id);
        match act.as_str() {
            "select" => {
                sref.borrow_mut().filter.source_id = (id >= 0).then_some(id);
                let mut d = win.get_radio_tv();
                d.active_source_id = raw_id;
                win.set_radio_tv(d);
                stream_list::rebuild_groups(&sref);
                stream_list::apply_filter_to_ui(&win, &sref);
            }
            "refresh" => stream_sources::refresh_single_source_async(&win, &st, &sref, id),
            "delete" => stream_sources::delete_single_source_async(&win, &st, &sref, id),
            _ => {}
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(stream);
    ui.on_stream_action(move |act| {
        let Some(win) = weak.upgrade() else { return };
        stream_sources::handle_stream_action(&win, &st, &sref, act.as_str());
    });
}

fn wire_row_and_dialog_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(stream);
    ui.on_stream_row_action(move |act, raw_id| {
        let Some(win) = weak.upgrade() else { return };
        let id = i64::from(raw_id);
        match act.as_str() {
            "fav" => toggle_favorite(&st, &sref, id),
            "play" => play_channel(&win, &st, &sref, id),
            "edit" => stream_sources::open_edit_channel_dialog(&win, &sref, id),
            "delete" => stream_sources::delete_single_channel_async(&win, &st, &sref, id),
            _ => {}
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(stream);
    ui.on_stream_dialog_submit(move |name, url, kind, group, ua| {
        let Some(win) = weak.upgrade() else { return };
        let input = stream_list::DialogSubmitInput {
            name: name.to_string(),
            url: url.trim().to_string(),
            kind: kind.to_string(),
            group: group.to_string(),
            ua: ua.trim().to_string(),
        };
        stream_list::handle_dialog_submit(&win, &st, &sref, input);
    });
}

pub(super) fn toggle_favorite(
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    id: i64,
) {
    let mut s = stream.borrow_mut();
    let Some(ch) = s.all_channels.iter_mut().find(|c| c.id == id) else {
        return;
    };
    ch.is_favorite = !ch.is_favorite;
    let new_fav = ch.is_favorite;
    if let Some(pos) = s.filtered_ids.iter().position(|cid| *cid == id)
        && let Some(mut row) = s.channels_model.row_data(pos)
    {
        row.is_favorite = new_fav;
        s.channels_model.set_row_data(pos, row);
    }
    stream_ops::persist_favorite_async(&state.borrow().storage, id, new_fav);
}

pub(super) fn play_channel(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    id: i64,
) {
    let now_ts = stream_ops::now_unix_secs();
    let (ch, epg_rows, row_pos) = {
        let mut s = stream.borrow_mut();
        let Some(pos) = s.all_channels.iter().position(|c| c.id == id) else {
            return;
        };
        s.all_channels[pos].last_watched_at = Some(now_ts);
        let ch = s.all_channels[pos].clone();
        let prev = s.active_channel_id.replace(id);
        stream_list::update_active_row(&s.channels_model, &s.filtered_ids, prev, Some(id));
        let row_pos = s.filtered_ids.iter().position(|cid| *cid == id);
        let rows: Vec<EpgRow> = ch
            .tvg_id
            .as_deref()
            .and_then(|tid| s.epg_by_tvg_id.get(tid))
            .map(|list| list.iter().map(stream_list::to_epg_row).collect())
            .unwrap_or_default();
        (ch, rows, row_pos)
    };

    stream.borrow().epg_model.set_vec(epg_rows);
    let active_row_idx = row_pos.and_then(|rp| i32::try_from(rp).ok()).unwrap_or(-1);
    let mut d = ui.get_radio_tv();
    d.selected_name = ch.name.clone().into();
    d.selected_group_label = ch.group_title.clone().into();
    d.active_row_index = active_row_idx;
    if active_row_idx >= 0 {
        d.selected_row_index = active_row_idx;
    }
    if ch.kind != StreamKind::Radio {
        d.preview_open = true;
    }
    ui.set_radio_tv(d);

    let is_radio = ch.kind == StreamKind::Radio;
    ui.set_stream_channel_active(true);
    ui.set_stream_active_row_index(active_row_idx);
    ui.set_has_active_media(true);
    ui.set_has_playback_media(true);
    ui.set_is_audio_mode(is_radio);
    ui.set_video_surface_active(!is_radio);
    ui.set_video_view_state(VideoViewState::Loading);
    ui.set_active_media_title(ch.name.clone().into());
    let media_kind = if is_radio {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };

    let st = state.borrow();
    stream_sources::touch_watched_async(&st.storage, id, now_ts);
    if st.playback.borrow().engine.is_available() {
        let res =
            st.playback
                .borrow_mut()
                .load_media(PathBuf::from(&ch.stream_url), media_kind, 0.0);
        match res {
            Ok(()) => {
                let mut label = format!("Memutar: {}", ch.name);
                if !ch.group_title.is_empty() {
                    label.push_str(&format!(" ({})", ch.group_title));
                }
                if let Ok(mut ctrl) = st.playback.try_borrow_mut() {
                    ctrl.set_transient_status(label.clone(), StatusTone::Info);
                }
                shell::set_status(ui, &label, StatusTone::Info);
            }
            Err(err) => shell::set_status(ui, &err.to_string(), StatusTone::Error),
        }
    } else {
        shell::set_status(ui, "Engine pemutar belum siap", StatusTone::Warn);
    }
}
