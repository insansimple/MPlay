//! State UI Auto Subtitle serta operasi buka & simpan berkas subtitle atomik (Plan 18.a).

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Instant,
};

use slint::{SharedString, VecModel};

use crate::{
    domain::subtitle::{
        SubtitleCue, SubtitleFormat,
        format::{parse, serialize},
        model_catalog::{TRANSLATOR_MODEL_ID, all_models, catalog, recommend_model},
        timeline::UndoStack,
        waveform::WaveformPeaks,
    },
    ui::{CueRow, MainWindow, ModelItemRow, StatusTone, TickMark},
};

use super::{
    AppState, shell, subtitle_dialogs, subtitle_gen, subtitle_models, subtitle_preview,
    subtitle_service, subtitle_timeline,
};

pub struct SubtitleUiState {
    pub cues: Vec<SubtitleCue>,
    pub cues_model: Rc<VecModel<CueRow>>,
    pub ticks_model: Rc<VecModel<TickMark>>,
    pub audio_tracks_model: Rc<VecModel<SharedString>>,
    pub audio_track_indices: Vec<Option<u32>>,
    pub selected_audio_track: Option<u32>,
    pub models_model: Rc<VecModel<ModelItemRow>>,
    pub model_opts_model: Rc<VecModel<SharedString>>,
    pub subtitle_path: Option<PathBuf>,
    pub input_media_path: Option<PathBuf>,
    pub output_format: SubtitleFormat,
    pub media_duration_ms: u64,
    pub zoom_multiplier: f32,
    pub undo_stack: UndoStack,
    pub waveform_cache: Option<WaveformPeaks>,
    pub last_waveform_dark: Option<bool>,
    pub dirty: bool,
    pub model_cancel: Arc<AtomicBool>,
    pub pending_model_updates: Arc<Mutex<Vec<subtitle_models::ModelUpdate>>>,
    pub gen_cancel: Arc<AtomicBool>,
    pub pending_gen_updates: Arc<Mutex<Vec<subtitle_gen::GenUpdate>>>,
    pub preview_cancel: Arc<AtomicBool>,
    pub pending_preview_updates: Arc<Mutex<Vec<subtitle_preview::PreviewUpdate>>>,
    pub last_manual_seek: Option<(Instant, u64)>,
}

impl Default for SubtitleUiState {
    fn default() -> Self {
        let rec = recommend_model(4_096, false);
        let opts: Vec<SharedString> = catalog()
            .iter()
            .map(|m| {
                let installed = PathBuf::from(subtitle_models::MODELS_DIR_NAME)
                    .join(m.file_name)
                    .is_file();
                SharedString::from(subtitle_models::format_model_option(m.id, installed))
            })
            .collect();
        let rows: Vec<ModelItemRow> = all_models()
            .into_iter()
            .map(|m| {
                let installed = PathBuf::from(subtitle_models::MODELS_DIR_NAME)
                    .join(m.file_name)
                    .is_file();
                ModelItemRow {
                    id: m.id.into(),
                    name: m.display_name.into(),
                    size_text: format!("{} MB", m.approx_size_mb).into(),
                    status_label: if installed {
                        "Terpasang"
                    } else {
                        "Belum tersedia"
                    }
                    .into(),
                    status_tone: if installed {
                        StatusTone::Ok
                    } else {
                        StatusTone::Neutral
                    },
                    installed,
                    downloading: false,
                    recommended: m.id == rec.id || m.id == TRANSLATOR_MODEL_ID,
                }
            })
            .collect();
        Self {
            cues: Vec::new(),
            cues_model: Rc::new(VecModel::default()),
            ticks_model: Rc::new(VecModel::default()),
            audio_tracks_model: Rc::new(VecModel::default()),
            audio_track_indices: Vec::new(),
            selected_audio_track: None,
            models_model: Rc::new(VecModel::from(rows)),
            model_opts_model: Rc::new(VecModel::from(opts)),
            subtitle_path: None,
            input_media_path: None,
            output_format: SubtitleFormat::Srt,
            media_duration_ms: 0,
            zoom_multiplier: 1.0,
            undo_stack: UndoStack::default(),
            waveform_cache: None,
            last_waveform_dark: None,
            dirty: false,
            model_cancel: Arc::new(AtomicBool::new(false)),
            pending_model_updates: Arc::new(Mutex::new(Vec::new())),
            gen_cancel: Arc::new(AtomicBool::new(false)),
            pending_gen_updates: Arc::new(Mutex::new(Vec::new())),
            preview_cancel: Arc::new(AtomicBool::new(false)),
            pending_preview_updates: Arc::new(Mutex::new(Vec::new())),
            last_manual_seek: None,
        }
    }
}

