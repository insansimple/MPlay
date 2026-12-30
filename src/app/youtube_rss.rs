//! Pengelola langganan channel YouTube favorit lokal via Atom RSS & SQLite.

use std::{cell::RefCell, rc::Rc, sync::Arc, thread};

use crate::{
    domain::youtube::{
        YoutubeChannelSub, YoutubeInputKind, YoutubeVideoItem, channel_rss_url, parse_youtube_input,
    },
    infra::{
        http::HttpClient,
        storage::StorageWorker,
        youtube::{
            locate_ytdlp_binary,
            rss::fetch_channel_feed,
            ytdlp::{resolve_channel_metadata, resolve_channel_videos_page},
        },
    },
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, shell,
    youtube_ui::{
        RssRefreshPayload, YoutubeListMode, YoutubeUiEvent, sync_youtube_data_only,
        sync_youtube_to_ui,
    },
};

const CHANNEL_PAGE_SIZE: usize = 20;

pub fn load_initial_subscriptions(state: &Rc<RefCell<AppState>>) {
    let (storage, slot) = {
        let st = state.borrow();
        (
            Rc::clone(&st.storage),
            Arc::clone(&st.youtube_ui.borrow().pending_events),
        )
    };
    let _ = storage.submit(Box::new(move |db| {
        let channels = db.list_youtube_channels().unwrap_or_default();
        let items = db.list_youtube_feed_cache(None).unwrap_or_default();
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::InitialLoaded { channels, items });
        }
    }));
}

pub fn load_channel_feed_from_db(state: &Rc<RefCell<AppState>>, channel_id: Option<String>) {
    let (storage, slot) = {
        let st = state.borrow();
        (
            Rc::clone(&st.storage),
            Arc::clone(&st.youtube_ui.borrow().pending_events),
        )
    };
    let _ = storage.submit(Box::new(move |db| {
        let items = db
            .list_youtube_feed_cache(channel_id.as_deref())
            .unwrap_or_default();
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::FeedLoaded { channel_id, items });
        }
    }));
}

pub fn submit_channel_async(win: &MainWindow, state: &Rc<RefCell<AppState>>, raw: &str) {
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    let normalized = if trimmed.starts_with('@') {
        format!("https://www.youtube.com/{trimmed}")
    } else {
        trimmed
    };
    let slot = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if yt.add_channel_busy {
            return;
        }
        yt.add_channel_busy = true;
        Arc::clone(&yt.pending_events)
    };
    sync_youtube_to_ui(win, &state.borrow().youtube_ui);

    thread::spawn(move || {
        let res = resolve_and_fetch_channel(&normalized);
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::ChannelAdded(res));
        }
    });
}

pub fn toggle_follow_video_channel(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    item: &YoutubeVideoItem,
) {
    let is_sub = {
        let st = state.borrow();
        let yt = st.youtube_ui.borrow();
        yt.channels.iter().any(|c| c.channel_id == item.channel_id)
    };
    if is_sub && !item.channel_id.is_empty() {
        unfollow_channel(win, state, &item.channel_id);
        return;
    }
    if !item.channel_id.is_empty()
        && let Ok(feed_url) = channel_rss_url(&item.channel_id)
    {
        let sub = YoutubeChannelSub {
            channel_id: item.channel_id.clone(),
            channel_name: if item.channel_name.is_empty() {
                item.channel_id.clone()
            } else {
                item.channel_name.clone()
            },
            channel_url: format!("https://www.youtube.com/channel/{}", item.channel_id),
            feed_url,
            added_at: 0,
            last_refreshed_at: 0,
        };
        let slot = Arc::clone(&state.borrow().youtube_ui.borrow().pending_events);
        thread::spawn(move || {
            let res = fetch_sub_feed(sub);
            if let Ok(mut g) = slot.lock() {
                g.push(YoutubeUiEvent::ChannelAdded(res));
            }
        });
        return;
    }
    submit_channel_async(win, state, &item.watch_url);
}

pub fn unfollow_channel(win: &MainWindow, state: &Rc<RefCell<AppState>>, channel_id: &str) {
    let cid = channel_id.to_string();
    let storage = Rc::clone(&state.borrow().storage);
    let _ = storage.submit(Box::new(move |db| {
        if let Err(e) = db.remove_youtube_channel(&cid) {
            tracing::warn!(error = %e, "gagal menghapus langganan channel YouTube");
        }
    }));

    let st = state.borrow();
    let reload_feed = {
        let mut yt = st.youtube_ui.borrow_mut();
        yt.channels.retain(|c| c.channel_id != channel_id);
        if yt.active_channel_id.as_deref() == Some(channel_id) {
            yt.active_channel_id = None;
        }
        matches!(yt.mode, YoutubeListMode::RssFeed)
    };
    sync_youtube_to_ui(win, &st.youtube_ui);
    if reload_feed {
        let active = st.youtube_ui.borrow().active_channel_id.clone();
        load_channel_feed_from_db(state, active);
    }
    shell::set_status(
        win,
        crate::domain::i18n::tr(
            "Channel dihapus dari langganan RSS",
            "Channel removed from RSS subscriptions",
        ),
        StatusTone::Info,
    );
}

pub fn refresh_all_rss_feeds(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (channels, active_cid, slot) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if yt.channels.is_empty() {
            shell::set_status(
                win,
                crate::domain::i18n::tr(
                    "Tambahkan minimal satu channel favorit terlebih dahulu",
                    "Add at least one favorite channel first",
                ),
                StatusTone::Warn,
            );
            return;
        }
        yt.mode = YoutubeListMode::RssFeed;
        yt.view_state = VideoViewState::Loading;
        yt.loading_text = format!(
            "{} {} {}...",
            crate::domain::i18n::tr("Menyegarkan", "Refreshing"),
            yt.channels.len(),
            crate::domain::i18n::tr("feed RSS", "RSS feeds")
        );
        (
            yt.channels.clone(),
            yt.active_channel_id.clone(),
            Arc::clone(&yt.pending_events),
        )
    };
    sync_youtube_to_ui(win, &state.borrow().youtube_ui);

    thread::spawn(move || {
        let res = refresh_channels_worker(&channels, active_cid.as_deref());
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::RssRefreshed(res));
        }
    });
}

