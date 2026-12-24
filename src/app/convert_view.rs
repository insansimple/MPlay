//! Kontroler layar Media Converter (Plan 15): preset bawaan/kustom, antrian SQLite persisten,
//! kontrol toolbar/baris/opsi lanjutan, dan koordinasi worker background.

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{
    domain::{
        convert::{
            ConflictPolicy, ConvertMode, HwEncoder, JobStatus, SubtitleHandling,
            preset::{ConvertPreset, builtin_presets},
        },
        media_kind::{MediaKind, classify_path},
    },
    ui::{ConvertJobRow, MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, convert_jobs, convert_queue::ConvertQueueWorker, input, shell};

#[derive(Debug, Clone)]
pub struct JobEntry {
    pub id: i64,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub part_path: PathBuf,
    pub preset_name: String,
    pub args: Vec<String>,
    pub duration_secs: f64,
    pub detail_text: String,
    pub status: JobStatus,
    pub progress: f64,
    pub speed_text: String,
    pub eta_text: String,
    pub error_log: Option<String>,
}

type ProbeSlot = Arc<Mutex<Vec<(i64, String, f64)>>>;

pub struct ConvertUiState {
    pub jobs: Vec<JobEntry>,
    pub next_job_id: i64,
    pub presets: Vec<ConvertPreset>,
    pub active_preset_idx: usize,
    pub conflict: ConflictPolicy,
    pub hw_encoder: HwEncoder,
    pub subtitle_mode: SubtitleHandling,
    pub output_dir: Option<PathBuf>,
    pub ffmpeg_ready: bool,
    pub ffprobe_path: Option<PathBuf>,
    pub jobs_model: Rc<VecModel<ConvertJobRow>>,
    pub presets_model: Rc<VecModel<SharedString>>,
    pub worker: ConvertQueueWorker,
    pub pending_probes: ProbeSlot,
}

impl Default for ConvertUiState {
    fn default() -> Self {
        let presets = builtin_presets();
        let names: Vec<SharedString> = presets
            .iter()
            .map(|p| SharedString::from(p.name.as_str()))
            .collect();
        let (ready, ffprobe_path, _) = convert_jobs::detect_ffmpeg_summary();
        Self {
            jobs: Vec::new(),
            next_job_id: 1,
            presets,
            active_preset_idx: 0,
            conflict: ConflictPolicy::AutoSuffix,
            hw_encoder: HwEncoder::None,
            subtitle_mode: SubtitleHandling::None,
            output_dir: None,
            ffmpeg_ready: ready,
            ffprobe_path,
            jobs_model: Rc::new(VecModel::default()),
            presets_model: Rc::new(VecModel::from(names)),
            worker: ConvertQueueWorker::default(),
            pending_probes: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

pub fn wire_convert_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    conv: &Rc<RefCell<ConvertUiState>>,
) {
    let (ready, _, info) = convert_jobs::detect_ffmpeg_summary();
    {
        let mut c = conv.borrow_mut();
        c.ffmpeg_ready = ready;
        ui.set_convert_jobs(ModelRc::from(Rc::clone(&c.jobs_model)));
        ui.set_convert_presets(ModelRc::from(Rc::clone(&c.presets_model)));
        let mut d = ui.get_converter();
        d.ffmpeg_ready = ready;
        d.ffmpeg_info = info.into();
        d.active_preset = c
            .presets
            .first()
            .map(|p| p.name.as_str())
            .unwrap_or("MP4 (H.264 + AAC)")
            .into();
        d.conflict_label = "Tambah akhiran".into();
        d.advanced.conflict_label = "Tambah akhiran".into();
        d.advanced.mode_label = "Transcode".into();
        d.advanced.encoder_label = "Software (CPU)".into();
        d.advanced.scale_label = "Asli".into();
        d.advanced.subtitle_label = "Tidak ada".into();
        d.view_state = VideoViewState::Empty;
        d.count_text = "0 pekerjaan".into();
        ui.set_converter(d);
    }

    wire_toolbar_callbacks(ui, state, conv);
    wire_row_callbacks(ui, state, conv);
    wire_advanced_callbacks(ui, conv);
}

pub fn enqueue_paths(ui: &MainWindow, state: &Rc<RefCell<AppState>>, paths: Vec<PathBuf>) {
    let conv = Rc::clone(&state.borrow().convert_ui);
    let mut added = 0usize;
    for input_path in paths {
        if !input_path.is_file() || classify_path(&input_path) == MediaKind::Unsupported {
            continue;
        }
        if convert_jobs::enqueue_one(&state.borrow().storage, &conv, input_path) {
            added += 1;
        }
    }
    if added > 0 {
        convert_jobs::sync_ui_summary(ui, &conv);
        shell::set_status(
            ui,
            &format!("{added} berkas ditambahkan ke antrian konversi"),
            StatusTone::Info,
        );
    }
}

pub fn enqueue_folder(ui: &MainWindow, state: &Rc<RefCell<AppState>>, folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && classify_path(p) != MediaKind::Unsupported)
        .collect();
    enqueue_paths(ui, state, files);
}

pub fn set_output_dir(ui: &MainWindow, state: &Rc<RefCell<AppState>>, dir: PathBuf) {
    let conv = Rc::clone(&state.borrow().convert_ui);
    conv.borrow_mut().output_dir = Some(dir.clone());
    let mut d = ui.get_converter();
    let txt = dir.to_string_lossy().into_owned();
    d.output_dir_text = txt.clone().into();
    d.advanced.output_dir_text = txt.into();
    ui.set_converter(d);
    shell::set_status(
        ui,
        &format!("Folder hasil: {}", dir.display()),
        StatusTone::Info,
    );
}

pub fn drain_convert_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let conv = Rc::clone(&state.borrow().convert_ui);
    let (updates, probes) = {
        let mut c = conv.borrow_mut();
        let u = c.worker.drain_updates();
        let p = c
            .pending_probes
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        (u, p)
    };
    if !probes.is_empty() {
        let mut c = conv.borrow_mut();
        for (id, detail, dur) in probes {
            if let Some(pos) = c.jobs.iter().position(|j| j.id == id) {
                c.jobs[pos].detail_text = detail;
                c.jobs[pos].duration_secs = dur;
                let row = convert_jobs::to_job_row(&c.jobs[pos], &c.presets);
                c.jobs_model.set_row_data(pos, row);
            }
        }
    }
    if !updates.is_empty() {
        for u in updates {
            convert_jobs::apply_job_update(&state.borrow().storage, &conv, u);
        }
        convert_jobs::maybe_start_next(ui, &conv);
        convert_jobs::sync_ui_summary(ui, &conv);
    }
}

fn wire_toolbar_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    conv: &Rc<RefCell<ConvertUiState>>,
) {
    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let cref = Rc::clone(conv);
    ui.on_convert_action(move |act| {
        if let Some(win) = weak.upgrade() {
            handle_toolbar_action(&win, &st, &cref, act.as_str());
        }
    });

    let cref = Rc::clone(conv);
    let weak = ui.as_weak();
    ui.on_convert_preset_selected(move |name| {
        let mut c = cref.borrow_mut();
        if let Some(idx) = c.presets.iter().position(|p| p.name == name.as_str()) {
            c.active_preset_idx = idx;
            let mode = c.presets[idx].params.mode;
            if let Some(win) = weak.upgrade() {
                let mut d = win.get_converter();
                d.active_preset = name;
                d.advanced.mode_label = if mode == ConvertMode::Remux {
                    "Remux"
                } else {
                    "Transcode"
                }
                .into();
                win.set_converter(d);
            }
        }
    });

    let cref = Rc::clone(conv);
    let weak = ui.as_weak();
    ui.on_convert_conflict_selected(move |label| {
        cref.borrow_mut().conflict = match label.as_str() {
            "Lewati" => ConflictPolicy::Skip,
            "Timpa" => ConflictPolicy::Overwrite,
            _ => ConflictPolicy::AutoSuffix,
        };
        if let Some(win) = weak.upgrade() {
            let mut d = win.get_converter();
            d.conflict_label = label;
            win.set_converter(d);
        }
    });
}

