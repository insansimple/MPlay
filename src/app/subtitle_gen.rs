//! Eksekusi background & pembatalan pipeline Auto Subtitle offline (Plan 18).

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
};

use crate::{
    domain::{
        convert::JobStatus,
        subtitle::{
            ComputeBackend, DecodingMode, SubtitleCue, SubtitleFormat, SubtitleTask,
            TranslationStyle,
            model_catalog::find_model,
            planner::{apply_segment_override, parse_segment_secs},
        },
    },
    infra::{
        llama_translate::{locate_llama_server, locate_translator_model},
        storage::subtitle_repo::NewSubtitleJob,
        whisper::WhisperEngine,
    },
    ui::{MainWindow, StatusTone, VideoViewState},
};

use super::{
    AppState, shell,
    subtitle_models::{MODELS_DIR_NAME, parse_model_id},
    subtitle_service,
    subtitle_view::SubtitleUiState,
};

#[derive(Debug, Clone)]
pub enum GenUpdate {
    Progress {
        progress: f32,
        stage: String,
    },
    PartialCues {
        cues: Vec<SubtitleCue>,
    },
    Done {
        job_id: Arc<Mutex<Option<i64>>>,
        output_path: PathBuf,
        cues: Vec<SubtitleCue>,
        format: SubtitleFormat,
    },
    Failed {
        job_id: Arc<Mutex<Option<i64>>>,
        error: String,
    },
}

pub fn start_generation(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let Some(input_path) = sref.borrow().input_media_path.clone() else {
        if !sref.borrow().cues.is_empty() {
            super::subtitle_translate::start_existing_translation(win, st, sref);
            return;
        }
        shell::set_status(
            win,
            "Pilih video atau audio di panel Auto Subtitle terlebih dahulu",
            StatusTone::Warn,
        );
        return;
    };

    let d = win.get_auto_subtitle();
    let Some((model_id, spec, model_path)) = ensure_whisper_model_ready(win, &d) else {
        return;
    };

    let (language, task, translation_style, req_backend, decoding_mode) =
        parse_generation_config(&d);
    let Some(translator_model_path) =
        ensure_translator_ready(win, st, &d, task, language.as_deref())
    else {
        return;
    };

    let user_threads = st.borrow().settings.worker_threads;
    let segment_secs = parse_segment_secs(d.segment_secs_text.as_str());
    let mut engine = WhisperEngine::new();
    let plan = apply_segment_override(
        engine.resolve_execution_plan(req_backend, user_threads, u64::from(spec.approx_size_mb), 0),
        Some(segment_secs),
    );
    let warning = engine.last_fallback_warning().unwrap_or("").to_string();

    let format = sref.borrow().output_format;
    let output_path = input_path.with_extension(format.extension());
    let cancel = Arc::clone(&sref.borrow().gen_cancel);
    cancel.store(false, Ordering::SeqCst);
    {
        let mut s = sref.borrow_mut();
        s.cues.clear();
        s.undo_stack.clear();
        s.dirty = false;
    }
    super::subtitle_timeline::sync_timeline_view(win, sref);
    let updates: Arc<Mutex<Vec<GenUpdate>>> = Arc::clone(&sref.borrow().pending_gen_updates);

    let mut nd = win.get_auto_subtitle();
    nd.running = true;
    nd.progress = 0.02;
    nd.stage_text = format!("Menyiapkan: {}...", plan.device_summary).into();
    nd.hardware_summary = plan.device_summary.clone().into();
    nd.warning_text = warning.into();
    nd.error_detail = "".into();
    nd.active_cue_text = "".into();
    nd.selected_cue_index = -1;
    nd.view_state = VideoViewState::Loading;
    win.set_auto_subtitle(nd);
    shell::set_status(win, "Membuat subtitle offline...", StatusTone::Info);

    let lang_s = language.clone().unwrap_or_else(|| "auto".into());
    let job_id = record_job_start(st, &input_path, &output_path, &model_id, &lang_s, task);

    let audio_track_index = sref.borrow().selected_audio_track;
    let req = subtitle_service::SubtitlePipelineRequest {
        input_path,
        output_path: output_path.clone(),
        model_id,
        model_path,
        language,
        task,
        translation_style,
        translator_model_path,
        format,
        audio_track_index,
        backend: req_backend,
        decoding_mode,
        user_threads,
        segment_secs: Some(segment_secs),
        execution_plan: None,
        cancel,
    };
    spawn_pipeline_thread(req, engine, output_path, format, updates, job_id);
}

