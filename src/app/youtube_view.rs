//! Kontroler interaksi tab YouTube Explorer (Plan 23): lazy loading daftar & thumbnail, pencarian, & aksi.

use std::{cell::RefCell, rc::Rc, sync::Arc, thread};

use slint::ComponentHandle;

use crate::{
    domain::{
        playback::{PlaybackSnapshot, PlaybackState},
        youtube::{
            YoutubeDownloadFormat, YoutubeInputKind, YoutubeQuality, YoutubeVideoItem,
            parse_youtube_input,
        },
    },
    infra::youtube::ytdlp::{resolve_url_metadata, search_videos_page, update_ytdlp},
    ui::{MainWindow, StatusTone, VideoViewState},
};

pub use super::youtube_events::drain_youtube_updates;
use super::{
    AppState, engine_setup_view, shell,
    youtube_downloads::{
        cancel_download, dismiss_download, enqueue_download, open_download_folder,
        pick_download_dir_async, sync_downloads_to_ui,
    },
    youtube_playback,
    youtube_rss::{
        load_channel_feed_from_db, load_initial_subscriptions, load_more_channel_videos,
        refresh_all_rss_feeds, submit_channel_async, toggle_follow_video_channel, unfollow_channel,
    },
    youtube_ui::{
        YoutubeListMode, YoutubeUiEvent, YoutubeUiState, schedule_visible_thumbs,
        sync_youtube_data_only, sync_youtube_to_ui,
    },
};

const SEARCH_PAGE_SIZE: usize = 20;
const ROW_HEIGHT_PX: f64 = 112.0;

pub fn wire_youtube_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    yt_ui: &Rc<RefCell<YoutubeUiState>>,
) {
    sync_youtube_to_ui(ui, yt_ui);
    sync_downloads_to_ui(ui, yt_ui);

    let weak_act = ui.as_weak();
    let st_act = Rc::clone(state);
    ui.on_yt_action(move |act, param| {
        if let Some(win) = weak_act.upgrade() {
            handle_yt_action(&win, &st_act, act.as_str(), param.as_str());
        }
    });

    let weak_row = ui.as_weak();
    let st_row = Rc::clone(state);
    ui.on_yt_row_action(move |act, idx, param| {
        if let Some(win) = weak_row.upgrade() {
            handle_yt_row_action(&win, &st_row, act.as_str(), idx, param.as_str());
        }
    });

    let weak_vp = ui.as_weak();
    let st_vp = Rc::clone(state);
    ui.on_yt_viewport_changed(move |vy, vh| {
        if let Some(win) = weak_vp.upgrade() {
            handle_viewport_changed(&win, &st_vp, vy, vh);
        }
    });

    load_initial_subscriptions(state);
}

pub fn refresh_engine_status(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    sync_youtube_to_ui(win, &state.borrow().youtube_ui);
}

/// Menjaga indikator loading pemutaran YouTube tetap sinkron dengan state `libmpv2`.
pub fn sync_stream_loading_state(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    snap: &PlaybackSnapshot,
) {
    let st = state.borrow();
    let mut yt = st.youtube_ui.borrow_mut();
    let is_loading = yt.active_video_id.is_some()
        && matches!(
            snap.state,
            PlaybackState::Loading | PlaybackState::Buffering
        );
    if yt.stream_loading != is_loading {
        yt.stream_loading = is_loading;
        if !is_loading {
            yt.stream_loading_text.clear();
        }
        sync_youtube_data_only(win, &yt);
    }
}

