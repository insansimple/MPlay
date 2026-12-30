//! Helper antrian konversi (Plan 15): enqueue + probe `ffprobe`, eksekusi job berikutnya,
//! pembaruan progress ter-throttle, dan pemetaan baris `ConvertJobRow`.

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    thread,
};

use slint::{Model, ModelRc, SharedString, VecModel};

use crate::{
    domain::{
        convert::{
            ConflictPolicy, JobStatus, PresetCategory,
            command_builder::{ConvertRequest, build_ffmpeg_args, resolve_output_paths},
            preset::ConvertPreset,
        },
        media_kind::{MediaKind, classify_path},
    },
    infra::{
        ffmpeg::{locate_ffmpeg_paths, probe::probe_media, read_version},
        storage::{StorageWorker, convert_repo::NewConvertJob},
    },
    ui::{ConvertJobRow, MainWindow, StatusTone, VideoViewState},
};

use super::{
    convert_queue::{ActiveJobRequest, QueueProgressUpdate},
    convert_view::{ConvertUiState, JobEntry},
    shell,
};

pub fn enqueue_one(
    storage: &Rc<StorageWorker>,
    conv: &Rc<RefCell<ConvertUiState>>,
    input_path: PathBuf,
) -> bool {
    let (preset, conflict, hw, sub, out_dir, probe_path, probe_slot) = {
        let c = conv.borrow();
        let kind = classify_path(&input_path);
        let p = default_preset_for_kind(kind, &c.presets)
            .or_else(|| c.presets.get(c.active_preset_idx))
            .cloned();
        let Some(p) = p else {
            return false;
        };
        (
            p,
            c.conflict,
            c.hw_encoder,
            c.subtitle_mode.clone(),
            c.output_dir.clone(),
            c.ffprobe_path.clone(),
            Arc::clone(&c.pending_probes),
        )
    };
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let parent = out_dir.unwrap_or_else(|| {
        input_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    let desired = parent.join(format!("{stem}_converted.{}", preset.params.container));
    let Ok(resolved) = resolve_output_paths(&desired, conflict, |p| p.exists()) else {
        return false;
    };
    let req = ConvertRequest {
        input: input_path.clone(),
        output_final: resolved.final_path.clone(),
        output_part: resolved.part_path.clone(),
        params: preset.params.clone(),
        hw_encoder: hw,
        subtitle: sub,
        overwrite_final: conflict == ConflictPolicy::Overwrite,
    };
    let Ok(args) = build_ffmpeg_args(&req) else {
        return false;
    };

    let job_id = {
        let mut c = conv.borrow_mut();
        let id = c.next_job_id;
        c.next_job_id += 1;
        let entry = JobEntry {
            id,
            input_path: input_path.clone(),
            output_path: resolved.final_path.clone(),
            part_path: resolved.part_path,
            preset_name: preset.name.clone(),
            args: args.clone(),
            duration_secs: 0.0,
            detail_text: crate::domain::i18n::tr("Menunggu probe...", "Waiting for probe...")
                .into(),
            status: JobStatus::Queued,
            progress: 0.0,
            speed_text: String::new(),
            eta_text: String::new(),
            error_log: None,
        };
        let row = to_job_row(&entry, &c.presets);
        c.jobs_model.push(row);
        c.jobs.push(entry);
        id
    };

    let in_s = input_path.to_string_lossy().into_owned();
    let out_s = resolved.final_path.to_string_lossy().into_owned();
    persist_new_job(storage, in_s, out_s, preset.id, args);

    if let Some(ffprobe) = probe_path {
        spawn_probe_job(ffprobe, input_path, job_id, probe_slot);
    }
    true
}

fn persist_new_job(
    storage: &Rc<StorageWorker>,
    input_path: String,
    output_path: String,
    preset_id: String,
    args: Vec<String>,
) {
    let _ = storage.submit(Box::new(move |db| {
        let _ = db.insert_convert_job(&NewConvertJob {
            input_path: &input_path,
            output_path: &output_path,
            preset_id: Some(&preset_id),
            ffmpeg_args: &args,
        });
    }));
}

fn spawn_probe_job(
    ffprobe: PathBuf,
    input_path: PathBuf,
    job_id: i64,
    probe_slot: Arc<std::sync::Mutex<Vec<(i64, String, f64)>>>,
) {
    thread::spawn(move || {
        if let Ok(info) = probe_media(&ffprobe, &input_path, None) {
            let dur = info.duration_secs.unwrap_or(0.0);
            let res = info
                .primary_resolution()
                .map(|(w, h)| format!("{w}x{h}  "))
                .unwrap_or_default();
            let detail = format!("{res}{}  {:.1}s", info.format_name, dur);
            if let Ok(mut g) = probe_slot.lock() {
                g.push((job_id, detail, dur));
            }
        }
    });
}

pub fn maybe_start_next(ui: &MainWindow, conv: &Rc<RefCell<ConvertUiState>>) {
    let req = {
        let c = conv.borrow();
        if c.worker.is_running() || c.worker.is_paused() || !c.ffmpeg_ready {
            return;
        }
        c.jobs
            .iter()
            .find(|j| j.status == JobStatus::Queued)
            .map(|j| ActiveJobRequest {
                job_id: j.id,
                input_path: j.input_path.clone(),
                target_ext: j
                    .output_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_string(),
                image_quality: Some(85),
                args: j.args.clone(),
                part_path: j.part_path.clone(),
                final_path: j.output_path.clone(),
                total_duration_secs: j.duration_secs,
                low_priority: true,
            })
    };
    if let Some(r) = req
        && let Err(err) = conv.borrow_mut().worker.start_job(r)
    {
        shell::set_status(ui, &err.to_string(), StatusTone::Error);
    }
}

pub fn apply_job_update(
    storage: &Rc<StorageWorker>,
    conv: &Rc<RefCell<ConvertUiState>>,
    u: QueueProgressUpdate,
) {
    let mut c = conv.borrow_mut();
    if let Some(pos) = c.jobs.iter().position(|j| j.id == u.job_id) {
        c.jobs[pos].status = u.status;
        c.jobs[pos].progress = u.ratio;
        c.jobs[pos].speed_text = u.speed.map(|s| format!("{s:.1}x")).unwrap_or_default();
        c.jobs[pos].eta_text = u
            .eta_secs
            .map(|e| format!("ETA {e:.0}s"))
            .unwrap_or_default();
        if u.error_log.is_some() {
            c.jobs[pos].error_log = u.error_log.clone();
        }
        let row = to_job_row(&c.jobs[pos], &c.presets);
        c.jobs_model.set_row_data(pos, row);
        let id = u.job_id;
        let err = u.error_log;
        let _ = storage.submit(Box::new(move |db| {
            let _ = db.update_convert_job_state(id, u.status, u.ratio, err.as_deref());
        }));
    }
}

pub fn sync_ui_summary(ui: &MainWindow, conv: &Rc<RefCell<ConvertUiState>>) {
    let c = conv.borrow();
    let total = c.jobs.len();
    let running = c.jobs.iter().any(|j| j.status == JobStatus::Running);
    let active_pct = c
        .jobs
        .iter()
        .find(|j| j.status == JobStatus::Running)
        .map(|j| j.progress as f32)
        .unwrap_or(0.0);
    let mut d = ui.get_converter();
    d.view_state = if total == 0 {
        VideoViewState::Empty
    } else {
        VideoViewState::Active
    };
    d.running = running;
    d.paused = c.worker.is_paused();
    d.count_text = format!("{total} {}", crate::domain::i18n::tr("pekerjaan", "jobs")).into();
    ui.set_converter(d);
    ui.set_converter_bg_running(running);
    ui.set_converter_bg_progress(active_pct.clamp(0.0, 1.0));
}

pub fn to_job_row(j: &JobEntry, presets: &[ConvertPreset]) -> ConvertJobRow {
    let tone = match j.status {
        JobStatus::Completed => StatusTone::Ok,
        JobStatus::Running => StatusTone::Info,
        JobStatus::Paused | JobStatus::Canceled => StatusTone::Warn,
        JobStatus::Failed => StatusTone::Error,
        JobStatus::Queued => StatusTone::Neutral,
    };
    let kind = classify_path(&j.input_path);
    let media_kind = match kind {
        MediaKind::Audio => 1,
        MediaKind::Image => 2,
        _ => 0,
    };
    let allowed: Vec<SharedString> = allowed_presets_for_kind(kind, presets)
        .into_iter()
        .map(|p| SharedString::from(p.name.as_str()))
        .collect();
    ConvertJobRow {
        id: i32::try_from(j.id).unwrap_or(0),
        file_name: file_name(&j.input_path).into(),
        detail_text: j.detail_text.clone().into(),
        media_kind,
        has_thumb: false,
        thumb: slint::Image::default(),
        preset_name: j.preset_name.clone().into(),
        presets: ModelRc::from(std::rc::Rc::new(VecModel::from(allowed))),
        status_label: j.status.label_localized().into(),
        status_tone: tone,
        progress: j.progress as f32,
        percent_text: format!("{:.0}%", (j.progress * 100.0).clamp(0.0, 100.0)).into(),
        speed_text: j.speed_text.clone().into(),
        eta_text: j.eta_text.clone().into(),
        is_running: j.status == JobStatus::Running,
        is_completed: j.status == JobStatus::Completed,
        has_log: j.error_log.is_some() || j.status == JobStatus::Failed,
    }
}

pub fn allowed_presets_for_kind(kind: MediaKind, presets: &[ConvertPreset]) -> Vec<&ConvertPreset> {
    if !kind.is_convertible() {
        return Vec::new();
    }
    presets
        .iter()
        .filter(|p| match kind {
            // Video dapat dikonversi ke video lain maupun diekstrak ke format audio.
            MediaKind::Video => matches!(p.category, PresetCategory::Video | PresetCategory::Audio),
            MediaKind::Audio => p.category == PresetCategory::Audio,
            MediaKind::Image => p.category == PresetCategory::Image,
            _ => false,
        })
        .collect()
}

pub fn default_preset_for_kind(
    kind: MediaKind,
    presets: &[ConvertPreset],
) -> Option<&ConvertPreset> {
    allowed_presets_for_kind(kind, presets).into_iter().next()
}

pub fn rebuild_job_args(
    entry: &mut JobEntry,
    preset: &crate::domain::convert::preset::ConvertPreset,
    conflict: ConflictPolicy,
    hw: crate::domain::convert::HwEncoder,
    sub: crate::domain::convert::SubtitleHandling,
    output_dir: Option<&Path>,
) -> bool {
    let stem = entry
        .input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let parent = output_dir.map(Path::to_path_buf).unwrap_or_else(|| {
        entry
            .input_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    let desired = parent.join(format!("{stem}_converted.{}", preset.params.container));
    let Ok(resolved) = resolve_output_paths(&desired, conflict, |p| p.exists()) else {
        return false;
    };
    let req = ConvertRequest {
        input: entry.input_path.clone(),
        output_final: resolved.final_path.clone(),
        output_part: resolved.part_path.clone(),
        params: preset.params.clone(),
        hw_encoder: hw,
        subtitle: sub,
        overwrite_final: conflict == ConflictPolicy::Overwrite,
    };
    let Ok(args) = build_ffmpeg_args(&req) else {
        return false;
    };
    entry.output_path = resolved.final_path;
    entry.part_path = resolved.part_path;
    entry.preset_name = preset.name.clone();
    entry.args = args;
    true
}

pub fn start_specific_job(ui: &MainWindow, conv: &Rc<RefCell<ConvertUiState>>, id: i64) {
    let req = {
        let mut c = conv.borrow_mut();
        if c.worker.is_running() || !c.ffmpeg_ready {
            return;
        }
        let Some(pos) = c.jobs.iter().position(|j| j.id == id) else {
            return;
        };
        c.jobs[pos].status = JobStatus::Queued;
        c.jobs[pos].progress = 0.0;
        c.jobs[pos].error_log = None;
        let row = to_job_row(&c.jobs[pos], &c.presets);
        c.jobs_model.set_row_data(pos, row);
        let j = &c.jobs[pos];
        ActiveJobRequest {
            job_id: j.id,
            input_path: j.input_path.clone(),
            target_ext: j
                .output_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_string(),
            image_quality: Some(85),
            args: j.args.clone(),
            part_path: j.part_path.clone(),
            final_path: j.output_path.clone(),
            total_duration_secs: j.duration_secs,
            low_priority: true,
        }
    };
    if let Err(err) = conv.borrow_mut().worker.start_job(req) {
        shell::set_status(ui, &err.to_string(), StatusTone::Error);
    }
}

pub fn detect_ffmpeg_summary() -> (bool, Option<PathBuf>, String) {
    match locate_ffmpeg_paths(None) {
        Ok(paths) => {
            let ver = read_version(&paths.ffmpeg)
                .unwrap_or_else(|_| crate::domain::i18n::tr("FFmpeg siap", "FFmpeg ready").into());
            (true, Some(paths.ffprobe), ver)
        }
        Err(_) => (false, None, String::new()),
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Media")
        .to_string()
}

pub fn enqueue_paths(
    ui: &MainWindow,
    storage: &Rc<crate::infra::storage::StorageWorker>,
    conv: &Rc<RefCell<ConvertUiState>>,
    paths: Vec<PathBuf>,
) {
    let total = paths.len();
    let mut added = 0usize;
    let mut skipped_unsupported = 0usize;
    for input_path in paths {
        if !input_path.is_file() {
            continue;
        }
        if !classify_path(&input_path).is_convertible() {
            skipped_unsupported += 1;
            continue;
        }
        if enqueue_one(storage, conv, input_path) {
            added += 1;
        }
    }
    if added > 0 {
        sync_ui_summary(ui, conv);
        let msg = if skipped_unsupported > 0 {
            format!(
                "{added} {} ({skipped_unsupported} {})",
                crate::domain::i18n::tr("media ditambahkan", "media added"),
                crate::domain::i18n::tr("berkas non-media dilewati", "non-media files skipped")
            )
        } else {
            format!(
                "{added} {}",
                crate::domain::i18n::tr(
                    "berkas ditambahkan ke antrian konversi",
                    "files added to conversion queue"
                )
            )
        };
        shell::set_status(ui, &msg, StatusTone::Info);
    } else if skipped_unsupported > 0 || total > 0 {
        shell::set_status(
            ui,
            "Konverter hanya mendukung berkas video, audio, dan gambar",
            StatusTone::Warn,
        );
    }
}

pub fn enqueue_folder(
    ui: &MainWindow,
    storage: &Rc<crate::infra::storage::StorageWorker>,
    conv: &Rc<RefCell<ConvertUiState>>,
    folder: &Path,
) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && classify_path(p).is_convertible())
        .collect();
    enqueue_paths(ui, storage, conv, files);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::preset::builtin_presets;

    #[test]
    fn filters_presets_by_media_kind() {
        let all = builtin_presets();
        let vid = allowed_presets_for_kind(MediaKind::Video, &all);
        assert!(vid.iter().any(|p| p.category == PresetCategory::Video));
        assert!(vid.iter().any(|p| p.category == PresetCategory::Audio));
        assert!(vid.iter().all(|p| p.category != PresetCategory::Image));

        let aud = allowed_presets_for_kind(MediaKind::Audio, &all);
        assert!(!aud.is_empty());
        assert!(aud.iter().all(|p| p.category == PresetCategory::Audio));

        let img = allowed_presets_for_kind(MediaKind::Image, &all);
        assert!(!img.is_empty());
        assert!(img.iter().all(|p| p.category == PresetCategory::Image));

        assert!(allowed_presets_for_kind(MediaKind::Document, &all).is_empty());
        assert!(allowed_presets_for_kind(MediaKind::Markdown, &all).is_empty());
    }
}
