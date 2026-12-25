//! Kontroler layar Pustaka Media (Plan 19 FR-SYS-04): riwayat `media_history` & `playlists` via ListView.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    domain::{
        audio::QueueItem,
        media_kind::{MediaKind, classify_path, is_network_url},
        playback::format_time_hms,
        storage::{
            HistoryRepository, MediaHistoryEntry, MediaType, Playlist, PlaylistItem, PlaylistKind,
            PlaylistRepository,
        },
    },
    infra::audio_meta,
    ui::{HistoryItemRow, MainWindow, PlaylistSummaryRow, StatusTone, VideoViewState},
};

use super::{AppState, audio_view, input, shell, youtube_playback};

const HISTORY_FETCH_LIMIT: usize = 500;

struct LoadedLibrary {
    history: Vec<MediaHistoryEntry>,
    playlists: Vec<(Playlist, usize)>,
}

type LoadedLibrarySlot = Arc<Mutex<Option<Result<LoadedLibrary, String>>>>;
type PlaylistPlaySlot = Arc<Mutex<Option<Result<Vec<PlaylistItem>, String>>>>;

pub struct LibraryUiState {
    pub history_cache: Vec<MediaHistoryEntry>,
    pub playlists_cache: Vec<(Playlist, usize)>,
    pub history_model: Rc<VecModel<HistoryItemRow>>,
    pub playlists_model: Rc<VecModel<PlaylistSummaryRow>>,
    pending_load: LoadedLibrarySlot,
    pending_playlist_play: PlaylistPlaySlot,
}

impl Default for LibraryUiState {
    fn default() -> Self {
        Self {
            history_cache: Vec::new(),
            playlists_cache: Vec::new(),
            history_model: Rc::new(VecModel::default()),
            playlists_model: Rc::new(VecModel::default()),
            pending_load: Arc::new(Mutex::new(None)),
            pending_playlist_play: Arc::new(Mutex::new(None)),
        }
    }
}