fn handle_toolbar_action(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    cref: &Rc<RefCell<ConvertUiState>>,
    act: &str,
) {
    match act {
        "add-files" => input::pick_convert_files_async(st),
        "add-folder" => input::pick_convert_folder_async(st),
        "pick-output-dir" => input::pick_output_dir_async(st),
        "toggle-advanced" => {
            let mut d = win.get_converter();
            d.advanced_open = !d.advanced_open;
            win.set_converter(d);
        }
        "close-log" => {
            let mut d = win.get_converter();
            d.log_open = false;
            win.set_converter(d);
        }
        "clear-done" => {
            let mut c = cref.borrow_mut();
            c.jobs.retain(|j| {
                !matches!(
                    j.status,
                    JobStatus::Completed | JobStatus::Canceled | JobStatus::Failed
                )
            });
            let rows: Vec<ConvertJobRow> = c
                .jobs
                .iter()
                .map(|j| convert_jobs::to_job_row(j, &c.presets))
                .collect();
            c.jobs_model.set_vec(rows);
            drop(c);
            convert_jobs::sync_ui_summary(win, cref);
        }
        "start-queue" => {
            cref.borrow_mut().worker.set_paused(false);
            convert_jobs::maybe_start_next(win, cref);
            convert_jobs::sync_ui_summary(win, cref);
        }
        "pause-queue" => {
            cref.borrow_mut().worker.set_paused(true);
            convert_jobs::sync_ui_summary(win, cref);
        }
        "retry-init" => {
            let (ready, probe, info) = convert_jobs::detect_ffmpeg_summary();
            let mut c = cref.borrow_mut();
            c.ffmpeg_ready = ready;
            c.ffprobe_path = probe;
            let mut d = win.get_converter();
            d.ffmpeg_ready = ready;
            d.ffmpeg_info = info.into();
            win.set_converter(d);
        }
        _ => {}
    }
}

