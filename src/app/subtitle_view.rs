//! Kontroler layar Auto Subtitle, Model Manager, Timeline, dan Editor Segmen (Plan 18.a).

use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Instant};

use slint::{ComponentHandle, Model, ModelRc, SharedString};

use crate::{
    domain::{
        playback::{PlaybackCommand, PlaybackEngine, TrackKind, format_time_hms},
        subtitle::{
            ComputeBackend, SubtitleFormat, TranslationStyle,
            planner::{apply_segment_override, parse_segment_secs},
            timeline::{effective_timeline_duration_ms, ms_to_px},
        },
    },
    infra::{model_manager::total_models_disk_bytes, whisper::WhisperEngine},
    ui::MainWindow,
};

pub use super::subtitle_state::{SubtitleUiState, open_subtitle_file, save_subtitle_to_path};

use super::{
    AppState, subtitle_dialogs, subtitle_gen, subtitle_models, subtitle_preview, subtitle_state,
    subtitle_timeline,
};

pub fn wire_subtitle_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    sub: &Rc<RefCell<SubtitleUiState>>,
) {
    {
        let s = sub.borrow();
        ui.set_subtitle_cues(ModelRc::from(Rc::clone(&s.cues_model)));
        ui.set_subtitle_ticks(ModelRc::from(Rc::clone(&s.ticks_model)));
        ui.set_subtitle_audio_tracks(ModelRc::from(Rc::clone(&s.audio_tracks_model)));
        ui.set_subtitle_models(ModelRc::from(Rc::clone(&s.models_model)));
        ui.set_subtitle_model_options(ModelRc::from(Rc::clone(&s.model_opts_model)));
        ui.set_subtitle_translator_options(ModelRc::from(Rc::clone(&s.translator_opts_model)));
        ui.set_subtitle_stt_languages(ModelRc::from(Rc::clone(&s.stt_langs_model)));
        ui.set_subtitle_translate_sources(ModelRc::from(Rc::clone(&s.translate_sources_model)));
        ui.set_subtitle_translate_targets(ModelRc::from(Rc::clone(&s.translate_targets_model)));

        let mut d = ui.get_auto_subtitle();
        let models_dir = PathBuf::from(subtitle_models::MODELS_DIR_NAME);
        let init_model_id =
            crate::domain::subtitle::model_catalog::default_installed_stt_model_id(|f| {
                models_dir.join(f).is_file()
            });
        let init_tr_id =
            crate::domain::subtitle::model_catalog::default_installed_translator_model_id(|f| {
                models_dir.join(f).is_file()
            });
        d.language_label = "Otomatis".into();
        d.translate_enabled = false;
        d.translate_source_label = "Otomatis".into();
        d.translate_target_label = "Indonesia".into();
        d.style_label = TranslationStyle::default().label_localized().into();
        subtitle_state::apply_selected_stt_model(&mut d, sub, init_model_id, &models_dir);
        subtitle_state::apply_selected_translator_model(&mut d, sub, init_tr_id, &models_dir);
        let seg_secs = state.borrow().settings.subtitle_segment_secs;
        d.speed_label = crate::domain::i18n::tr("Cepat (VAD)", "Fast (VAD)").into();
        d.backend_label = crate::domain::i18n::tr("Otomatis", "Auto").into();
        d.segment_secs_text = seg_secs.to_string().into();
        d.format_label = "SRT".into();
        d.cc_enabled = true;
        d.selected_cue_index = -1;
        d.preview_volume = i32::from(state.borrow().settings.volume);
        d.preview_current_time = "00:00".into();
        d.preview_duration_time = "00:00".into();
        d.zoom_label = "Fit".into();
        d.bottom_tab = 0;

        let (summary, warning) =
            resolve_plan_for_backend("Otomatis", state.borrow().settings.worker_threads, seg_secs);
        d.hardware_summary = summary.into();
        d.warning_text = warning.into();

        let dir = PathBuf::from("models");
        let bytes = total_models_disk_bytes(&dir);
        d.disk_summary = format!("{} MB", bytes / (1024 * 1024)).into();
        d.models_dir = dir.to_string_lossy().into_owned().into();
        d.view_state = crate::ui::VideoViewState::Empty;
        ui.set_auto_subtitle(d);
    }

    wire_actions(ui, state, sub);
    wire_editor_and_timeline(ui, state, sub);
    subtitle_timeline::sync_timeline_view(ui, sub);
}

