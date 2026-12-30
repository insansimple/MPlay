//! Operasi sumber playlist M3U, preset siaran publik, edit/hapus saluran satuan, & riwayat tontonan.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crate::{
    domain::stream::{StreamKind, presets::find_public_preset},
    infra::storage::{StorageWorker, stream_repo::StoredStreamSource},
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, shell, stream_list, stream_ops, stream_view::StreamUiState};

pub fn load_public_preset_async(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    preset_id: &str,
) {
    let Some(preset) = find_public_preset(preset_id) else {
        shell::set_status(
            ui,
            crate::domain::i18n::tr(
                "Preset siaran publik tidak dikenal",
                "Unknown public broadcast preset",
            ),
            StatusTone::Warn,
        );
        return;
    };
    let mut d = ui.get_radio_tv();
    d.manage_open = false;
    if stream.borrow().all_channels.is_empty() {
        d.view_state = VideoViewState::Loading;
    }
    ui.set_radio_tv(d);

    let st = state.borrow();
    stream_ops::import_m3u_async(
        &st.storage,
        &stream.borrow().slots,
        preset.source_name.to_string(),
        preset.url.to_string(),
        None,
    );
    shell::set_status(
        ui,
        &format!(
            "{} {} ({})...",
            crate::domain::i18n::tr("Mengunduh", "Downloading"),
            preset.label,
            preset.attribution
        ),
        StatusTone::Info,
    );
}

pub fn refresh_single_source_async(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    source_id: i64,
) {
    let src_opt: Option<StoredStreamSource> = stream
        .borrow()
        .all_sources
        .iter()
        .find(|s| s.id == source_id)
        .cloned();
    let Some(src) = src_opt else {
        return;
    };
    if src.source_type != "m3u" || src.url_or_path == "mplay://manual" {
        shell::set_status(
            ui,
            crate::domain::i18n::tr(
                "Sumber manual tidak perlu disinkronkan ulang",
                "Manual source does not need re-syncing",
            ),
            StatusTone::Info,
        );
        return;
    }
    let st = state.borrow();
    stream_ops::import_m3u_async(
        &st.storage,
        &stream.borrow().slots,
        src.name.clone(),
        src.url_or_path,
        src.user_agent,
    );
    shell::set_status(
        ui,
        &format!(
            "{} {}...",
            crate::domain::i18n::tr("Menyegarkan sumber", "Refreshing source"),
            src.name
        ),
        StatusTone::Info,
    );
}