fn wire_row_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    conv: &Rc<RefCell<ConvertUiState>>,
) {
    let weak = ui.as_weak();
    let cref = Rc::clone(conv);
    let st = Rc::clone(state);
    ui.on_convert_row_action(move |act, raw_id| {
        if let Some(win) = weak.upgrade() {
            handle_row_action(&win, &st, &cref, act.as_str(), i64::from(raw_id));
        }
    });

    let cref = Rc::clone(conv);
    ui.on_convert_row_preset_selected(move |raw_id, preset_name| {
        let id = i64::from(raw_id);
        let mut c = cref.borrow_mut();
        let Some(preset) = c
            .presets
            .iter()
            .find(|p| p.name == preset_name.as_str())
            .cloned()
        else {
            return;
        };
        let conflict = c.conflict;
        let hw = c.hw_encoder;
        let sub = c.subtitle_mode.clone();
        let out_dir = c.output_dir.clone();
        if let Some(pos) = c.jobs.iter().position(|j| j.id == id)
            && convert_jobs::rebuild_job_args(
                &mut c.jobs[pos],
                &preset,
                conflict,
                hw,
                sub,
                out_dir.as_deref(),
            )
        {
            let row = convert_jobs::to_job_row(&c.jobs[pos], &c.presets);
            c.jobs_model.set_row_data(pos, row);
        }
    });
}

