//! Pemroses antrean event background untuk tab YouTube Explorer.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use crate::{
    domain::youtube::YoutubeVideoItem,
    infra::youtube::locate_ytdlp_binary,
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, shell,
    youtube_downloads::{apply_download_finished, apply_download_progress, sync_downloads_to_ui},
    youtube_rss::{persist_channel_and_feed, persist_refreshed_feeds},
    youtube_ui::{
        YoutubeListMode, YoutubeUiEvent, YoutubeUiState, append_video_rows, apply_thumb_ready,
        schedule_visible_thumbs, sync_youtube_data_only, sync_youtube_to_ui,
    },
};

const SEARCH_PAGE_SIZE: usize = 20;

#[derive(Default)]
struct SyncFlags {
    full: bool,
    data: bool,
    downloads: bool,
    thumbs: bool,
}

pub fn drain_youtube_updates(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let events = {
        let st = state.borrow();
        let yt = st.youtube_ui.borrow();
        let Ok(mut g) = yt.pending_events.lock() else {
            return;
        };
        if g.is_empty() {
            return;
        }
        std::mem::take(&mut *g)
    };

    let mut flags = SyncFlags::default();
    for ev in events {
        apply_youtube_event(win, state, ev, &mut flags);
    }

    let st = state.borrow();
    if flags.thumbs {
        let cache_dir = st.paths.cache_dir.clone();
        schedule_visible_thumbs(&mut st.youtube_ui.borrow_mut(), cache_dir);
        flags.data = true;
    }
    if flags.full {
        sync_youtube_to_ui(win, &st.youtube_ui);
    } else if flags.data {
        sync_youtube_data_only(win, &st.youtube_ui.borrow());
    }
    if flags.downloads {
        sync_downloads_to_ui(win, &st.youtube_ui);
    }
}

fn apply_youtube_event(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    ev: YoutubeUiEvent,
    flags: &mut SyncFlags,
) {
    let st = state.borrow();
    let mut yt = st.youtube_ui.borrow_mut();
    match ev {
        YoutubeUiEvent::InitialLoaded { channels, items } => {
            yt.channels = channels;
            if yt.videos.is_empty() {
                yt.videos = items;
                yt.has_more = !yt.channels.is_empty() && locate_ytdlp_binary().is_some();
                yt.view_state = list_state(&yt.videos);
                flags.thumbs = !yt.videos.is_empty();
            }
            flags.full = true;
        }
        YoutubeUiEvent::SearchFinished { mode, query, items } => {
            apply_search_finished(&mut yt, mode, query, items, flags);
        }
        YoutubeUiEvent::SearchMoreFinished { query, items } => {
            apply_search_more(win, &mut yt, &query, items, flags);
        }
        YoutubeUiEvent::ChannelMoreFinished {
            batches,
            has_more,
            err,
        } => {
            apply_channel_more(win, &st, &mut yt, batches, has_more, err, flags);
        }
        YoutubeUiEvent::FeedLoaded { channel_id, items } => {
            yt.active_channel_id = channel_id;
            yt.mode = YoutubeListMode::RssFeed;
            yt.has_more = !yt.channels.is_empty() && locate_ytdlp_binary().is_some();
            yt.loading_more = false;
            yt.videos = items;
            yt.error_detail.clear();
            yt.view_state = list_state(&yt.videos);
            flags.thumbs = !yt.videos.is_empty();
            flags.full = true;
        }
        YoutubeUiEvent::ChannelAdded(res) => apply_channel_added(win, &st, &mut yt, res, flags),
        YoutubeUiEvent::RssRefreshed(res) => apply_rss_refreshed(&st, &mut yt, win, res, flags),
        YoutubeUiEvent::ThumbReady { video_id, thumb } => {
            apply_thumb_ready(win, &mut yt, video_id, thumb);
            flags.data = true;
        }
        YoutubeUiEvent::DownloadProgress { task_id, progress } => {
            apply_download_progress(&mut yt, &task_id, progress);
            flags.downloads = true;
        }
        YoutubeUiEvent::DownloadFinished { task_id, result } => {
            apply_download_finished(win, &mut yt, &task_id, result);
            flags.downloads = true;
        }
        YoutubeUiEvent::DownloadDirPicked(dir_opt) => {
            yt.picking_dir = false;
            if let Some(dir) = dir_opt {
                yt.download_dir = dir;
                flags.data = true;
                shell::set_status(
                    win,
                    "Folder simpan unduhan YouTube diperbarui",
                    StatusTone::Ok,
                );
            }
        }
        YoutubeUiEvent::YtDlpUpdated(res) => {
            yt.ytdlp_updating = false;
            match res {
                Ok(msg) => shell::set_status(win, &msg, StatusTone::Ok),
                Err(msg) => shell::set_status(
                    win,
                    &format!("Gagal update yt-dlp: {msg}"),
                    StatusTone::Error,
                ),
            }
            flags.data = true;
        }
    }
}

fn apply_search_finished(
    yt: &mut YoutubeUiState,
    mode: YoutubeListMode,
    query: String,
    items: Result<(Vec<YoutubeVideoItem>, bool), String>,
    flags: &mut SyncFlags,
) {
    yt.searching = false;
    yt.loading_more = false;
    yt.mode = mode;
    yt.active_query = query;
    yt.visible_first = 0;
    yt.visible_last = 10;
    match items {
        Ok((list, has_more)) => {
            yt.search_next_index = list.len() + 1;
            yt.has_more = has_more;
            yt.videos = list;
            yt.error_detail.clear();
            yt.view_state = list_state(&yt.videos);
            flags.thumbs = !yt.videos.is_empty();
        }
        Err(msg) => {
            yt.has_more = false;
            yt.error_detail = msg;
            yt.view_state = VideoViewState::Failed;
        }
    }
    flags.full = true;
}

