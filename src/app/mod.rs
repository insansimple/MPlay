//! Lapisan aplikasi: penghubung callback UI Slint ke logika `domain` dan layanan `infra`.

mod app_update_view;
mod audio_eq;
mod audio_playlist;
mod audio_view;
mod convert_image;
mod convert_jobs;
mod convert_queue;
mod convert_view;
mod document_events;
mod document_models;
mod document_render;
mod document_search;
mod document_tabs;
mod document_view;
mod download_actions;
mod download_extension;
mod download_view;
mod download_worker;
mod drop_handler;
mod engine_setup_ui;
mod engine_setup_view;
mod image_filmstrip;
mod image_render;
mod image_view;
mod input;
mod launch_handler;
mod library_view;
mod markdown_models;
mod markdown_tabs;
mod markdown_view;
mod mpv_router;
mod playback;
mod print_jobs;
mod print_view;
mod settings_diag;
mod settings_view;
mod shell;
mod shortcuts;
mod stream_list;
mod stream_ops;
mod stream_prune;
mod stream_sources;
mod stream_view;
mod subtitle_dialogs;
mod subtitle_gen;
mod subtitle_models;
mod subtitle_preview;
mod subtitle_service;
mod subtitle_state;
mod subtitle_timeline;
mod subtitle_translate;
mod subtitle_view;
mod video_settings;
mod video_view;
mod win_desktop;
mod win_desktop_settings;
mod youtube_downloads;
mod youtube_events;
mod youtube_playback;
mod youtube_rss;
mod youtube_ui;
mod youtube_view;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, Timer};

use crate::{
    app::{
        app_update_view::AppUpdateUiState, audio_view::AudioUiState, convert_view::ConvertUiState,
        document_view::DocumentUiState, download_view::DownloadUiState,
        engine_setup_view::EngineSetupUiState, image_view::ImageUiState,
        library_view::LibraryUiState, markdown_view::MarkdownUiState, playback::PlaybackController,
        print_view::PrintUiState, settings_view::SettingsUiState, stream_view::StreamUiState,
        subtitle_view::SubtitleUiState, video_view::VideoUiState, youtube_ui::YoutubeUiState,
    },
    domain::{desktop_integration::LaunchRequest, media_kind::MediaKind, storage::AppSettings},
    infra::{
        mpv::MpvEngine,
        storage::{AppPaths, StorageWorker},
        win_single_instance::SingleInstanceHost,
    },
    ui::MainWindow,
};

pub struct AppState {
    pub settings: AppSettings,
    pub paths: AppPaths,
    pub storage: Rc<StorageWorker>,
    pub playback: Rc<RefCell<PlaybackController<MpvEngine>>>,
    pub subtitle_player: Rc<RefCell<PlaybackController<MpvEngine>>>,
    pub pending_media: Rc<RefCell<Option<(PathBuf, MediaKind)>>>,
    pub pending_sub_media: Rc<RefCell<Option<PathBuf>>>,
    pub video_ui: Rc<RefCell<VideoUiState>>,
    pub audio_ui: Rc<RefCell<AudioUiState>>,
    pub image_ui: Rc<RefCell<ImageUiState>>,
    pub document_ui: Rc<RefCell<DocumentUiState>>,
    pub markdown_ui: Rc<RefCell<MarkdownUiState>>,
    pub print_ui: Rc<RefCell<PrintUiState>>,
    pub engine_setup_ui: Rc<RefCell<EngineSetupUiState>>,
    pub library_ui: Rc<RefCell<LibraryUiState>>,
    pub settings_ui: Rc<RefCell<SettingsUiState>>,
    pub app_update_ui: Rc<RefCell<AppUpdateUiState>>,
    pub stream_ui: Rc<RefCell<StreamUiState>>,
    pub convert_ui: Rc<RefCell<ConvertUiState>>,
    pub download_ui: Rc<RefCell<DownloadUiState>>,
    pub subtitle_ui: Rc<RefCell<SubtitleUiState>>,
    pub youtube_ui: Rc<RefCell<YoutubeUiState>>,
    pub pending_dialogs: input::PendingDialogs,
    pub subtitle_dialogs: subtitle_dialogs::SubtitleDialogSlots,
    pub active_media_path: Option<PathBuf>,
    pub win_desktop: Rc<RefCell<win_desktop::WinDesktopState>>,
}

impl AppState {
    pub fn persist_settings(&self) {
        use crate::domain::storage::SettingsRepository;
        let snapshot = self.settings.clone();
        if let Err(err) = self.storage.submit(Box::new(move |db| {
            if let Err(save_err) = db.save_settings(&snapshot) {
                tracing::warn!(error = %save_err, "gagal menyimpan pengaturan aplikasi");
            }
        })) {
            tracing::warn!(error = %err, "gagal mengirim tugas simpan pengaturan");
        }
    }
}