pub fn wire_library_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    lib: &Rc<RefCell<LibraryUiState>>,
) {
    {
        let l = lib.borrow();
        ui.set_library_history(ModelRc::from(Rc::clone(&l.history_model)));
        ui.set_library_playlists(ModelRc::from(Rc::clone(&l.playlists_model)));
        let mut d = ui.get_library();
        d.view_state = VideoViewState::Loading;
        d.active_tab = 0;
        d.filter_kind = "all".into();
        ui.set_library(d);
    }

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_library_action(move |act, param| {
        if let Some(win) = weak.upgrade() {
            handle_library_action(&win, &st, act.as_str(), param.as_str());
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    ui.on_library_search_changed(move |q| {
        if let Some(win) = weak.upgrade() {
            let mut d = win.get_library();
            d.search_query = q;
            win.set_library(d);
            let lib_ref = Rc::clone(&st.borrow().library_ui);
            apply_filter_and_state(&win, &lib_ref);
        }
    });

    refresh_library_async(state);
}

pub fn refresh_library_async(state: &Rc<RefCell<AppState>>) {
    let (storage, slot) = {
        let st = state.borrow();
        let lib = st.library_ui.borrow();
        (Rc::clone(&st.storage), Arc::clone(&lib.pending_load))
    };
    if let Err(err) = storage.submit(Box::new(move |db| {
        let res = (|| {
            let history = db
                .list_recent(HISTORY_FETCH_LIMIT)
                .map_err(|e| e.to_string())?;
            let raw_pls = db.list_playlists().map_err(|e| e.to_string())?;
            let mut playlists = Vec::with_capacity(raw_pls.len());
            for pl in raw_pls {
                let count = db.list_items(pl.id).map(|v| v.len()).unwrap_or(0);
                playlists.push((pl, count));
            }
            Ok(LoadedLibrary { history, playlists })
        })();
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        tracing::warn!(error = %err, "gagal menjadwalkan muat pustaka media");
    }
}

pub fn drain_library_updates(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (loaded, playlist_items) = {
        let st = state.borrow();
        let lib = st.library_ui.borrow();
        let l = lib.pending_load.lock().ok().and_then(|mut g| g.take());
        let p = lib
            .pending_playlist_play
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        (l, p)
    };

    if let Some(res) = loaded {
        let lib_ref = Rc::clone(&state.borrow().library_ui);
        match res {
            Ok(data) => {
                {
                    let mut lib = lib_ref.borrow_mut();
                    lib.history_cache = data.history;
                    lib.playlists_cache = data.playlists;
                }
                apply_filter_and_state(win, &lib_ref);
            }
            Err(err) => {
                let mut d = win.get_library();
                d.view_state = VideoViewState::Failed;
                d.error_detail = err.into();
                win.set_library(d);
            }
        }
    }

    if let Some(res) = playlist_items {
        match res {
            Ok(items) => load_playlist_into_player(win, state, items),
            Err(err) => shell::set_status(win, &err, StatusTone::Error),
        }
    }
}

fn handle_library_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    match act {
        "tab-history" | "tab-playlists" => {
            let mut d = win.get_library();
            d.active_tab = i32::from(act == "tab-playlists");
            d.confirm_clear = false;
            win.set_library(d);
            let lib_ref = Rc::clone(&state.borrow().library_ui);
            apply_filter_and_state(win, &lib_ref);
        }
        "filter" => {
            let mut d = win.get_library();
            d.filter_kind = param.into();
            win.set_library(d);
            let lib_ref = Rc::clone(&state.borrow().library_ui);
            apply_filter_and_state(win, &lib_ref);
        }
        "refresh" => {
            let mut d = win.get_library();
            d.view_state = VideoViewState::Loading;
            d.error_detail = "".into();
            win.set_library(d);
            refresh_library_async(state);
        }
        "ask-clear" | "cancel-clear" => {
            let mut d = win.get_library();
            d.confirm_clear = act == "ask-clear";
            win.set_library(d);
        }
        "confirm-clear" => clear_history(win, state),
        "open-media" => input::pick_and_open_media(win, state),
        "play-history" => play_history_entry(win, state, param),
        "delete-history" => delete_history_entry(win, state, param),
        "play-playlist" => trigger_play_playlist(win, state, param),
        "delete-playlist" => delete_playlist_entry(win, state, param),
        _ => {}
    }
}

fn play_history_entry(win: &MainWindow, state: &Rc<RefCell<AppState>>, param: &str) {
    if is_network_url(param) {
        let (title, is_audio) = state
            .borrow()
            .library_ui
            .borrow()
            .history_cache
            .iter()
            .find(|h| h.path_or_url == param)
            .map(|h| (Some(h.title.clone()), h.media_type == MediaType::Audio))
            .unwrap_or((None, false));
        youtube_playback::play_network_history_entry(win, state, param, title.as_deref(), is_audio);
    } else {
        input::open_media_path(win, state, PathBuf::from(param));
    }
}

fn clear_history(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    let _ = st.storage.submit(Box::new(|db| {
        if let Err(e) = db.clear_history() {
            tracing::warn!(error = %e, "gagal menghapus semua riwayat media");
        }
    }));
    st.library_ui.borrow_mut().history_cache.clear();
    let lib_ref = Rc::clone(&st.library_ui);
    drop(st);

    let mut d = win.get_library();
    d.confirm_clear = false;
    win.set_library(d);
    apply_filter_and_state(win, &lib_ref);
    shell::set_status(win, "Semua riwayat pemutaran dibersihkan", StatusTone::Ok);
}

fn delete_history_entry(win: &MainWindow, state: &Rc<RefCell<AppState>>, path: &str) {
    let key = path.to_string();
    let st = state.borrow();
    let _ = st.storage.submit(Box::new(move |db| {
        let _ = db.delete_entry(&key);
    }));
    st.library_ui
        .borrow_mut()
        .history_cache
        .retain(|h| h.path_or_url != path);
    let lib_ref = Rc::clone(&st.library_ui);
    drop(st);
    apply_filter_and_state(win, &lib_ref);
}

fn trigger_play_playlist(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw_id: &str) {
    let Ok(id) = raw_id.parse::<i64>() else {
        return;
    };
    let (storage, slot) = {
        let st = state.borrow();
        let lib = st.library_ui.borrow();
        (
            Rc::clone(&st.storage),
            Arc::clone(&lib.pending_playlist_play),
        )
    };
    if let Err(err) = storage.submit(Box::new(move |db| {
        let res = db.list_items(id).map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            *g = Some(res);
        }
    })) {
        shell::set_status(win, &err.to_string(), StatusTone::Error);
    }
}

fn delete_playlist_entry(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw_id: &str) {
    let Ok(id) = raw_id.parse::<i64>() else {
        return;
    };
    let st = state.borrow();
    let _ = st.storage.submit(Box::new(move |db| {
        let _ = db.delete_playlist(id);
    }));
    st.library_ui
        .borrow_mut()
        .playlists_cache
        .retain(|(p, _)| p.id != id);
    let lib_ref = Rc::clone(&st.library_ui);
    drop(st);
    apply_filter_and_state(win, &lib_ref);
}

fn load_playlist_into_player(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    items: Vec<PlaylistItem>,
) {
    let Some(first) = items.first().cloned() else {
        shell::set_status(win, "Playlist kosong", StatusTone::Warn);
        return;
    };
    let first_path = PathBuf::from(&first.uri);
    if matches!(classify_path(&first_path), MediaKind::Audio) {
        let queue_items: Vec<QueueItem> = items
            .into_iter()
            .map(|it| {
                let p = PathBuf::from(&it.uri);
                let meta = audio_meta::extract_fallback_metadata(&p);
                QueueItem {
                    id: it.id,
                    path: p,
                    title: it.title,
                    artist: meta.artist,
                    duration_ms: it.duration_ms,
                }
            })
            .collect();
        let st = state.borrow();
        let audio_ref = Rc::clone(&st.audio_ui);
        drop(st);
        let rows: Vec<_> = queue_items
            .iter()
            .enumerate()
            .map(|(i, it)| audio_view::to_queue_row(it, i == 0))
            .collect();
        {
            let mut a = audio_ref.borrow_mut();
            a.queue.replace_items(queue_items, Some(0));
            a.queue_model.set_vec(rows);
        }
    }
    input::open_media_path(win, state, first_path);
}

fn apply_filter_and_state(win: &MainWindow, lib_ref: &Rc<RefCell<LibraryUiState>>) {
    let d = win.get_library();
    let filter_kind = d.filter_kind.as_str().to_string();
    let query = d.search_query.as_str().trim().to_ascii_lowercase();
    let active_tab = d.active_tab;

    let lib = lib_ref.borrow();
    let filtered: Vec<HistoryItemRow> = filter_history(&lib.history_cache, &filter_kind, &query)
        .into_iter()
        .map(to_history_row)
        .collect();
    let pl_rows: Vec<PlaylistSummaryRow> = lib
        .playlists_cache
        .iter()
        .map(|(pl, count)| to_playlist_row(pl, *count))
        .collect();
    let empty = if active_tab == 0 {
        filtered.is_empty()
    } else {
        pl_rows.is_empty()
    };
    lib.history_model.set_vec(filtered);
    lib.playlists_model.set_vec(pl_rows);
    drop(lib);

    let mut nd = win.get_library();
    nd.view_state = if empty {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    };
    win.set_library(nd);
}

#[must_use]
pub fn filter_history<'a>(
    entries: &'a [MediaHistoryEntry],
    filter_kind: &str,
    query_lower: &str,
) -> Vec<&'a MediaHistoryEntry> {
    entries
        .iter()
        .filter(|e| match filter_kind {
            "video" => e.media_type == MediaType::Video,
            "audio" => e.media_type == MediaType::Audio,
            "image" => e.media_type == MediaType::Image,
            "document" => e.media_type == MediaType::Document,
            "markdown" => e.media_type == MediaType::Markdown,
            _ => true,
        })
        .filter(|e| {
            query_lower.is_empty()
                || e.title.to_ascii_lowercase().contains(query_lower)
                || e.path_or_url.to_ascii_lowercase().contains(query_lower)
        })
        .collect()
}

fn to_history_row(e: &MediaHistoryEntry) -> HistoryItemRow {
    let (progress_text, progress_ratio) = match e.media_type {
        MediaType::Markdown => {
            let lines = e.duration_ms.max(0);
            let txt = if lines > 0 {
                format!("{lines} baris")
            } else {
                "Dokumen Teks".into()
            };
            (txt, 0.0)
        }
        MediaType::Document => {
            let page = e.last_position_ms.max(1);
            let ratio = if e.duration_ms > 0 {
                (page as f32 / e.duration_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let txt = if e.duration_ms > 0 {
                format!("Halaman {page} / {}", e.duration_ms)
            } else {
                format!("Halaman {page}")
            };
            (txt, ratio)
        }
        _ => {
            let ratio = if e.duration_ms > 0 {
                (e.last_position_ms as f32 / e.duration_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pos_s = (e.last_position_ms.max(0) as f64) / 1000.0;
            let dur_s = (e.duration_ms.max(0) as f64) / 1000.0;
            let txt = if e.duration_ms > 0 {
                format!(
                    "{} / {} ({:.0}%)",
                    format_time_hms(pos_s),
                    format_time_hms(dur_s),
                    ratio * 100.0
                )
            } else if e.last_position_ms > 0 {
                format_time_hms(pos_s)
            } else {
                "Selesai / Baru".into()
            };
            (txt, ratio)
        }
    };
    HistoryItemRow {
        path: e.path_or_url.clone().into(),
        title: if e.title.trim().is_empty() {
            e.path_or_url.clone().into()
        } else {
            e.title.clone().into()
        },
        media_type: e.media_type.as_str().into(),
        progress_text: progress_text.into(),
        progress_ratio,
        play_count: i32::try_from(e.play_count.max(1)).unwrap_or(i32::MAX),
    }
}

fn to_playlist_row(pl: &Playlist, count: usize) -> PlaylistSummaryRow {
    let kind_label = match pl.kind {
        PlaylistKind::Video => "Playlist Video",
        PlaylistKind::Audio => "Playlist Audio",
        PlaylistKind::Mixed => "Playlist Campuran",
    };
    PlaylistSummaryRow {
        id: i32::try_from(pl.id).unwrap_or(0),
        name: pl.name.clone().into(),
        kind_label: kind_label.into(),
        item_count: i32::try_from(count).unwrap_or(i32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(path: &str, kind: MediaType, title: &str) -> MediaHistoryEntry {
        MediaHistoryEntry {
            path_or_url: path.into(),
            media_type: kind,
            title: title.into(),
            last_position_ms: 30_000,
            duration_ms: 120_000,
            play_count: 2,
            last_played_at: 100,
        }
    }
    #[test]
    fn filters_history_by_media_kind_and_query() {
        let items = vec![
            sample("D:\\Video\\Intro.mp4", MediaType::Video, "Intro Video"),
            sample("D:\\Music\\Lagu.mp3", MediaType::Audio, "Lagu Pagi"),
            sample("D:\\Foto\\Sunset.png", MediaType::Image, "Sunset"),
        ];
        assert_eq!(filter_history(&items, "all", "").len(), 3);
        assert_eq!(filter_history(&items, "video", "").len(), 1);
        assert_eq!(filter_history(&items, "audio", "pagi").len(), 1);
        assert_eq!(filter_history(&items, "image", "intro").len(), 0);
    }
}