pub fn open_subtitle_file(ui: &MainWindow, sub: &Rc<RefCell<SubtitleUiState>>, path: &Path) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt")
        .to_ascii_lowercase();
    let fmt = match ext.as_str() {
        "vtt" => SubtitleFormat::Vtt,
        "ass" | "ssa" => SubtitleFormat::Ass,
        _ => SubtitleFormat::Srt,
    };
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(err) => {
            show_error(ui, &err.to_string());
            return;
        }
    };
    let parsed = match parse(&text, fmt) {
        Ok(c) => c,
        Err(err) => {
            show_error(ui, &err.to_string());
            return;
        }
    };
    {
        let mut s = sub.borrow_mut();
        s.output_format = fmt;
        s.subtitle_path = Some(path.to_path_buf());
        s.cues = parsed;
        s.undo_stack.clear();
        s.dirty = false;
    }
    subtitle_timeline::sync_timeline_view(ui, sub);
    let mut d = ui.get_auto_subtitle();
    if d.input_name.is_empty() {
        d.input_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .into();
    }
    d.view_state = crate::ui::VideoViewState::Active;
    d.error_detail = "".into();
    d.dirty = false;
    ui.set_auto_subtitle(d);
}

pub fn save_current_subtitle(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
) {
    let (has_cues, suggested, default_dir, fmt) = {
        let s = sref.borrow();
        let suggested = subtitle_dialogs::build_suggested_save_name(
            s.subtitle_path.as_deref(),
            s.input_media_path.as_deref(),
            s.output_format,
        );
        let dir = s
            .subtitle_path
            .as_deref()
            .or(s.input_media_path.as_deref())
            .and_then(|p| p.parent())
            .map(Path::to_path_buf);
        (!s.cues.is_empty(), suggested, dir, s.output_format)
    };
    if !has_cues {
        shell::set_status(
            win,
            "Belum ada segmen subtitle untuk disimpan",
            StatusTone::Warn,
        );
        return;
    }
    subtitle_dialogs::pick_save_subtitle_async(st, suggested, default_dir, fmt);
}

pub fn save_subtitle_to_path(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, path: &Path) {
    let (fmt, text) = {
        let s = sref.borrow();
        let fmt = subtitle_dialogs::infer_save_format(path, s.output_format);
        (fmt, serialize(&s.cues, fmt))
    };
    match subtitle_service::write_subtitle_atomic(path, text.as_bytes()) {
        Ok(()) => {
            {
                let mut s = sref.borrow_mut();
                s.subtitle_path = Some(path.to_path_buf());
                s.output_format = fmt;
                s.dirty = false;
            }
            let mut d = win.get_auto_subtitle();
            d.dirty = false;
            win.set_auto_subtitle(d);
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("subtitle");
            shell::set_status(win, &format!("Subtitle disimpan: {name}"), StatusTone::Ok);
        }
        Err(err) => show_error(win, &err),
    }
}

pub fn show_error(win: &MainWindow, msg: &str) {
    let mut d = win.get_auto_subtitle();
    d.error_detail = msg.into();
    d.view_state = crate::ui::VideoViewState::Failed;
    win.set_auto_subtitle(d);
    shell::set_status(win, msg, StatusTone::Error);
}