fn ensure_whisper_model_ready(
    win: &MainWindow,
    d: &crate::ui::AutoSubtitleData,
) -> Option<(
    String,
    &'static crate::domain::subtitle::model_catalog::WhisperModelSpec,
    PathBuf,
)> {
    let model_id = parse_model_id(d.model_label.as_str()).to_string();
    let Some(spec) = find_model(&model_id) else {
        shell::set_status(
            win,
            &format!("Model tidak dikenal: {model_id}"),
            StatusTone::Error,
        );
        return None;
    };
    let model_path = PathBuf::from(MODELS_DIR_NAME).join(spec.file_name);
    if !model_path.is_file() {
        let mut nd = d.clone();
        nd.model_dialog_open = true;
        win.set_auto_subtitle(nd);
        shell::set_status(
            win,
            &format!("Model {model_id} belum terpasang. Unduh terlebih dahulu."),
            StatusTone::Warn,
        );
        return None;
    }
    Some((model_id, spec, model_path))
}

pub(super) fn ensure_translator_ready(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    d: &crate::ui::AutoSubtitleData,
    task: SubtitleTask,
    language: Option<&str>,
) -> Option<Option<PathBuf>> {
    if task != SubtitleTask::TranslateToIndonesian || language == Some("id") {
        return Some(None);
    }
    if locate_llama_server().is_none() {
        super::engine_setup_view::open_dialog(win, st);
        shell::set_status(
            win,
            "Engine Terjemahan (llama-server) belum terpasang. Unduh terlebih dahulu.",
            StatusTone::Warn,
        );
        return None;
    }
    let Some(gguf) = locate_translator_model(&PathBuf::from(MODELS_DIR_NAME)) else {
        let mut nd = d.clone();
        nd.model_dialog_open = true;
        win.set_auto_subtitle(nd);
        shell::set_status(
            win,
            "Model terjemahan (.gguf) belum terpasang. Unduh di Kelola model terlebih dahulu.",
            StatusTone::Warn,
        );
        return None;
    };
    Some(Some(gguf))
}

pub(super) fn record_job_start(
    st: &Rc<RefCell<AppState>>,
    input_path: &std::path::Path,
    output_path: &std::path::Path,
    model_id: &str,
    language: &str,
    task: SubtitleTask,
) -> Arc<Mutex<Option<i64>>> {
    let job_id: Arc<Mutex<Option<i64>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&job_id);
    let in_s = input_path.to_string_lossy().into_owned();
    let out_s = output_path.to_string_lossy().into_owned();
    let mid_s = model_id.to_string();
    let lang_s = language.to_string();
    let _ = st.borrow().storage.submit(Box::new(move |db| {
        if let Ok(jid) = db.insert_subtitle_job(&NewSubtitleJob {
            input_path: &in_s,
            output_path: &out_s,
            model_id: &mid_s,
            language: &lang_s,
            task,
        }) && let Ok(mut g) = slot.lock()
        {
            *g = Some(jid);
        }
    }));
    job_id
}

pub(super) fn parse_generation_config(
    d: &crate::ui::AutoSubtitleData,
) -> (
    Option<String>,
    SubtitleTask,
    TranslationStyle,
    ComputeBackend,
    DecodingMode,
) {
    let language = match d.language_label.as_str() {
        "Indonesia" => Some("id".to_string()),
        "Inggris" => Some("en".to_string()),
        "Jepang" => Some("ja".to_string()),
        "Korea" => Some("ko".to_string()),
        _ => None,
    };
    let task = match d.task_label.as_str() {
        "Terjemahkan ke EN" => SubtitleTask::TranslateToEnglish,
        "Terjemahkan ke ID" => SubtitleTask::TranslateToIndonesian,
        _ => SubtitleTask::Transcribe,
    };
    let style = TranslationStyle::from_label(d.style_label.as_str());
    let backend = match d.backend_label.as_str() {
        "GPU saja" => ComputeBackend::Gpu,
        "CPU" => ComputeBackend::Cpu { threads: 0 },
        _ => ComputeBackend::Auto,
    };
    let decoding_mode = if d.speed_label.as_str() == "Akurat" {
        DecodingMode::Accurate
    } else {
        DecodingMode::Fast
    };
    (language, task, style, backend, decoding_mode)
}

fn spawn_pipeline_thread(
    req: subtitle_service::SubtitlePipelineRequest,
    engine: WhisperEngine,
    output_path: PathBuf,
    format: SubtitleFormat,
    updates: Arc<Mutex<Vec<GenUpdate>>>,
    job_id: Arc<Mutex<Option<i64>>>,
) {
    thread::spawn(move || {
        let mut last_pct = -1i32;
        let mut last_stage = String::new();
        let res = subtitle_service::run_subtitle_pipeline_streaming(
            &req,
            &engine,
            None,
            |p, stage| {
                let pct = (p * 100.0).round() as i32;
                if (pct != last_pct || stage != last_stage)
                    && let Ok(mut g) = updates.lock()
                {
                    last_pct = pct;
                    last_stage.clear();
                    last_stage.push_str(stage);
                    g.push(GenUpdate::Progress {
                        progress: p,
                        stage: stage.to_string(),
                    });
                }
            },
            |partial| {
                if let Ok(mut g) = updates.lock() {
                    g.push(GenUpdate::PartialCues {
                        cues: partial.to_vec(),
                    });
                }
            },
        );
        let final_update = match res {
            Ok(cues) => GenUpdate::Done {
                job_id,
                output_path,
                cues,
                format,
            },
            Err(error) => GenUpdate::Failed { job_id, error },
        };
        if let Ok(mut g) = updates.lock() {
            g.push(final_update);
        }
    });
}

