//! Persistensi antrian audio ke/dari SQLite (`PlaylistRepository`) di thread background.

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

use crate::{
    domain::{
        audio::QueueItem,
        storage::{NewPlaylistItem, PlaylistKind, PlaylistRepository},
    },
    infra::audio_meta,
    ui::{MainWindow, QueueRow, StatusTone},
};

use super::{
    AppState,
    audio_view::{AudioUiState, to_queue_row},
    video_view,
};

const DEFAULT_PLAYLIST_NAME: &str = "Antrian Utama";

pub fn save_queue_to_sqlite(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    audio: &Rc<RefCell<AudioUiState>>,
) {
    let items: Vec<(String, String, i64)> = audio
        .borrow()
        .queue
        .items()
        .iter()
        .map(|it| {
            (
                it.path.to_string_lossy().into_owned(),
                it.title.clone(),
                it.duration_ms,
            )
        })
        .collect();
    let count = items.len();
    if let Err(err) = state.borrow().storage.submit(Box::new(move |db| {
        let target = match db
            .list_playlists()
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.name == DEFAULT_PLAYLIST_NAME))
        {
            Some(existing) => existing,
            None => match db.create_playlist(DEFAULT_PLAYLIST_NAME, PlaylistKind::Audio) {
                Ok(created) => created,
                Err(e) => {
                    tracing::warn!(error = %e, "gagal membuat playlist audio default");
                    return;
                }
            },
        };
        if let Ok(old_items) = db.list_items(target.id) {
            for old in old_items {
                if let Err(e) = db.remove_item(old.id) {
                    tracing::trace!(error = %e, "gagal menghapus item playlist lama");
                }
            }
        }
        for (uri, title, duration_ms) in &items {
            if let Err(e) = db.add_item(&NewPlaylistItem {
                playlist_id: target.id,
                uri,
                title,
                duration_ms: *duration_ms,
            }) {
                tracing::warn!(error = %e, "gagal menambah item playlist");
            }
        }
    })) {
        video_view::notify_status(ui, state, err.to_string(), StatusTone::Warn);
        return;
    }
    video_view::notify_status(
        ui,
        state,
        format!(
            "{} ({count} {})",
            crate::domain::i18n::tr("Playlist disimpan", "Playlist saved"),
            crate::domain::i18n::tr("lagu", "tracks")
        ),
        StatusTone::Ok,
    );
}

pub fn load_saved_playlist_async(state: &Rc<RefCell<AppState>>, audio: &Rc<RefCell<AudioUiState>>) {
    let slot = Arc::clone(&audio.borrow().pending_loaded_queue);
    if let Err(err) = state.borrow().storage.submit(Box::new(move |db| {
        let Some(pl) = db
            .list_playlists()
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.name == DEFAULT_PLAYLIST_NAME))
        else {
            return;
        };
        let Ok(saved) = db.list_items(pl.id) else {
            return;
        };
        if saved.is_empty() {
            return;
        }
        let items: Vec<QueueItem> = saved
            .into_iter()
            .map(|i| {
                let p = PathBuf::from(&i.uri);
                let meta = audio_meta::extract_fallback_metadata(&p);
                QueueItem {
                    id: i.id,
                    path: p,
                    title: i.title,
                    artist: meta.artist,
                    duration_ms: i.duration_ms,
                }
            })
            .collect();
        if let Ok(mut g) = slot.lock() {
            *g = Some(items);
        }
    })) {
        tracing::warn!(error = %err, "gagal menjadwalkan pemuatan playlist audio");
    }
}

pub fn drain_loaded_queue(audio: &Rc<RefCell<AudioUiState>>) {
    let loaded = audio
        .borrow()
        .pending_loaded_queue
        .lock()
        .ok()
        .and_then(|mut g| g.take());
    let Some(items) = loaded else {
        return;
    };
    let mut a = audio.borrow_mut();
    if !a.queue.is_empty() {
        return;
    }
    let rows: Vec<QueueRow> = items
        .iter()
        .enumerate()
        .map(|(i, it)| to_queue_row(it, i == 0))
        .collect();
    a.queue.replace_items(items, Some(0));
    a.queue_model.set_vec(rows);
}
