//! Penghubung pemutaran URL streaming (`Radio & TV` / `Pustaka`) dan stream YouTube ke `libmpv2` & Mini PiP.

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Instant};

use crate::{
    domain::{
        media_kind::MediaKind,
        playback::PlaybackCommand,
        storage::{ActivePageKind, MediaType},
        youtube::{YoutubeInputKind, YoutubeQuality, parse_youtube_input},
    },
    infra::youtube::locate_ytdlp_binary,
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, playback, shell};

pub fn open_stream_url(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    url: &str,
    title: Option<&str>,
    is_audio: bool,
) {
    let label = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(url)
        .to_string();
    let kind = if is_audio {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };
    let path = PathBuf::from(url);
    ui.set_has_active_media(true);
    ui.set_active_media_title(label.into());
    ui.set_resume_available(false);
    ui.set_error_detail("".into());
    shell::apply_page(ui, ActivePageKind::NowPlaying);

    let mut st = state.borrow_mut();
    st.active_media_path = Some(path.clone());
    st.settings.active_page = ActivePageKind::NowPlaying;
    st.persist_settings();
    playback::open_playback_media(ui, state, st, path, kind);
}

pub fn open_youtube_stream(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    url: &str,
    title: &str,
    channel_name: &str,
    quality: YoutubeQuality,
    stay_on_youtube_tab: bool,
) {
    let ytdlp_path = locate_ytdlp_binary();
    if ytdlp_path.is_none() {
        let msg = "Engine yt-dlp belum terpasang; buka Unduh / Kelola Engine di Pengaturan";
        shell::set_status(ui, msg, StatusTone::Error);
        return;
    }

    let is_audio = quality.is_audio_only();
    let label = if title.trim().is_empty() {
        url.to_string()
    } else {
        title.trim().to_string()
    };

    ui.set_has_active_media(true);
    ui.set_has_playback_media(true);
    ui.set_active_media_title(label.into());
    ui.set_is_audio_mode(is_audio);
    ui.set_resume_available(false);
    ui.set_error_detail("".into());
    ui.set_video_view_state(VideoViewState::Loading);

    if stay_on_youtube_tab {
        if !is_audio {
            // Fokus user tetap di tab YouTube sambil langsung menampilkan Mini PiP.
            ui.set_pip_enabled(true);
            ui.set_pip_dismissed(false);
        }
    } else {
        if !is_audio {
            ui.set_pip_dismissed(false);
        }
        shell::apply_page(ui, ActivePageKind::NowPlaying);
    }

    if is_audio {
        ui.set_audio_artist_text(channel_name.into());
        ui.set_audio_album_text("YouTube Audio".into());
        ui.set_audio_tech_text("YouTube Stream (Audio-Only)".into());
        ui.set_audio_has_cover(false);
    }

    let mut st = state.borrow_mut();
    st.stream_ui.borrow_mut().active_channel_id = None;
    st.active_media_path = Some(PathBuf::from(url));
    if !stay_on_youtube_tab {
        st.settings.active_page = ActivePageKind::NowPlaying;
        st.persist_settings();
    }

    let mut ctrl = st.playback.borrow_mut();
    if let Some(entry) = ctrl.build_resume_entry(true) {
        playback::save_resume_async(&st.storage, entry);
    }
    ctrl.last_media_type = if is_audio {
        MediaType::Audio
    } else {
        MediaType::Stream
    };
    ctrl.last_resume_save = Instant::now();

    let cmd = PlaybackCommand::OpenYoutubeStream {
        url: url.to_string(),
        title: title.to_string(),
        ytdl_format: quality.ytdl_format().to_string(),
        ytdl_path: ytdlp_path,
    };
    match ctrl.send(cmd) {
        Ok(()) => {
            ui.set_video_surface_active(!is_audio);
            shell::set_status(
                ui,
                crate::domain::i18n::tr("Memuat stream YouTube...", "Loading YouTube stream..."),
                StatusTone::Info,
            );
        }
        Err(err) => {
            st.youtube_ui.borrow_mut().stream_loading = false;
            let msg = err.to_string();
            ui.set_error_detail(msg.clone().into());
            ui.set_video_view_state(VideoViewState::Failed);
            shell::set_status(ui, &msg, StatusTone::Error);
        }
    }
}

pub fn is_youtube_history_url(raw: &str) -> bool {
    matches!(
        parse_youtube_input(raw),
        Ok(YoutubeInputKind::VideoUrl { .. } | YoutubeInputKind::PlaylistUrl { .. })
    )
}

pub fn play_network_history_entry(
    win: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    url: &str,
    title: Option<&str>,
    is_audio: bool,
) {
    if is_youtube_history_url(url) {
        let quality = if is_audio {
            YoutubeQuality::AudioOnly
        } else {
            YoutubeQuality::Auto1080
        };
        open_youtube_stream(win, state, url, title.unwrap_or(url), "", quality, false);
    } else {
        open_stream_url(win, state, url, title, is_audio);
    }
}