pub fn persist_channel_and_feed(
    storage: &Rc<StorageWorker>,
    sub: &YoutubeChannelSub,
    items: &[YoutubeVideoItem],
) {
    let sub_save = sub.clone();
    let items_save = items.to_vec();
    let _ = storage.submit(Box::new(move |db| {
        if let Err(e) = db
            .upsert_youtube_channel(&sub_save)
            .and_then(|()| db.replace_youtube_feed_cache(&sub_save.channel_id, &items_save))
        {
            tracing::warn!(error = %e, "gagal menyimpan langganan RSS YouTube");
        }
    }));
}

pub fn persist_refreshed_feeds(
    storage: &Rc<StorageWorker>,
    channels: &[YoutubeChannelSub],
    batches: Vec<(String, Vec<YoutubeVideoItem>)>,
) {
    let ch_save = channels.to_vec();
    let _ = storage.submit(Box::new(move |db| {
        for sub in &ch_save {
            let _ = db.upsert_youtube_channel(sub);
        }
        for (cid, list) in batches {
            let _ = db.replace_youtube_feed_cache(&cid, &list);
        }
    }));
}

fn resolve_and_fetch_channel(
    input: &str,
) -> Result<(YoutubeChannelSub, Vec<YoutubeVideoItem>), String> {
    let sub = match parse_youtube_input(input).map_err(|e| e.to_string())? {
        YoutubeInputKind::ChannelUrl {
            channel_id: Some(cid),
            url,
            ..
        } => YoutubeChannelSub {
            feed_url: channel_rss_url(&cid).map_err(|e| e.to_string())?,
            channel_name: cid.clone(),
            channel_id: cid,
            channel_url: url,
            added_at: 0,
            last_refreshed_at: 0,
        },
        _ => resolve_channel_metadata(input).map_err(|e| e.to_string())?,
    };
    fetch_sub_feed(sub)
}

fn fetch_sub_feed(
    mut sub: YoutubeChannelSub,
) -> Result<(YoutubeChannelSub, Vec<YoutubeVideoItem>), String> {
    let client = HttpClient::new().map_err(|e| e.to_string())?;
    let (feed_title, items) =
        fetch_channel_feed(&client, &sub.channel_id).map_err(|e| e.to_string())?;
    if let Some(title) = feed_title
        && !title.trim().is_empty()
    {
        sub.channel_name = title;
    }
    Ok((sub, items))
}

fn refresh_channels_worker(
    channels: &[YoutubeChannelSub],
    active_cid: Option<&str>,
) -> Result<RssRefreshPayload, String> {
    let client = HttpClient::new().map_err(|e| e.to_string())?;
    let mut updated_channels = Vec::with_capacity(channels.len());
    let mut batches = Vec::with_capacity(channels.len());
    let mut merged = Vec::new();
    for ch in channels {
        let mut copy = ch.clone();
        if let Ok((title, items)) = fetch_channel_feed(&client, &ch.channel_id) {
            if let Some(t) = title
                && !t.trim().is_empty()
            {
                copy.channel_name = t;
            }
            if active_cid.is_none_or(|cid| cid == ch.channel_id) {
                merged.extend(items.clone());
            }
            batches.push((ch.channel_id.clone(), items));
        }
        updated_channels.push(copy);
    }
    merged.sort_by(|a, b| b.published_label.cmp(&a.published_label));
    Ok(RssRefreshPayload {
        channels: updated_channels,
        batches,
        merged,
    })
}

/// Memuat video tambahan (>15 batas XML RSS) untuk channel tersimpan via `yt-dlp`.
pub fn load_more_channel_videos(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    if locate_ytdlp_binary().is_none() {
        return;
    }
    let (targets, slot) = {
        let st = state.borrow();
        let mut yt = st.youtube_ui.borrow_mut();
        if !yt.has_more || yt.loading_more || yt.searching || yt.channels.is_empty() {
            return;
        }
        let targets: Vec<(String, usize)> = if let Some(cid) = yt.active_channel_id.clone() {
            let start = yt.channel_next_index.get(&cid).copied().unwrap_or(1);
            vec![(cid, start)]
        } else {
            yt.channels
                .iter()
                .map(|c| {
                    let start = yt
                        .channel_next_index
                        .get(&c.channel_id)
                        .copied()
                        .unwrap_or(1);
                    (c.channel_id.clone(), start)
                })
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        yt.loading_more = true;
        (targets, Arc::clone(&yt.pending_events))
    };
    sync_youtube_data_only(win, &state.borrow().youtube_ui.borrow());

    thread::spawn(move || {
        let mut batches = Vec::with_capacity(targets.len());
        let mut any_more = false;
        let mut first_err = None;
        for (cid, start) in targets {
            match resolve_channel_videos_page(&cid, start, CHANNEL_PAGE_SIZE) {
                Ok((items, more)) => {
                    if more {
                        any_more = true;
                    }
                    let next_start = start.saturating_add(items.len().max(1));
                    batches.push((cid, items, next_start));
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err.to_string());
                    }
                }
            }
        }
        let err_out = if batches.is_empty() { first_err } else { None };
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::ChannelMoreFinished {
                batches,
                has_more: any_more,
                err: err_out,
            });
        }
    });
}
