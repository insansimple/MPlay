//! Kontroler layar Radio & TV (Plan 12): daftar virtualized, filter/search ter-debounce,
//! dialog tambah URL & import M3U/XMLTV, favorit, health check, dan pemutaran lewat `PlaybackEngine`.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    domain::{
        media_kind::{ActivePage, MediaKind},
        playback::PlaybackEngine,
        stream::{Channel, EpgProgram, StreamKind, StreamStatus, filter::ChannelFilter},
    },
    ui::{ChannelRow, EpgRow, MainWindow, StatusTone, StreamDialogMode, VideoViewState},
};

use super::{AppState, input, shell, stream_list, stream_ops};

const SEARCH_DEBOUNCE_MS: u64 = 120;

pub struct StreamUiState {
    pub all_channels: Vec<Channel>,
    pub epg_by_tvg_id: HashMap<String, Vec<EpgProgram>>,
    pub filter: ChannelFilter,
    pub filtered_ids: Vec<i64>,
    pub channels_model: Rc<VecModel<ChannelRow>>,
    pub groups_model: Rc<VecModel<SharedString>>,
    pub epg_model: Rc<VecModel<EpgRow>>,
    pub active_channel_id: Option<i64>,
    pub health_cancel: Arc<AtomicBool>,
    pub checking: bool,
    pub search_timer: Timer,
    pub slots: stream_ops::AsyncStreamSlots,
}

impl Default for StreamUiState {
    fn default() -> Self {
        Self {
            all_channels: Vec::new(),
            epg_by_tvg_id: HashMap::new(),
            filter: ChannelFilter::default(),
            filtered_ids: Vec::new(),
            channels_model: Rc::new(VecModel::default()),
            groups_model: Rc::new(VecModel::from(vec![SharedString::from(
                stream_ops::ALL_GROUPS_LABEL,
            )])),
            epg_model: Rc::new(VecModel::default()),
            active_channel_id: None,
            health_cancel: Arc::new(AtomicBool::new(false)),
            checking: false,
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
        ui.set_stream_groups(ModelRc::from(Rc::clone(&s.groups_model)));
        ui.set_epg_entries(ModelRc::from(Rc::clone(&s.epg_model)));
        let mut data = ui.get_radio_tv();
        data.selected_group = stream_ops::ALL_GROUPS_LABEL.into();
        data.dialog_kind = "TV".into();
        data.view_state = VideoViewState::Loading;
        ui.set_radio_tv(data);
    }

    stream_ops::load_from_db_async(&state.borrow().storage, &stream.borrow().slots);
    wire_toolbar_actions(ui, state, stream);
    wire_row_and_dialog_actions(ui, state, stream);
}

pub fn import_local_m3u(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: &Path) {
    shell::apply_page(ui, ActivePage::RadioTv);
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
    shell::set_status(ui, "Mengimpor playlist M3U...", StatusTone::Info);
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
    }
    true
}