fn handle_viewport_changed(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    viewport_y: f32,
    viewport_h: f32,
) {
    let scroll_top = (-f64::from(viewport_y)).max(0.0);
    let first = (scroll_top / ROW_HEIGHT_PX).floor() as usize;
    let vis_count = (f64::from(viewport_h) / ROW_HEIGHT_PX).ceil().max(4.0) as usize;
    let last = first + vis_count;

    let load_mode = {
        let st = state.borrow();
        let cache_dir = st.paths.cache_dir.clone();
        let mut yt = st.youtube_ui.borrow_mut();
        yt.visible_first = first;
        yt.visible_last = last;
        schedule_visible_thumbs(&mut yt, cache_dir);
        sync_youtube_data_only(win, &yt);
        if yt.has_more && !yt.loading_more && !yt.searching && (last + 3 >= yt.videos.len()) {
            Some(yt.mode)
        } else {
            None
        }
    };
    match load_mode {
        Some(YoutubeListMode::SearchResults) => load_more_search_results(win, state),
        Some(YoutubeListMode::RssFeed) => load_more_channel_videos(win, state),
        _ => {}
    }
}

fn handle_yt_action(win: &MainWindow, state: &Rc<RefCell<AppState>>, act: &str, param: &str) {
    match act {
        "search" | "retry" => {
            let query = if act == "search" && !param.trim().is_empty() {
                param.to_string()
            } else {
                win.get_youtube().search_text.to_string()
            };
            start_search_or_url(win, state, &query);
        }
        "load-more" => {
            let mode = state.borrow().youtube_ui.borrow().mode;
            match mode {
                YoutubeListMode::SearchResults => load_more_search_results(win, state),
                YoutubeListMode::RssFeed => load_more_channel_videos(win, state),
                YoutubeListMode::DirectUrl => {}
            }
        }
        "set-quality" => {
            let preset = YoutubeQuality::all()
                .iter()
                .copied()
                .find(|q| q.label() == param)
                .unwrap_or_else(|| YoutubeQuality::from_id(param));
            state.borrow().youtube_ui.borrow_mut().quality = preset;
            sync_youtube_data_only(win, &state.borrow().youtube_ui.borrow());
        }
        "toggle-add-channel" => {
            let st = state.borrow();
            let mut yt = st.youtube_ui.borrow_mut();
            yt.adding_channel = !yt.adding_channel;
            sync_youtube_data_only(win, &yt);
        }
        "submit-channel" => submit_channel_async(win, state, param),
        "select-channel" => {
            let cid = (!param.trim().is_empty()).then(|| param.trim().to_string());
            load_channel_feed_from_db(state, cid);
        }
        "unfollow-channel" => unfollow_channel(win, state, param),
        "refresh-rss" => refresh_all_rss_feeds(win, state),
        "open-engine-setup" => engine_setup_view::open_dialog(win, state),
        "update-ytdlp" => trigger_ytdlp_update(win, state),
        "pick-download-dir" => pick_download_dir_async(state),
        "open-download-dir" => open_download_folder(win, state, None),
        "reveal-download" => open_download_folder(win, state, Some(param)),
        "cancel-download" => cancel_download(win, state, param),
        "dismiss-download" => dismiss_download(win, state, param),
        _ => {}
    }
}

fn handle_yt_row_action(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    act: &str,
    idx: i32,
    param: &str,
) {
    let Ok(i) = usize::try_from(idx) else {
        return;
    };
    let (item_opt, quality) = {
        let st = state.borrow();
        let yt = st.youtube_ui.borrow();
        (yt.videos.get(i).cloned(), yt.quality)
    };
    let Some(item) = item_opt else { return };

    match act {
        "play-video" => {
            let chosen = if quality.is_audio_only() {
                YoutubeQuality::Auto1080
            } else {
                quality
            };
            play_youtube_item(win, state, &item, chosen);
        }
        "play-audio" => play_youtube_item(win, state, &item, YoutubeQuality::AudioOnly),
        "download" => enqueue_download(win, state, &item, YoutubeDownloadFormat::from_id(param)),
        "toggle-follow" => toggle_follow_video_channel(win, state, &item),
        _ => {}
    }
}

