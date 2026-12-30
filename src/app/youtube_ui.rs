//! State UI, cache thumbnail RGBA paralel, dan lazy loading `ListView` untuk tab YouTube.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool},
    thread,
};

use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::{
    domain::youtube::{
        YoutubeChannelSub, YoutubeDownloadProgress, YoutubeDownloadTask, YoutubeQuality,
        YoutubeVideoItem,
    },
    infra::{
        http::HttpClient,
        storage::AppPaths,
        youtube::{locate_ytdlp_binary, thumb_cache::fetch_or_cached_thumb_rgba},
    },
    ui::{MainWindow, VideoViewState, YoutubeChannelRow, YoutubeData, YoutubeVideoRow},
};

use super::youtube_downloads::default_download_dir;

const THUMB_WORKERS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YoutubeListMode {
    SearchResults,
    RssFeed,
    DirectUrl,
}

pub struct RssRefreshPayload {
    pub channels: Vec<YoutubeChannelSub>,
    pub batches: Vec<(String, Vec<YoutubeVideoItem>)>,
    pub merged: Vec<YoutubeVideoItem>,
}

pub enum YoutubeUiEvent {
    InitialLoaded {
        channels: Vec<YoutubeChannelSub>,
        items: Vec<YoutubeVideoItem>,
    },
    SearchFinished {
        mode: YoutubeListMode,
        query: String,
        items: Result<(Vec<YoutubeVideoItem>, bool), String>,
    },
    SearchMoreFinished {
        query: String,
        items: Result<(Vec<YoutubeVideoItem>, bool), String>,
    },
    ChannelMoreFinished {
        batches: Vec<(String, Vec<YoutubeVideoItem>, usize)>,
        has_more: bool,
        err: Option<String>,
    },
    FeedLoaded {
        channel_id: Option<String>,
        items: Vec<YoutubeVideoItem>,
    },
    ChannelAdded(Result<(YoutubeChannelSub, Vec<YoutubeVideoItem>), String>),
    RssRefreshed(Result<RssRefreshPayload, String>),
    ThumbReady {
        video_id: String,
        thumb: Option<(u32, u32, Vec<u8>)>,
    },
    DownloadProgress {
        task_id: String,
        progress: YoutubeDownloadProgress,
    },
    DownloadFinished {
        task_id: String,
        result: Result<PathBuf, String>,
    },
    DownloadDirPicked(Option<PathBuf>),
    YtDlpUpdated(Result<String, String>),
}

pub struct YoutubeUiState {
    pub search_text: String,
    pub active_query: String,
    pub quality: YoutubeQuality,
    pub mode: YoutubeListMode,
    pub view_state: VideoViewState,
    pub loading_text: String,
    pub error_detail: String,
    pub searching: bool,
    pub loading_more: bool,
    pub has_more: bool,
    pub search_next_index: usize,
    pub videos: Vec<YoutubeVideoItem>,
    pub channels: Vec<YoutubeChannelSub>,
    pub active_channel_id: Option<String>,
    pub channel_next_index: HashMap<String, usize>,
    pub adding_channel: bool,
    pub add_channel_text: String,
    pub add_channel_busy: bool,
    pub ytdlp_updating: bool,
    pub active_video_id: Option<String>,
    pub stream_loading: bool,
    pub stream_loading_text: String,
    pub thumbs: HashMap<String, Image>,
    pub thumb_in_flight: HashSet<String>,
    pub thumbs_total: usize,
    pub thumbs_done: usize,
    pub visible_first: usize,
    pub visible_last: usize,
    pub downloads: Vec<YoutubeDownloadTask>,
    pub download_cancels: HashMap<String, Arc<AtomicBool>>,
    pub next_download_seq: u64,
    pub download_dir: PathBuf,
    pub picking_dir: bool,
    pub pending_events: Arc<Mutex<Vec<YoutubeUiEvent>>>,
}