pub fn delete_single_source_async(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    source_id: i64,
) {
    if stream.borrow().checking {
        shell::set_status(
            ui,
            crate::domain::i18n::tr(
                "Hentikan pemeriksaan status sebelum menghapus sumber",
                "Stop status check before removing source",
            ),
            StatusTone::Warn,
        );
        return;
    }
    {
        let mut s = stream.borrow_mut();
        if s.filter.source_id == Some(source_id) {
            s.filter.source_id = None;
            let mut d = ui.get_radio_tv();
            d.active_source_id = -1;
            ui.set_radio_tv(d);
        }
    }
    let slot = Arc::clone(&stream.borrow().slots.loaded);
    if let Err(err) = state.borrow().storage.submit(Box::new(move |db| {
        let res = db
            .delete_stream_source(source_id)
            .and_then(|_| {
                let channels = db.list_channels(None)?;
                let sources = db.list_stream_sources()?;
                Ok((channels, sources))
            })
            .map(|(channels, sources)| stream_ops::LoadedStreamState {
                channels,
                sources,
                notice: Some((
                    crate::domain::i18n::tr("Sumber playlist dihapus", "Playlist source removed")
                        .into(),
                    StatusTone::Ok,
                )),
            })
            .map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal menghapus sumber playlist");
    }
}

pub fn edit_channel_async(
    storage: &Rc<StorageWorker>,
    slots: &stream_ops::AsyncStreamSlots,
    channel_id: i64,
    name: String,
    group: String,
    kind: StreamKind,
    url: String,
) {
    let slot = Arc::clone(&slots.loaded);
    if let Err(err) = storage.submit(Box::new(move |db| {
        let res = db
            .update_channel_details(channel_id, &name, &group, kind, &url)
            .and_then(|()| {
                let channels = db.list_channels(None)?;
                let sources = db.list_stream_sources()?;
                Ok((channels, sources))
            })
            .map(|(channels, sources)| stream_ops::LoadedStreamState {
                channels,
                sources,
                notice: Some((
                    crate::domain::i18n::tr("Detail saluran diperbarui", "Channel details updated")
                        .into(),
                    StatusTone::Ok,
                )),
            })
            .map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas edit saluran");
    }
}

pub fn delete_single_channel_async(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    channel_id: i64,
) {
    let (removed_name, active_cleared) = {
        let mut s = stream.borrow_mut();
        let Some(pos) = s.all_channels.iter().position(|c| c.id == channel_id) else {
            return;
        };
        let name = s.all_channels.remove(pos).name;
        let cleared = if s.active_channel_id == Some(channel_id) {
            s.active_channel_id = None;
            s.epg_model.set_vec(Vec::new());
            true
        } else {
            false
        };
        (name, cleared)
    };

    if let Err(err) = state.borrow().storage.submit(Box::new(move |db| {
        if let Err(e) = db.delete_channel(channel_id) {
            tracing::warn!(error = %e, "gagal menghapus saluran dari SQLite");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas hapus saluran");
    }

    stream_list::rebuild_groups(stream);
    stream_list::apply_filter_to_ui(ui, stream);
    if active_cleared {
        ui.set_stream_channel_active(false);
        let mut d = ui.get_radio_tv();
        d.selected_name = "".into();
        d.selected_group_label = "".into();
        ui.set_radio_tv(d);
    }
    shell::set_status(
        ui,
        &format!("Saluran \"{removed_name}\" dihapus"),
        StatusTone::Ok,
    );
}

pub fn open_edit_channel_dialog(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>, id: i64) {
    let ch_opt = stream
        .borrow()
        .all_channels
        .iter()
        .find(|c| c.id == id)
        .cloned();
    let Some(ch) = ch_opt else {
        return;
    };
    let mut d = ui.get_radio_tv();
    d.dialog_mode = crate::ui::StreamDialogMode::EditChannel;
    d.edit_channel_id = i32::try_from(id).unwrap_or(0);
    d.dialog_name = ch.name.into();
    d.dialog_url = ch.stream_url.into();
    d.dialog_kind = ch.kind.label_id().into();
    d.dialog_group = ch.group_title.into();
    d.dialog_ua = "".into();
    d.dialog_error = "".into();
    ui.set_radio_tv(d);
}

pub fn move_row_selection(ui: &MainWindow, stream: &Rc<RefCell<StreamUiState>>, delta: i32) {
    let count = stream.borrow().filtered_ids.len() as i32;
    if count <= 0 {
        return;
    }
    let mut d = ui.get_radio_tv();
    let cur = if d.selected_row_index < 0 {
        0
    } else {
        d.selected_row_index
    };
    d.selected_row_index = (cur + delta).clamp(0, count - 1);
    ui.set_radio_tv(d);
}

pub fn handle_stream_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    act: &str,
) {
    if handle_dialog_or_panel_action(ui, state, stream, act) {
        return;
    }
    let mut d = ui.get_radio_tv();
    match act {
        "nav-up" | "nav-down" => {
            move_row_selection(ui, stream, if act == "nav-up" { -1 } else { 1 })
        }
        "nav-play" | "nav-fav" | "nav-delete" => {
            if let Ok(u) = usize::try_from(d.selected_row_index)
                && let Some(&cid) = stream.borrow().filtered_ids.get(u)
            {
                match act {
                    "nav-play" => super::stream_view::play_channel(ui, state, stream, cid),
                    "nav-fav" => super::stream_view::toggle_favorite(state, stream, cid),
                    _ => delete_single_channel_async(ui, state, stream, cid),
                }
            }
        }
        "refresh-sources" => {
            d.view_state = VideoViewState::Loading;
            ui.set_radio_tv(d);
            stream_ops::load_from_db_async(&state.borrow().storage, &stream.borrow().slots);
        }
        "check-status" => stream_ops::start_channel_check(ui, stream),
        "cancel-check" => stream_ops::cancel_channel_check(ui, stream),
        "delete-failed" => super::stream_prune::delete_channels_by_statuses(
            ui,
            state,
            stream,
            &[crate::domain::stream::StreamStatus::Error],
        ),
        "delete-offline" => super::stream_prune::delete_channels_by_statuses(
            ui,
            state,
            stream,
            &[crate::domain::stream::StreamStatus::Offline],
        ),
        "delete-failed-offline" => super::stream_prune::delete_channels_by_statuses(
            ui,
            state,
            stream,
            &[
                crate::domain::stream::StreamStatus::Error,
                crate::domain::stream::StreamStatus::Offline,
            ],
        ),
        other => {
            if let Some(preset_id) = other.strip_prefix("preset:") {
                load_public_preset_async(ui, state, stream, preset_id);
            } else if let Some(label) = other.strip_prefix("status:") {
                stream.borrow_mut().filter.status = parse_status_filter(label);
                d.selected_status = label.into();
                ui.set_radio_tv(d);
                stream_list::apply_filter_to_ui(ui, stream);
            }
        }
    }
}

fn handle_dialog_or_panel_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    stream: &Rc<RefCell<StreamUiState>>,
    act: &str,
) -> bool {
    let mut d = ui.get_radio_tv();
    match act {
        "open-add-dialog" => {
            d.dialog_mode = crate::ui::StreamDialogMode::AddChannel;
            d.dialog_name = "".into();
            d.dialog_url = "".into();
            d.dialog_group = "Umum".into();
            d.dialog_kind = "TV".into();
            d.dialog_ua = "".into();
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "open-m3u-dialog" | "open-epg-dialog" => {
            d.dialog_mode = if act == "open-m3u-dialog" {
                crate::ui::StreamDialogMode::ImportM3u
            } else {
                crate::ui::StreamDialogMode::ImportEpg
            };
            d.dialog_name = "".into();
            d.dialog_url = "".into();
            d.dialog_ua = "".into();
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "close-dialog" => {
            d.dialog_mode = crate::ui::StreamDialogMode::None;
            d.dialog_error = "".into();
            ui.set_radio_tv(d);
        }
        "browse-m3u-file" => super::input::pick_m3u_async(state),
        "browse-epg-file" => super::input::pick_epg_async(state),
        "toggle-manage" => {
            d.manage_open = !d.manage_open;
            ui.set_radio_tv(d);
        }
        "toggle-preview" | "toggle-epg" => {
            d.preview_open = !d.preview_open;
            ui.set_radio_tv(d);
        }
        "toggle-prune-menu" => {
            d.prune_open = !d.prune_open;
            ui.set_radio_tv(d);
        }
        "toggle-only-live" => {
            let next = !d.only_live;
            d.only_live = next;
            ui.set_radio_tv(d);
            stream.borrow_mut().filter.only_live = next;
            stream_list::apply_filter_to_ui(ui, stream);
        }
        "focus-search" => {
            d.focus_search_seq = d.focus_search_seq.wrapping_add(1);
            ui.set_radio_tv(d);
        }
        _ => return false,
    }
    true
}

fn parse_status_filter(label: &str) -> Option<crate::domain::stream::StreamStatus> {
    match label {
        "Aktif" => Some(crate::domain::stream::StreamStatus::Live),
        "Gagal" => Some(crate::domain::stream::StreamStatus::Error),
        "Offline" => Some(crate::domain::stream::StreamStatus::Offline),
        "Belum dicek" => Some(crate::domain::stream::StreamStatus::Unknown),
        "Memeriksa" => Some(crate::domain::stream::StreamStatus::Checking),
        "Buffering" => Some(crate::domain::stream::StreamStatus::Buffering),
        _ => None,
    }
}

pub fn touch_watched_async(storage: &Rc<StorageWorker>, channel_id: i64, ts: i64) {
    if let Err(err) = storage.submit(Box::new(move |db| {
        if let Err(e) = db.touch_channel_watched(channel_id, ts) {
            tracing::trace!(error = %e, "gagal menyimpan waktu terakhir ditonton");
        }
    })) {
        tracing::trace!(error = %err, "gagal mengirim touch watched saluran");
    }
}