pub fn refresh_hardware_status(win: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let mut d = win.get_auto_subtitle();
    let seg_secs = parse_segment_secs(d.segment_secs_text.as_str());
    let (summary, warning) = resolve_plan_for_backend(
        d.backend_label.as_str(),
        state.borrow().settings.worker_threads,
        seg_secs,
    );
    d.hardware_summary = summary.into();
    d.warning_text = warning.into();
    win.set_auto_subtitle(d);
}

fn resolve_plan_for_backend(
    backend_label: &str,
    worker_threads: u16,
    segment_secs: u64,
) -> (String, String) {
    let req = match backend_label {
        "GPU saja" | "GPU only" => ComputeBackend::Gpu,
        "CPU" => ComputeBackend::Cpu { threads: 0 },
        _ => ComputeBackend::Auto,
    };
    let mut eng = WhisperEngine::new();
    let plan = apply_segment_override(
        eng.resolve_execution_plan(req, worker_threads, 150, 3_600),
        Some(segment_secs),
    );
    let warning = eng.last_fallback_warning().unwrap_or("").to_string();
    (plan.device_summary, warning)
}

pub fn set_input_media(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    sub: &Rc<RefCell<SubtitleUiState>>,
    path: PathBuf,
) {
    subtitle_preview::open_source_media(ui, state, sub, path);
    subtitle_timeline::sync_timeline_view(ui, sub);
}