fn apply_search_more(
    win: &MainWindow,
    yt: &mut YoutubeUiState,
    query: &str,
    items: Result<(Vec<YoutubeVideoItem>, bool), String>,
    flags: &mut SyncFlags,
) {
    if yt.active_query != query {
        return;
    }
    yt.loading_more = false;
    if let Ok((list, has_more)) = items {
        let seen: HashSet<String> = yt.videos.iter().map(|v| v.video_id.clone()).collect();
        let fresh: Vec<YoutubeVideoItem> = list
            .into_iter()
            .filter(|v| !seen.contains(&v.video_id))
            .collect();
        yt.search_next_index = yt.search_next_index.saturating_add(SEARCH_PAGE_SIZE);
        yt.has_more = has_more && !fresh.is_empty();
        if !fresh.is_empty() {
            yt.videos.extend(fresh.clone());
            append_video_rows(win, yt, &fresh);
            flags.thumbs = true;
        }
    } else {
        yt.has_more = false;
    }
    flags.data = true;
}

fn apply_channel_more(
    win: &MainWindow,
    st: &AppState,
    yt: &mut YoutubeUiState,
    batches: Vec<(String, Vec<YoutubeVideoItem>, usize)>,
    has_more: bool,
    err: Option<String>,
    flags: &mut SyncFlags,
) {
    yt.loading_more = false;
    if let Some(msg) = err {
        yt.has_more = false;
        shell::set_status(
            win,
            &format!("Gagal memuat video channel tambahan: {msg}"),
            StatusTone::Warn,
        );
        flags.data = true;
        return;
    }
    let mut db_batches = Vec::with_capacity(batches.len());
    let mut seen: HashSet<String> = yt.videos.iter().map(|v| v.video_id.clone()).collect();
    let mut fresh = Vec::new();
    for (cid, items, next_start) in batches {
        yt.channel_next_index.insert(cid.clone(), next_start);
        for v in &items {
            if seen.insert(v.video_id.clone()) {
                fresh.push(v.clone());
            }
        }
        db_batches.push((cid, items));
    }
    if !db_batches.is_empty() {
        let channels_copy = yt.channels.clone();
        persist_refreshed_feeds(&st.storage, &channels_copy, db_batches);
    }
    yt.has_more = has_more;
    if !fresh.is_empty() {
        yt.videos.extend(fresh.clone());
        append_video_rows(win, yt, &fresh);
        flags.thumbs = true;
    }
    flags.data = true;
}

fn apply_channel_added(
    win: &MainWindow,
    st: &AppState,
    yt: &mut YoutubeUiState,
    res: Result<
        (
            crate::domain::youtube::YoutubeChannelSub,
            Vec<YoutubeVideoItem>,
        ),
        String,
    >,
    flags: &mut SyncFlags,
) {
    yt.add_channel_busy = false;
    match res {
        Ok((sub, feed_items)) => {
            persist_channel_and_feed(&st.storage, &sub, &feed_items);
            yt.adding_channel = false;
            yt.add_channel_text.clear();
            yt.channels.retain(|c| c.channel_id != sub.channel_id);
            yt.channels.push(sub.clone());
            yt.channels
                .sort_by_key(|c| c.channel_name.to_ascii_lowercase());
            if matches!(yt.mode, YoutubeListMode::RssFeed) && !feed_items.is_empty() {
                yt.active_channel_id = Some(sub.channel_id.clone());
                yt.channel_next_index.insert(sub.channel_id.clone(), 1);
                yt.has_more = locate_ytdlp_binary().is_some();
                yt.videos = feed_items;
                yt.view_state = VideoViewState::Active;
                flags.thumbs = true;
            }
            shell::set_status(
                win,
                &format!("Mengikuti channel {} via RSS", sub.channel_name),
                StatusTone::Ok,
            );
        }
        Err(msg) => shell::set_status(
            win,
            &format!("Gagal menambah channel: {msg}"),
            StatusTone::Error,
        ),
    }
    flags.full = true;
}

fn apply_rss_refreshed(
    st: &AppState,
    yt: &mut YoutubeUiState,
    win: &MainWindow,
    res: Result<super::youtube_ui::RssRefreshPayload, String>,
    flags: &mut SyncFlags,
) {
    match res {
        Ok(payload) => {
            persist_refreshed_feeds(&st.storage, &payload.channels, payload.batches);
            yt.channels = payload.channels;
            yt.mode = YoutubeListMode::RssFeed;
            yt.has_more = !yt.channels.is_empty() && locate_ytdlp_binary().is_some();
            yt.videos = payload.merged;
            yt.view_state = list_state(&yt.videos);
            flags.thumbs = !yt.videos.is_empty();
            shell::set_status(
                win,
                crate::domain::i18n::tr(
                    "Feed RSS YouTube diperbarui",
                    "YouTube RSS feeds refreshed",
                ),
                StatusTone::Ok,
            );
        }
        Err(msg) => {
            yt.error_detail = msg;
            yt.view_state = VideoViewState::Failed;
        }
    }
    flags.full = true;
}

fn list_state(items: &[YoutubeVideoItem]) -> VideoViewState {
    if items.is_empty() {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    }
}