/// Menjaga timer sinkronisasi UI tetap hidup selama event loop utama berjalan.
pub struct AppHandles {
    _sync_timer: Timer,
}

pub fn wire(
    ui: &MainWindow,
    settings: AppSettings,
    storage: StorageWorker,
    paths: AppPaths,
    launch_req: LaunchRequest,
    instance_host: Option<SingleInstanceHost>,
) -> AppHandles {
    // Daftarkan direktori engine terkelola (bin/{mpv,ffmpeg,whisper}) sebelum controller dibuat.
    crate::infra::engine_installer::register_managed_bin_dirs(&paths.bin_dir);
    let storage = Rc::new(storage);
    let hwdec =
        settings_view::parse_hwdec_mode(settings.default_hwdec.as_deref().unwrap_or("auto-safe"));
    let playback = Rc::new(RefCell::new(playback::create_mpv_controller(
        settings.volume,
        hwdec,
    )));
    let subtitle_player = Rc::new(RefCell::new(playback::create_subtitle_preview_controller(
        settings.volume,
    )));
    let pending_media = Rc::new(RefCell::new(None));
    let pending_sub_media = Rc::new(RefCell::new(None));
    let video_ui = Rc::new(RefCell::new(VideoUiState::default()));
    let audio_ui = Rc::new(RefCell::new(AudioUiState::default()));
    let image_ui = Rc::new(RefCell::new(ImageUiState::default()));
    let document_ui = Rc::new(RefCell::new(DocumentUiState::default()));
    let markdown_ui = Rc::new(RefCell::new(MarkdownUiState::default()));
    let print_ui = Rc::new(RefCell::new(PrintUiState::default()));
    let engine_setup_ui = Rc::new(RefCell::new(EngineSetupUiState::default()));
    let library_ui = Rc::new(RefCell::new(LibraryUiState::default()));
    let settings_ui = Rc::new(RefCell::new(SettingsUiState::default()));
    let app_update_ui = Rc::new(RefCell::new(AppUpdateUiState::default()));
    let stream_ui = Rc::new(RefCell::new(StreamUiState::default()));
    let convert_ui = Rc::new(RefCell::new(ConvertUiState::default()));
    if let Some(out) = settings.convert_output_dir.as_deref() {
        convert_ui.borrow_mut().output_dir = Some(PathBuf::from(out));
    }
    let subtitle_ui = Rc::new(RefCell::new(SubtitleUiState::default()));
    let youtube_ui = Rc::new(RefCell::new(YoutubeUiState::new(&paths)));
    let download_ui = Rc::new(RefCell::new(DownloadUiState::new(&settings.downloader)));

    let state = Rc::new(RefCell::new(AppState {
        settings: settings.clone(),
        paths,
        storage: Rc::clone(&storage),
        playback: Rc::clone(&playback),
        subtitle_player: Rc::clone(&subtitle_player),
        pending_media: Rc::clone(&pending_media),
        pending_sub_media: Rc::clone(&pending_sub_media),
        video_ui: Rc::clone(&video_ui),
        audio_ui: Rc::clone(&audio_ui),
        image_ui: Rc::clone(&image_ui),
        document_ui: Rc::clone(&document_ui),
        markdown_ui: Rc::clone(&markdown_ui),
        print_ui: Rc::clone(&print_ui),
        engine_setup_ui: Rc::clone(&engine_setup_ui),
        library_ui: Rc::clone(&library_ui),
        settings_ui: Rc::clone(&settings_ui),
        app_update_ui: Rc::clone(&app_update_ui),
        stream_ui: Rc::clone(&stream_ui),
        convert_ui: Rc::clone(&convert_ui),
        download_ui: Rc::clone(&download_ui),
        subtitle_ui: Rc::clone(&subtitle_ui),
        youtube_ui: Rc::clone(&youtube_ui),
        pending_dialogs: input::PendingDialogs::default(),
        subtitle_dialogs: subtitle_dialogs::SubtitleDialogSlots::default(),
        active_media_path: None,
        win_desktop: Rc::new(RefCell::new(win_desktop::WinDesktopState::new(
            ui,
            instance_host,
            settings.desktop.enable_smtc,
        ))),
    }));

    apply_initial_window_state(ui, &settings);
    mpv_router::wire_mpv_rendering(
        ui,
        &playback,
        &subtitle_player,
        &pending_media,
        &pending_sub_media,
    );
    wire_views(ui, &state);
    wire_close_persistence(ui, &state);

    if !launch_req.is_empty() {
        launch_handler::apply_launch_request(ui, &state, launch_req);
    }

    let sync_timer = playback::start_ui_sync_timer(ui, &state);
    AppHandles {
        _sync_timer: sync_timer,
    }
}