fn handle_row_action(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    cref: &Rc<RefCell<ConvertUiState>>,
    act: &str,
    id: i64,
) {
    match act {
        "start" => convert_jobs::start_specific_job(win, cref, id),
        "open-folder" => {
            let path = cref
                .borrow()
                .jobs
                .iter()
                .find(|j| j.id == id)
                .map(|j| j.output_path.clone());
            if let Some(p) = path {
                convert_jobs::reveal_output_file(&p);
            }
        }
        "cancel" => {
            let mut c = cref.borrow_mut();
            if let Some(pos) = c.jobs.iter().position(|j| j.id == id) {
                if c.jobs[pos].status == JobStatus::Running {
                    c.worker.cancel_active();
                }
                c.jobs[pos].status = JobStatus::Canceled;
                let row = convert_jobs::to_job_row(&c.jobs[pos], &c.presets);
                c.jobs_model.set_row_data(pos, row);
            }
        }
        "retry" => {
            let mut c = cref.borrow_mut();
            if let Some(pos) = c.jobs.iter().position(|j| j.id == id) {
                c.jobs[pos].status = JobStatus::Queued;
                c.jobs[pos].progress = 0.0;
                c.jobs[pos].error_log = None;
                let row = convert_jobs::to_job_row(&c.jobs[pos], &c.presets);
                c.jobs_model.set_row_data(pos, row);
            }
            drop(c);
            convert_jobs::maybe_start_next(win, cref);
        }
        "remove" => {
            let mut c = cref.borrow_mut();
            if let Some(pos) = c.jobs.iter().position(|j| j.id == id) {
                if c.jobs[pos].status == JobStatus::Running {
                    c.worker.cancel_active();
                }
                c.jobs.remove(pos);
                c.jobs_model.remove(pos);
                let _ = st.borrow().storage.submit(Box::new(move |db| {
                    let _ = db.delete_convert_job(id);
                }));
            }
        }
        "log" => {
            let c = cref.borrow();
            if let Some(j) = c.jobs.iter().find(|j| j.id == id) {
                let mut d = win.get_converter();
                d.log_open = true;
                d.log_title = format!("Log: {}", convert_jobs::file_name(&j.input_path)).into();
                let cmd = format!("ffmpeg {}", j.args.join(" "));
                let body = j.error_log.as_deref().unwrap_or("");
                d.log_text = format!("{cmd}\n\n{body}").into();
                win.set_converter(d);
            }
        }
        _ => {}
    }
    convert_jobs::sync_ui_summary(win, cref);
}

fn wire_advanced_callbacks(ui: &MainWindow, conv: &Rc<RefCell<ConvertUiState>>) {
    let cref = Rc::clone(conv);
    let weak = ui.as_weak();
    ui.on_convert_advanced_changed(move |key, val| {
        let mut c = cref.borrow_mut();
        match key.as_str() {
            "conflict" => {
                c.conflict = match val.as_str() {
                    "Lewati" => ConflictPolicy::Skip,
                    "Timpa" => ConflictPolicy::Overwrite,
                    _ => ConflictPolicy::AutoSuffix,
                };
            }
            "mode" => {
                let idx = c.active_preset_idx;
                if let Some(p) = c.presets.get_mut(idx) {
                    p.params.mode = if val == "Remux" {
                        ConvertMode::Remux
                    } else {
                        ConvertMode::Transcode
                    };
                }
            }
            "encoder" => {
                c.hw_encoder = match val.as_str() {
                    "NVENC (NVIDIA)" => HwEncoder::Nvenc,
                    "QSV (Intel)" => HwEncoder::Qsv,
                    "AMF (AMD)" => HwEncoder::Amf,
                    _ => HwEncoder::None,
                };
            }
            "subtitle" => {
                c.subtitle_mode = if val == "Salin" {
                    SubtitleHandling::Copy
                } else {
                    SubtitleHandling::None
                };
            }
            _ => {}
        }
        if let Some(win) = weak.upgrade() {
            let mut d = win.get_converter();
            match key.as_str() {
                "conflict" => {
                    d.conflict_label = val.clone();
                    d.advanced.conflict_label = val;
                }
                "mode" => d.advanced.mode_label = val,
                "encoder" => d.advanced.encoder_label = val,
                "scale" => d.advanced.scale_label = val,
                "fps" => d.advanced.fps_text = val,
                "crf" => d.advanced.crf_text = val,
                "audio-br" => d.advanced.audio_bitrate_text = val,
                "trim-start" => d.advanced.trim_start_text = val,
                "trim-end" => d.advanced.trim_end_text = val,
                "subtitle" => d.advanced.subtitle_label = val,
                _ => {}
            }
            win.set_converter(d);
        }
    });
}