pub fn drain_stream_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let stream = Rc::clone(&state.borrow().stream_ui);
    let (loaded, health, epg, err_msg) = {
        let s = stream.borrow();
        let loaded = s.slots.loaded.lock().ok().and_then(|mut g| g.take());
        let health = s.slots.health.lock().ok().and_then(|mut g| g.take());
        let epg = s.slots.epg.lock().ok().and_then(|mut g| g.take());
        let err_msg = s.slots.error.lock().ok().and_then(|mut g| g.take());
        (loaded, health, epg, err_msg)
    };

    if let Some(res) = loaded {
        match res {
            Ok(data) => {
                stream.borrow_mut().all_channels = data.channels;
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

    if let Some(results) = health {
        apply_health_results(ui, state, &stream, results);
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
        let s2 = Rc::clone(&sref);
        let q = text.to_string();
        let timer = &sref.borrow().search_timer;
        timer.stop();
        timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(SEARCH_DEBOUNCE_MS),
            move || {
                s2.borrow_mut().filter.query = q.clone();
                if let Some(w) = w2.upgrade() {
                    stream_list::apply_filter_to_ui(&w, &s2);
                }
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
        stream_list::apply_filter_to_ui(&win, &sref);
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(stream);
    ui.on_stream_action(move |act| {
        let Some(win) = weak.upgrade() else { return };
        handle_stream_action(&win, &st, &sref, act.as_str());
    });
}

fn handle_stream_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    act: &str,
) {
    let mut d = ui.get_radio_tv();
    match act {
        "open-add-dialog" => {
            d.dialog_mode = StreamDialogMode::AddChannel;
            d.dialog_name = "".into();
            d.dialog_url = "".into();
            d.dialog_group = "Umum".into();
            d.dialog_kind = "TV".into();
            d.dialog_ua = "".into();
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "open-m3u-dialog" => {
            d.dialog_mode = StreamDialogMode::ImportM3u;
            d.dialog_name = "".into();
            d.dialog_url = "".into();
            d.dialog_ua = "".into();
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "open-epg-dialog" => {
            d.dialog_mode = StreamDialogMode::ImportEpg;
            d.dialog_name = "".into();
            d.dialog_url = "".into();
            d.dialog_ua = "".into();
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "close-dialog" => {
            d.dialog_mode = StreamDialogMode::None;
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "browse-m3u-file" => input::pick_m3u_async(state),
        "browse-epg-file" => input::pick_epg_async(state),
        "toggle-epg" => {
            d.epg_open = !d.epg_open;
            ui.set_radio_tv(d);
        }
        "refresh-sources" => {
            d.view_state = VideoViewState::Loading;
            ui.set_radio_tv(d);
            stream_ops::load_from_db_async(&state.borrow().storage, &stream.borrow().slots);
        }
        "check-status" => {
            let channels = stream.borrow().all_channels.clone();
            if channels.is_empty() {
                return;
            }
            stream.borrow_mut().checking = true;
            d.checking = true;
            ui.set_radio_tv(d);
            let cancel = Arc::clone(&stream.borrow().health_cancel);
            stream_ops::start_health_check(channels, cancel, &stream.borrow().slots);
            shell::set_status(ui, "Memeriksa status saluran...", StatusTone::Info);
        }
        "cancel-check" => {
            stream.borrow().health_cancel.store(true, Ordering::SeqCst);
            stream.borrow_mut().checking = false;
            d.checking = false;
            ui.set_radio_tv(d);
            shell::set_status(ui, "Pemeriksaan status dibatalkan", StatusTone::Neutral);
        }
        _ => {}
    }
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

fn toggle_favorite(state: &Rc<RefCell<AppState>>, stream: &Rc<RefCell<StreamUiState>>, id: i64) {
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

fn play_channel(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    id: i64,
) {
    let (ch, epg_rows) = {
        let mut s = stream.borrow_mut();
        let Some(ch) = s.all_channels.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let prev = s.active_channel_id.replace(id);
        stream_list::update_active_row(&s.channels_model, &s.filtered_ids, prev, Some(id));
        let rows: Vec<EpgRow> = ch
            .tvg_id
            .as_deref()
            .and_then(|tid| s.epg_by_tvg_id.get(tid))
            .map(|list| list.iter().map(stream_ops::to_epg_row).collect())
            .unwrap_or_default();
        (ch, rows)
    };

    stream.borrow().epg_model.set_vec(epg_rows);
    let mut d = ui.get_radio_tv();
    d.selected_name = ch.name.clone().into();
    d.selected_group_label = ch.group_title.clone().into();
    ui.set_radio_tv(d);

    let is_radio = ch.kind == StreamKind::Radio;
    ui.set_has_active_media(true);
    ui.set_has_playback_media(true);
    ui.set_is_audio_mode(is_radio);
    ui.set_active_media_title(ch.name.clone().into());
    let media_kind = if is_radio {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };

    let st = state.borrow();
    if st.playback.borrow().engine.is_available() {
        let res =
            st.playback
                .borrow_mut()
                .load_media(PathBuf::from(&ch.stream_url), media_kind, 0.0);
        match res {
            Ok(()) => {
                if !is_radio {
                    shell::apply_page(ui, ActivePage::NowPlaying);
                }
                shell::set_status(ui, &format!("Memutar: {}", ch.name), StatusTone::Info);
            }
            Err(err) => shell::set_status(ui, &err.to_string(), StatusTone::Error),
        }
    } else {
        shell::set_status(ui, "Engine pemutar belum siap", StatusTone::Warn);
    }
}

fn apply_health_results(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    results: Vec<(i64, StreamStatus)>,
) {
    {
        let mut s = stream.borrow_mut();
        s.checking = false;
        let map: HashMap<i64, StreamStatus> = results.iter().copied().collect();
        for ch in &mut s.all_channels {
            if let Some(st) = map.get(&ch.id) {
                ch.status = *st;
            }
        }
        for (idx, cid) in s.filtered_ids.iter().enumerate() {
            if let Some(st) = map.get(cid)
                && let Some(mut row) = s.channels_model.row_data(idx)
            {
                row.status_label = st.label_id().into();
                row.status_tone = stream_ops::status_tone(*st);
                s.channels_model.set_row_data(idx, row);
            }
        }
    }
    let mut d = ui.get_radio_tv();
    d.checking = false;
    ui.set_radio_tv(d);
    let count = results.len();
    stream_ops::persist_health_results_async(&state.borrow().storage, results);
    shell::set_status(
        ui,
        &format!("Status diperiksa ({count} saluran)"),
        StatusTone::Ok,
    );
}