pub fn cancel_generation(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>) {
    sref.borrow().gen_cancel.store(true, Ordering::SeqCst);
    shell::set_status(win, "Membatalkan proses subtitle...", StatusTone::Info);
}

pub fn drain_gen_updates(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let updates: Vec<GenUpdate> = sref
        .borrow()
        .pending_gen_updates
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    for u in updates {
        apply_gen_update(win, st, sref, u);
    }
    super::subtitle_preview::drain_and_sync_preview(win, st, sref);
}

fn apply_gen_update(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    u: GenUpdate,
) {
    match u {
        GenUpdate::Progress { progress, stage } => {
            let mut d = win.get_auto_subtitle();
            d.running = true;
            d.progress = progress.clamp(0.0, 1.0);
            d.stage_text = stage.into();
            win.set_auto_subtitle(d);
        }
        GenUpdate::PartialCues { cues } => apply_partial_cues(win, sref, cues),
        GenUpdate::Done {
            job_id,
            output_path,
            cues,
            format,
        } => apply_done(win, st, sref, &job_id, output_path, cues, format),
        GenUpdate::Failed { job_id, error } => apply_failed(win, st, sref, &job_id, error),
    }
}

fn apply_partial_cues(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    cues: Vec<SubtitleCue>,
) {
    let count = cues.len();
    {
        let mut s = sref.borrow_mut();
        s.cues = cues;
    }
    super::subtitle_timeline::sync_timeline_view(win, sref);
    let mut d = win.get_auto_subtitle();
    d.view_state = VideoViewState::Active;
    win.set_auto_subtitle(d);
    if count > 0 {
        shell::set_status(
            win,
            &format!("Pratinjau subtitle live: {count} segmen tersedia"),
            StatusTone::Info,
        );
    }
}

fn apply_done(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    job_id: &Arc<Mutex<Option<i64>>>,
    output_path: PathBuf,
    cues: Vec<SubtitleCue>,
    format: SubtitleFormat,
) {
    update_job_db(st, job_id, JobStatus::Completed, 1.0, None);
    let name = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("subtitle")
        .to_string();
    let count = cues.len();
    {
        let mut s = sref.borrow_mut();
        s.output_format = format;
        s.subtitle_path = Some(output_path);
        s.cues = cues;
        s.undo_stack.clear();
        s.dirty = false;
    }
    super::subtitle_timeline::sync_timeline_view(win, sref);
    let mut d = win.get_auto_subtitle();
    d.running = false;
    d.progress = 1.0;
    d.stage_text = "Selesai".into();
    d.error_detail = "".into();
    d.view_state = VideoViewState::Active;
    win.set_auto_subtitle(d);
    shell::set_status(
        win,
        &format!("Subtitle selesai ({count} segmen): {name}"),
        StatusTone::Ok,
    );
}

fn apply_failed(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    job_id: &Arc<Mutex<Option<i64>>>,
    error: String,
) {
    let canceled = error.to_ascii_lowercase().contains("batal");
    let status = if canceled {
        JobStatus::Canceled
    } else {
        JobStatus::Failed
    };
    let err_copy = error.clone();
    update_job_db(st, job_id, status, 0.0, Some(err_copy));
    let kept_count = sref.borrow().cues.len();
    let mut d = win.get_auto_subtitle();
    d.running = false;
    if canceled && kept_count > 0 {
        d.error_detail = "".into();
        d.view_state = VideoViewState::Active;
        win.set_auto_subtitle(d);
        shell::set_status(
            win,
            &format!("Transkripsi dihentikan ({kept_count} segmen tetap di pratinjau)"),
            StatusTone::Warn,
        );
        return;
    }
    d.error_detail = error.clone().into();
    d.view_state = VideoViewState::Failed;
    win.set_auto_subtitle(d);
    shell::set_status(win, &error, StatusTone::Error);
}

fn update_job_db(
    st: &Rc<RefCell<AppState>>,
    job_id: &Arc<Mutex<Option<i64>>>,
    status: JobStatus,
    progress: f64,
    error_log: Option<String>,
) {
    let slot = Arc::clone(job_id);
    let _ = st.borrow().storage.submit(Box::new(move |db| {
        if let Some(jid) = slot.lock().ok().and_then(|g| *g) {
            let _ = db.update_subtitle_job_state(jid, status, progress, error_log.as_deref());
        }
    }));
}