fn wire_actions(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    sub: &Rc<RefCell<SubtitleUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(sub);
    ui.on_subtitle_action(move |act| {
        if let Some(win) = weak.upgrade() {
            handle_action(&win, &st, &sref, act.as_str());
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(sub);
    ui.on_subtitle_config_changed(move |key, val| {
        if let Some(win) = weak.upgrade() {
            apply_config_change(&win, &st, &sref, key.as_str(), val);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(sub);
    ui.on_subtitle_model_action(move |act, model_id| {
        if let Some(win) = weak.upgrade() {
            subtitle_models::handle_model_action(&win, &st, &sref, act.as_str(), model_id.as_str());
        }
    });
}

fn apply_config_change(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    key: &str,
    val: SharedString,
) {
    let mut d = win.get_auto_subtitle();
    match key {
        "model" => {
            let dir = PathBuf::from(subtitle_models::MODELS_DIR_NAME);
            subtitle_state::apply_selected_stt_model(&mut d, sref, val.as_str(), &dir);
        }
        "language" => {
            d.language_label = val;
            if d.has_media {
                subtitle_state::sync_translate_source_from_stt(&mut d);
            }
        }
        "translate-enabled" => {
            d.translate_enabled = val.as_str() == "true";
            if d.translate_enabled && d.has_media {
                subtitle_state::sync_translate_source_from_stt(&mut d);
            }
        }
        "translator-model" => {
            let dir = PathBuf::from(subtitle_models::MODELS_DIR_NAME);
            subtitle_state::apply_selected_translator_model(&mut d, sref, val.as_str(), &dir);
        }
        "translate-source" => d.translate_source_label = val,
        "translate-target" => d.translate_target_label = val,
        "style" => d.style_label = val,
        "speed" => d.speed_label = val,
        "backend" => {
            let seg_secs = parse_segment_secs(d.segment_secs_text.as_str());
            let (summary, warning) = resolve_plan_for_backend(
                val.as_str(),
                st.borrow().settings.worker_threads,
                seg_secs,
            );
            d.hardware_summary = summary.into();
            d.warning_text = warning.into();
            d.backend_label = val;
        }
        "segment-secs" => {
            let seg_secs = parse_segment_secs(val.as_str());
            let worker_threads = {
                let mut state = st.borrow_mut();
                state.settings.subtitle_segment_secs = seg_secs;
                state.persist_settings();
                state.settings.worker_threads
            };
            let (summary, warning) =
                resolve_plan_for_backend(d.backend_label.as_str(), worker_threads, seg_secs);
            d.hardware_summary = summary.into();
            d.warning_text = warning.into();
            d.segment_secs_text = val;
        }
        "format" => {
            sref.borrow_mut().output_format = match val.as_str() {
                "VTT" => SubtitleFormat::Vtt,
                "ASS" => SubtitleFormat::Ass,
                "TXT" => SubtitleFormat::Txt,
                _ => SubtitleFormat::Srt,
            };
            d.format_label = val;
        }
        "audio-track" => {
            d.audio_track_label = val.clone();
            win.set_auto_subtitle(d);
            select_audio_track(win, st, sref, val.as_str());
            return;
        }
        _ => {}
    }
    win.set_auto_subtitle(d);
}

fn select_audio_track(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    label: &str,
) {
    let idx = {
        let s = sref.borrow();
        let pos = (0..s.audio_tracks_model.row_count()).find(|&i| {
            s.audio_tracks_model
                .row_data(i)
                .is_some_and(|r| r.as_str() == label)
        });
        pos.and_then(|p| s.audio_track_indices.get(p).copied().flatten())
    };
    if let Some(track_no) = idx {
        let _ = st
            .borrow()
            .subtitle_player
            .borrow_mut()
            .send(PlaybackCommand::SelectTrack {
                kind: TrackKind::Audio,
                id: Some(i64::from(track_no) + 1),
            });
        subtitle_preview::reload_waveform_for_track(win, sref, Some(track_no));
    }
}

fn handle_action(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    act: &str,
) {
    match act {
        "open-models" | "close-models" => {
            let mut d = win.get_auto_subtitle();
            d.model_dialog_open = act == "open-models";
            win.set_auto_subtitle(d);
        }
        "generate" => subtitle_gen::start_generation(win, st, sref),
        "translate-existing" => {
            super::subtitle_translate::start_existing_translation(win, st, sref)
        }
        "cancel" => subtitle_gen::cancel_generation(win, sref),
        "insert-cue" => subtitle_timeline::insert_at_playhead(win, st, sref),
        "shift-minus" | "shift-plus" => {
            subtitle_timeline::shift_global(
                win,
                sref,
                if act == "shift-minus" { -250 } else { 250 },
            );
        }
        "undo" | "redo" => subtitle_timeline::apply_undo_redo(win, sref, act == "redo"),
        "zoom-in" | "zoom-out" | "zoom-fit" => subtitle_timeline::step_zoom(win, sref, act),
        "save" => subtitle_state::save_current_subtitle(win, st, sref),
        "pick-media" => subtitle_dialogs::pick_media_async(st),
        "open-subtitle" => subtitle_dialogs::pick_open_subtitle_async(st),
        "import-model" => subtitle_dialogs::pick_import_model_async(st),
        _ => handle_preview_action(win, st, sref, act),
    }
}

fn handle_preview_action(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    act: &str,
) {
    match act {
        "clear-media" => subtitle_preview::clear_workspace(win, st, sref),
        "toggle-cc" => {
            let mut d = win.get_auto_subtitle();
            d.cc_enabled = !d.cc_enabled;
            win.set_auto_subtitle(d);
        }
        "tab-timeline" | "tab-editor" => {
            let mut d = win.get_auto_subtitle();
            d.bottom_tab = i32::from(act == "tab-editor");
            win.set_auto_subtitle(d);
        }
        "preview-play-pause" => {
            let _ = st
                .borrow()
                .subtitle_player
                .borrow_mut()
                .send(PlaybackCommand::TogglePause);
        }
        "preview-mute" => {
            let binding = st.borrow();
            let mut ctrl = binding.subtitle_player.borrow_mut();
            let muted = ctrl.engine.snapshot().muted;
            let _ = ctrl.send(PlaybackCommand::SetMuted(!muted));
        }
        _ => {}
    }
}

fn wire_editor_and_timeline(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    sub: &Rc<RefCell<SubtitleUiState>>,
) {
    let weak = ui.as_weak();
    let sref = Rc::clone(sub);
    ui.on_subtitle_cue_text_changed(move |raw_idx, text| {
        if let (Some(win), Ok(idx)) = (weak.upgrade(), usize::try_from(raw_idx)) {
            subtitle_timeline::handle_cue_text_edit(&win, &sref, idx, text.to_string());
        }
    });

    let weak = ui.as_weak();
    let sref = Rc::clone(sub);
    ui.on_subtitle_cue_time_changed(move |raw_idx, start_s, end_s| {
        if let (Some(win), Ok(idx)) = (weak.upgrade(), usize::try_from(raw_idx)) {
            subtitle_timeline::handle_cue_time_edit(
                &win,
                &sref,
                idx,
                start_s.as_str(),
                end_s.as_str(),
            );
        }
    });

    let weak = ui.as_weak();
    let sref = Rc::clone(sub);
    ui.on_subtitle_cue_timeline_op(move |raw_idx, op, delta_px| {
        if let (Some(win), Ok(idx)) = (weak.upgrade(), usize::try_from(raw_idx)) {
            subtitle_timeline::handle_timeline_op(&win, &sref, idx, op.as_str(), delta_px);
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(sub);
    ui.on_subtitle_seek_requested(move |ratio| {
        if let Some(win) = weak.upgrade() {
            handle_seek_requested(&win, &st, &sref, ratio);
        }
    });

    let st = Rc::clone(state);
    ui.on_subtitle_volume_changed(move |vol| {
        let v = u8::try_from(vol.clamp(0, 100)).unwrap_or(80);
        let _ = st
            .borrow()
            .subtitle_player
            .borrow_mut()
            .send(PlaybackCommand::SetVolume(v));
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let sref = Rc::clone(sub);
    ui.on_subtitle_cue_action(move |act, raw_idx| {
        let (Some(win), Ok(idx)) = (weak.upgrade(), usize::try_from(raw_idx)) else {
            return;
        };
        match act.as_str() {
            "select" | "seek" => select_or_seek_cue(&win, &st, &sref, idx, raw_idx),
            "split" => subtitle_timeline::split_at_playhead(&win, &st, &sref, idx),
            "merge" => subtitle_timeline::merge_or_remove(&win, &sref, idx, true),
            "remove" => subtitle_timeline::merge_or_remove(&win, &sref, idx, false),
            _ => {}
        }
    });
}

fn handle_seek_requested(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    ratio: f32,
) {
    let clamped = ratio.clamp(0.0, 1.0);
    let (target_ms, target_secs, pps, cue_hit) = {
        let mut s = sref.borrow_mut();
        let total_ms = effective_timeline_duration_ms(s.media_duration_ms, &s.cues);
        let target_ms = ((total_ms as f64) * f64::from(clamped)).round() as u64;
        s.last_manual_seek = Some((Instant::now(), target_ms));
        let pps = subtitle_timeline::compute_px_per_sec(win, &s, total_ms);
        let hit = s
            .cues
            .iter()
            .enumerate()
            .find(|(_, c)| target_ms >= c.start_ms && target_ms <= c.end_ms)
            .map(|(i, c)| (i32::try_from(i).unwrap_or(-1), c.text.clone()));
        (target_ms, target_ms as f64 / 1000.0, pps, hit)
    };
    let mut d = win.get_auto_subtitle();
    d.preview_progress = clamped;
    d.playhead_px = ms_to_px(target_ms, pps);
    d.preview_current_time = format_time_hms(target_secs).into();
    if let Some((idx, text)) = cue_hit {
        d.selected_cue_index = idx;
        d.active_cue_text = text.into();
    }
    win.set_auto_subtitle(d);
    let _ = st
        .borrow()
        .subtitle_player
        .borrow_mut()
        .send(PlaybackCommand::SeekAbsolute(target_secs));
}

fn select_or_seek_cue(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    idx: usize,
    raw_idx: i32,
) {
    let text = sref
        .borrow()
        .cues
        .get(idx)
        .map(|c| (c.start_ms, c.text.clone()));
    if let Some((start_ms, cue_text)) = text {
        let mut d = win.get_auto_subtitle();
        d.selected_cue_index = raw_idx;
        d.active_cue_text = cue_text.into();
        win.set_auto_subtitle(d);
        let _ = st
            .borrow()
            .subtitle_player
            .borrow_mut()
            .send(PlaybackCommand::SeekAbsolute((start_ms as f64) / 1000.0));
    }
}

pub(super) fn resync_language(win: &MainWindow) {
    let mut d = win.get_auto_subtitle();
    d.style_label = TranslationStyle::from_label(d.style_label.as_str())
        .label_localized()
        .into();
    d.speed_label = if matches!(d.speed_label.as_str(), "Akurat" | "Accurate") {
        crate::domain::i18n::tr("Akurat", "Accurate")
    } else {
        crate::domain::i18n::tr("Cepat (VAD)", "Fast (VAD)")
    }
    .into();
    d.backend_label = match d.backend_label.as_str() {
        "GPU saja" | "GPU only" => crate::domain::i18n::tr("GPU saja", "GPU only"),
        "CPU" => "CPU",
        _ => crate::domain::i18n::tr("Otomatis", "Auto"),
    }
    .into();
    win.set_auto_subtitle(d);
}