pub(super) fn resync_all_views_language(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let mut s = win.get_app_settings();
    s.cache_size_text = "".into();
    s.update_status = "".into();
    s.mpv_status = "".into();
    s.ffmpeg_status = "".into();
    s.whisper_status = "".into();
    s.llama_status = "".into();
    s.ytdlp_status = "".into();
    s.open_with_status = "".into();
    win.set_app_settings(s);

    settings_view::sync_settings_to_ui(win, state);
    settings_view::refresh_diagnostics_async(state);
    app_update_view::resync_language(win, state);
    engine_setup_ui::sync_engine_rows_to_ui(win, state);
    download_view::sync_tasks_to_ui(win, state);
    subtitle_view::resync_language(win);
    let (lib, stream, yt, audio, video, conv) = {
        let st = state.borrow();
        (
            Rc::clone(&st.library_ui),
            Rc::clone(&st.stream_ui),
            Rc::clone(&st.youtube_ui),
            Rc::clone(&st.audio_ui),
            Rc::clone(&st.video_ui),
            Rc::clone(&st.convert_ui),
        )
    };
    library_view::apply_filter_and_state(win, &lib);
    stream_list::apply_filter_to_ui(win, &stream);
    youtube_ui::sync_youtube_to_ui(win, &yt);
    convert_jobs::sync_ui_summary(win, &conv);
    video_settings::apply_settings_to_ui(win, &video.borrow());
    win.set_repeat_label(audio_view::repeat_label(audio.borrow().queue.repeat()).into());
    win.set_active_preset(audio.borrow().eq.preset.label_localized().into());
}

fn wire_views(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let st = state.borrow();
    let video_ui = Rc::clone(&st.video_ui);
    let audio_ui = Rc::clone(&st.audio_ui);
    let image_ui = Rc::clone(&st.image_ui);
    let document_ui = Rc::clone(&st.document_ui);
    let settings_ui = Rc::clone(&st.settings_ui);
    let library_ui = Rc::clone(&st.library_ui);
    let stream_ui = Rc::clone(&st.stream_ui);
    let convert_ui = Rc::clone(&st.convert_ui);
    let download_ui = Rc::clone(&st.download_ui);
    let subtitle_ui = Rc::clone(&st.subtitle_ui);
    let youtube_ui = Rc::clone(&st.youtube_ui);
    drop(st);

    shell::wire_shell(ui, state);
    video_view::wire_video_view(ui, state, &video_ui);
    audio_view::wire_audio_view(ui, state, &audio_ui);
    image_view::wire_image_view(ui, state, &image_ui);
    document_view::wire_document_view(ui, state, &document_ui);
    markdown_view::wire_markdown_view(ui, state);
    print_view::wire_print_view(ui, state);
    engine_setup_view::wire_engine_setup_view(ui, state);
    library_view::wire_library_view(ui, state, &library_ui);
    settings_view::wire_settings_view(ui, state, &settings_ui);
    stream_view::wire_stream_view(ui, state, &stream_ui);
    convert_view::wire_convert_view(ui, state, &convert_ui);
    download_view::wire_download_view(ui, state, &download_ui);
    subtitle_view::wire_subtitle_view(ui, state, &subtitle_ui);
    youtube_view::wire_youtube_view(ui, state, &youtube_ui);
    input::wire_file_drop(ui, state);
    shortcuts::wire_shortcuts(ui, state);
}

fn apply_initial_window_state(ui: &MainWindow, settings: &AppSettings) {
    let win = ui.window();
    let geo = settings.window.clamped();
    win.set_size(PhysicalSize::new(geo.width, geo.height));
    if let (Some(x), Some(y)) = (geo.x, geo.y) {
        win.set_position(PhysicalPosition::new(x, y));
    }
    if geo.maximized {
        win.set_maximized(true);
        ui.set_is_maximized(true);
    }
    shell::apply_native_window_corners(ui);
    shell::apply_theme(ui, settings.theme);
    shell::apply_page(ui, settings.active_page);
    ui.set_volume(i32::from(settings.volume));
}

fn wire_close_persistence(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
    ui.window().on_close_requested(move || {
        if let Some(win) = weak.upgrade() {
            win_desktop::persist_window_and_resume(&win, &state);
            if win_desktop::should_hide_to_tray_on_close(&state) {
                state.borrow().win_desktop.borrow_mut().hidden_to_tray = true;
                return slint::CloseRequestResponse::HideWindow;
            }
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });
}