impl YoutubeUiState {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            search_text: String::new(),
            active_query: String::new(),
            quality: YoutubeQuality::Auto1080,
            mode: YoutubeListMode::RssFeed,
            view_state: VideoViewState::Empty,
            loading_text: String::new(),
            error_detail: String::new(),
            searching: false,
            loading_more: false,
            has_more: false,
            search_next_index: 1,
            videos: Vec::new(),
            channels: Vec::new(),
            active_channel_id: None,
            channel_next_index: HashMap::new(),
            adding_channel: false,
            add_channel_text: String::new(),
            add_channel_busy: false,
            ytdlp_updating: false,
            active_video_id: None,
            stream_loading: false,
            stream_loading_text: String::new(),
            thumbs: HashMap::new(),
            thumb_in_flight: HashSet::new(),
            thumbs_total: 0,
            thumbs_done: 0,
            visible_first: 0,
            visible_last: 10,
            downloads: Vec::new(),
            download_cancels: HashMap::new(),
            next_download_seq: 0,
            download_dir: default_download_dir(&paths.data_dir),
            picking_dir: false,
            pending_events: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

/// Menjadwalkan pengambilan thumbnail paralel (maks 4 worker) hanya untuk jendela baris terlihat.
pub fn schedule_visible_thumbs(yt: &mut YoutubeUiState, cache_dir: PathBuf) {
    if yt.videos.is_empty() {
        return;
    }
    let start = yt.visible_first.saturating_sub(3);
    let end = (yt.visible_last + 10).min(yt.videos.len());
    if start >= end {
        return;
    }

    let mut jobs = VecDeque::new();
    for v in &yt.videos[start..end] {
        if yt.thumbs.contains_key(&v.video_id) || yt.thumb_in_flight.contains(&v.video_id) {
            continue;
        }
        if yt.thumb_in_flight.insert(v.video_id.clone()) {
            jobs.push_back((v.video_id.clone(), v.thumbnail_url.clone()));
        }
    }
    if jobs.is_empty() {
        return;
    }

    if yt.thumbs_done >= yt.thumbs_total {
        yt.thumbs_done = 0;
        yt.thumbs_total = jobs.len();
    } else {
        yt.thumbs_total = yt.thumbs_total.saturating_add(jobs.len());
    }

    let worker_count = jobs.len().min(THUMB_WORKERS);
    let queue = Arc::new(Mutex::new(jobs));
    let slot = Arc::clone(&yt.pending_events);
    for _ in 0..worker_count {
        let q = Arc::clone(&queue);
        let dir = cache_dir.clone();
        let s = Arc::clone(&slot);
        thread::spawn(move || {
            let Ok(client) = HttpClient::new() else {
                drain_failed_queue(&q, &s);
                return;
            };
            loop {
                let next = q.lock().ok().and_then(|mut g| g.pop_front());
                let Some((video_id, url)) = next else {
                    break;
                };
                let thumb = fetch_or_cached_thumb_rgba(&client, &dir, &video_id, &url)
                    .map(|d| (d.width, d.height, d.rgba));
                if let Ok(mut g) = s.lock() {
                    g.push(YoutubeUiEvent::ThumbReady { video_id, thumb });
                }
            }
        });
    }
}

fn drain_failed_queue(
    q: &Arc<Mutex<VecDeque<(String, String)>>>,
    slot: &Arc<Mutex<Vec<YoutubeUiEvent>>>,
) {
    while let Some((video_id, _)) = q.lock().ok().and_then(|mut g| g.pop_front()) {
        if let Ok(mut g) = slot.lock() {
            g.push(YoutubeUiEvent::ThumbReady {
                video_id,
                thumb: None,
            });
        }
    }
}

/// Memperbarui satu baris thumbnail pada `VecModel` UI tanpa membangun ulang seluruh list.
pub fn apply_thumb_ready(
    win: &MainWindow,
    yt: &mut YoutubeUiState,
    video_id: String,
    thumb: Option<(u32, u32, Vec<u8>)>,
) {
    yt.thumb_in_flight.remove(&video_id);
    yt.thumbs_done = yt.thumbs_done.saturating_add(1);
    if yt.thumb_in_flight.is_empty() {
        yt.thumbs_done = yt.thumbs_total;
    }

    if let Some((w, h, rgba)) = thumb
        && w > 0
        && h > 0
    {
        let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
        let img = Image::from_rgba8(buf);
        yt.thumbs.insert(video_id.clone(), img.clone());

        let rc_model = win.get_yt_videos();
        if let Some(vec_model) = rc_model
            .as_any()
            .downcast_ref::<VecModel<YoutubeVideoRow>>()
        {
            for (idx, v) in yt.videos.iter().enumerate() {
                if v.video_id == video_id
                    && let Some(mut row) = vec_model.row_data(idx)
                {
                    row.has_thumb = true;
                    row.thumb = img.clone();
                    vec_model.set_row_data(idx, row);
                }
            }
        }
    }
}

pub fn append_video_rows(win: &MainWindow, yt: &YoutubeUiState, appended: &[YoutubeVideoItem]) {
    let rc_model = win.get_yt_videos();
    let Some(vec_model) = rc_model
        .as_any()
        .downcast_ref::<VecModel<YoutubeVideoRow>>()
    else {
        sync_youtube_to_ui_inner(win, yt);
        return;
    };
    for v in appended {
        vec_model.push(build_video_row(yt, v));
    }
    sync_youtube_data_only(win, yt);
}

pub fn sync_youtube_data_only(win: &MainWindow, yt: &YoutubeUiState) {
    let prev = win.get_youtube();
    let mode_title = match yt.mode {
        YoutubeListMode::SearchResults => "Hasil Pencarian",
        YoutubeListMode::RssFeed => "Feed Langganan RSS",
        YoutubeListMode::DirectUrl => "Tautan YouTube",
    };
    let count_text = if yt.videos.is_empty() {
        String::new()
    } else if yt.has_more {
        format!("{} video+", yt.videos.len())
    } else {
        format!("{} video", yt.videos.len())
    };
    let search_text = if !yt.search_text.is_empty() {
        yt.search_text.clone().into()
    } else {
        prev.search_text
    };
    let add_channel_text = if yt.adding_channel && !prev.add_channel_text.is_empty() {
        prev.add_channel_text
    } else {
        yt.add_channel_text.clone().into()
    };
    let thumbs_loading = !yt.thumb_in_flight.is_empty();
    let thumbs_text = if thumbs_loading {
        format!(
            "Menyiapkan thumbnail ({}/{})...",
            yt.thumbs_done.min(yt.thumbs_total),
            yt.thumbs_total
        )
    } else {
        String::new()
    };

    win.set_youtube(YoutubeData {
        view_state: yt.view_state,
        search_text,
        quality_label: yt.quality.label().into(),
        mode_title: mode_title.into(),
        count_text: count_text.into(),
        loading_text: yt.loading_text.clone().into(),
        error_detail: yt.error_detail.clone().into(),
        searching: yt.searching,
        loading_more: yt.loading_more,
        has_more: yt.has_more,
        thumbs_loading,
        thumbs_text: thumbs_text.into(),
        stream_loading: yt.stream_loading,
        stream_loading_text: yt.stream_loading_text.clone().into(),
        ytdlp_ready: locate_ytdlp_binary().is_some(),
        ytdlp_updating: yt.ytdlp_updating,
        active_channel_id: yt.active_channel_id.clone().unwrap_or_default().into(),
        adding_channel: yt.adding_channel,
        add_channel_text,
        add_channel_busy: yt.add_channel_busy,
        download_dir_text: yt.download_dir.display().to_string().into(),
    });
}

pub fn sync_youtube_to_ui(win: &MainWindow, yt_ui: &Rc<RefCell<YoutubeUiState>>) {
    let yt = yt_ui.borrow();
    sync_youtube_to_ui_inner(win, &yt);
}

fn sync_youtube_to_ui_inner(win: &MainWindow, yt: &YoutubeUiState) {
    sync_youtube_data_only(win, yt);

    let channel_rows: Vec<YoutubeChannelRow> = yt
        .channels
        .iter()
        .map(|c| YoutubeChannelRow {
            channel_id: c.channel_id.clone().into(),
            name: c.channel_name.clone().into(),
            feed_info: if c.last_refreshed_at > 0 {
                crate::domain::i18n::tr("Feed tersinkron", "Synced feed").into()
            } else {
                crate::domain::i18n::tr("RSS lokal", "Local RSS").into()
            },
            active: yt.active_channel_id.as_deref() == Some(c.channel_id.as_str()),
        })
        .collect();
    win.set_yt_channels(Rc::new(VecModel::from(channel_rows)).into());

    let video_rows: Vec<YoutubeVideoRow> =
        yt.videos.iter().map(|v| build_video_row(yt, v)).collect();
    win.set_yt_videos(Rc::new(VecModel::from(video_rows)).into());
}

fn build_video_row(yt: &YoutubeUiState, v: &YoutubeVideoItem) -> YoutubeVideoRow {
    let thumb_img = yt.thumbs.get(&v.video_id).cloned();
    YoutubeVideoRow {
        video_id: v.video_id.clone().into(),
        title: v.title.clone().into(),
        channel_id: v.channel_id.clone().into(),
        channel_name: v.channel_name.clone().into(),
        duration_label: v.duration_label.clone().into(),
        published_label: v.published_label.clone().into(),
        view_count_label: v.view_count_label.clone().into(),
        watch_url: v.watch_url.clone().into(),
        has_thumb: thumb_img.is_some(),
        thumb: thumb_img.unwrap_or_default(),
        subscribed: !v.channel_id.is_empty()
            && yt.channels.iter().any(|c| c.channel_id == v.channel_id),
        active: yt.active_video_id.as_deref() == Some(v.video_id.as_str()),
    }
}