fn play_youtube_item(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    item: &YoutubeVideoItem,
    quality: YoutubeQuality,
) {
    {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        yt.active_video_id = Some(item.video_id.clone());
        yt.stream_loading = true;
        yt.stream_loading_text = if quality.is_audio_only() {
            crate::domain::i18n::tr("Menyiapkan audio YouTube...", "Preparing YouTube audio...")
                .into()
        } else {
            crate::domain::i18n::tr("Menyiapkan video YouTube...", "Preparing YouTube video...")
                .into()
        };
    }
    youtube_playback::open_youtube_stream(
        win,
        state,
        &item.watch_url,
        &item.title,
        &item.channel_name,
        quality,
        true,
    );
    sync_youtube_to_ui(win, &state.borrow().youtube_ui);
}

fn start_search_or_url(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        let cid = state.borrow().youtube_ui.borrow().active_channel_id.clone();
        load_channel_feed_from_db(state, cid);
        return;
    }

    let parsed = match parse_youtube_input(&trimmed) {
        Ok(p) => p,
        Err(err) => {
            let st = state.borrow();
            let mut yt = st.youtube_ui.borrow_mut();
            yt.error_detail = err.to_string();
            yt.view_state = VideoViewState::Failed;
            sync_youtube_data_only(win, &yt);
            return;
        }
    };

    let (mode, slot) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if yt.searching {
            return;
        }
        yt.searching = true;
        yt.loading_more = false;
        yt.has_more = false;
        yt.search_text = trimmed.clone();
        yt.view_state = VideoViewState::Loading;
        let mode = match &parsed {
            YoutubeInputKind::SearchQuery(_) => {
                yt.loading_text = if crate::domain::i18n::active_language().is_en() {
                    format!("Searching \"{trimmed}\" on YouTube...")
                } else {
                    format!("Mencari \"{trimmed}\" di YouTube...")
                };
                YoutubeListMode::SearchResults
            }
            _ => {
                yt.loading_text = crate::domain::i18n::tr(
                    "Mengambil metadata tautan YouTube...",
                    "Fetching YouTube link metadata...",
                )
                .into();
                YoutubeListMode::DirectUrl
            }
        };
        (mode, Arc::clone(&yt.pending_events))
    };
    sync_youtube_to_ui(win, &state.borrow().youtube_ui);

    thread::spawn(move || {
        let items = match parsed {
            YoutubeInputKind::SearchQuery(q) => {
                search_videos_page(&q, 1, SEARCH_PAGE_SIZE).map_err(|e| e.to_string())
            }
            YoutubeInputKind::VideoUrl { url, .. }
            | YoutubeInputKind::PlaylistUrl { url, .. }
            | YoutubeInputKind::ChannelUrl { url, .. } => resolve_url_metadata(&url)
                .map(|v| (v, false))
                .map_err(|e| e.to_string()),
        };
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::SearchFinished {
                mode,
                query: trimmed,
                items,
            });
        }
    });
}

fn load_more_search_results(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (query, start_idx, slot) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if !yt.has_more || yt.loading_more || yt.searching || yt.active_query.is_empty() {
            return;
        }
        yt.loading_more = true;
        (
            yt.active_query.clone(),
            yt.search_next_index,
            Arc::clone(&yt.pending_events),
        )
    };
    sync_youtube_data_only(win, &state.borrow().youtube_ui.borrow());

    thread::spawn(move || {
        let items =
            search_videos_page(&query, start_idx, SEARCH_PAGE_SIZE).map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::SearchMoreFinished { query, items });
        }
    });
}

fn trigger_ytdlp_update(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let slot = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if yt.ytdlp_updating {
            return;
        }
        yt.ytdlp_updating = true;
        Arc::clone(&yt.pending_events)
    };
    sync_youtube_data_only(win, &state.borrow().youtube_ui.borrow());
    shell::set_status(
        win,
        crate::domain::i18n::tr(
            "Memeriksa pembaruan yt-dlp...",
            "Checking yt-dlp updates...",
        ),
        StatusTone::Info,
    );

    thread::spawn(move || {
        let res = update_ytdlp().map_err(|e| e.to_string());
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::YtDlpUpdated(res));
        }
    });
}
