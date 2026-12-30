//! Operasi unduh (resume + SHA-256), hapus, dan sinkronisasi status model Whisper lokal (Plan 18).

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
};

use slint::Model;

use crate::{
    domain::subtitle::model_catalog::{all_models, catalog, find_model, translator_catalog},
    infra::{
        model_manager::{DownloadEvent, compute_sha256, download_model, total_models_disk_bytes},
        storage::subtitle_repo::StoredLocalModel,
    },
    ui::{MainWindow, StatusTone},
};

use super::{
    AppState, shell,
    subtitle_state::{
        apply_selected_stt_model, apply_selected_translator_model, build_model_option_items_from,
    },
    subtitle_view::SubtitleUiState,
};

pub const MODELS_DIR_NAME: &str = "models";

#[derive(Debug, Clone)]
pub enum ModelUpdate {
    Progress {
        id: String,
        done: u64,
        total: u64,
    },
    Installing {
        id: String,
    },
    Done {
        id: String,
        path: PathBuf,
        sha: String,
        size: u64,
    },
    Failed {
        id: String,
        error: String,
    },
}

pub fn handle_model_action(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    act: &str,
    model_id: &str,
) {
    let Some(spec) = find_model(model_id) else {
        return;
    };
    let models_dir = PathBuf::from(MODELS_DIR_NAME);
    match act {
        "download" => start_download(win, sref, spec, models_dir),
        "cancel" => {
            sref.borrow().model_cancel.store(true, Ordering::SeqCst);
            set_model_row_status(
                sref,
                model_id,
                crate::domain::i18n::tr("Membatalkan...", "Cancelling..."),
                StatusTone::Neutral,
                false,
                false,
            );
            shell::set_status(
                win,
                &format!(
                    "{} {model_id}...",
                    crate::domain::i18n::tr("Membatalkan unduhan", "Cancelling download")
                ),
                StatusTone::Neutral,
            );
        }
        "delete" => {
            let _ = fs::remove_file(models_dir.join(spec.file_name));
            let _ = fs::remove_file(models_dir.join(format!("{}.part", spec.file_name)));
            let id_owned = model_id.to_string();
            let _ = st.borrow().storage.submit(Box::new(move |db| {
                let _ = db.delete_local_model(&id_owned);
            }));
            set_model_row_status(
                sref,
                model_id,
                "Belum tersedia",
                StatusTone::Neutral,
                false,
                false,
            );
            refresh_model_options(win, sref, &models_dir);
            refresh_disk_summary(win, &models_dir);
            shell::set_status(
                win,
                &format!("Model {model_id} dihapus"),
                StatusTone::Neutral,
            );
        }
        _ => {}
    }
}

fn start_download(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    spec: &'static crate::domain::subtitle::model_catalog::WhisperModelSpec,
    models_dir: PathBuf,
) {
    let model_id = spec.id;
    set_model_row_status(
        sref,
        model_id,
        "Mengunduh...",
        StatusTone::Info,
        false,
        true,
    );
    let cancel = Arc::clone(&sref.borrow().model_cancel);
    cancel.store(false, Ordering::SeqCst);
    let slot: Arc<Mutex<Vec<ModelUpdate>>> = Arc::clone(&sref.borrow().pending_model_updates);
    let mid = model_id.to_string();
    shell::set_status(
        win,
        &format!("Mengunduh model {model_id}..."),
        StatusTone::Info,
    );
    thread::spawn(move || {
        let mut last_pct = 0u64;
        let res = download_model(spec, &models_dir, cancel, |ev| match ev {
            DownloadEvent::Progress { done, total } => {
                let pct = (done * 100).checked_div(total).unwrap_or(0);
                if pct >= last_pct + 2 || pct == 100 {
                    last_pct = pct;
                    if let Ok(mut g) = slot.lock() {
                        g.push(ModelUpdate::Progress {
                            id: mid.clone(),
                            done,
                            total,
                        });
                    }
                }
            }
            DownloadEvent::Installing => {
                if let Ok(mut g) = slot.lock() {
                    g.push(ModelUpdate::Installing { id: mid.clone() });
                }
            }
        });
        let update = match res {
            Ok((path, sha)) => {
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                ModelUpdate::Done {
                    id: mid,
                    path,
                    sha,
                    size,
                }
            }
            Err(err) => ModelUpdate::Failed {
                id: mid,
                error: err.to_string(),
            },
        };
        if let Ok(mut g) = slot.lock() {
            g.push(update);
        }
    });
}

pub fn drain_model_updates(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let sref = Rc::clone(&state.borrow().subtitle_ui);
    let updates: Vec<ModelUpdate> = sref
        .borrow()
        .pending_model_updates
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    for u in updates {
        apply_model_update(ui, state, &sref, u);
    }
    super::subtitle_gen::drain_gen_updates(ui, state, &sref);
}

fn apply_model_update(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    u: ModelUpdate,
) {
    let models_dir = PathBuf::from(MODELS_DIR_NAME);
    match u {
        ModelUpdate::Progress { id, done, total } => {
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            set_model_row_status(
                sref,
                &id,
                &format!("Unduh {pct}%"),
                StatusTone::Info,
                false,
                true,
            );
        }
        ModelUpdate::Installing { id } => {
            set_model_row_status(
                sref,
                &id,
                crate::domain::i18n::tr("Sedang dipasang", "Installing"),
                StatusTone::Info,
                false,
                true,
            );
            shell::set_status(
                win,
                &format!(
                    "{} {id}...",
                    crate::domain::i18n::tr("Memasang model", "Installing model")
                ),
                StatusTone::Info,
            );
        }
        ModelUpdate::Done {
            id,
            path,
            sha,
            size,
        } => on_model_download_done(win, st, sref, &models_dir, id, path, sha, size),
        ModelUpdate::Failed { id, error } => on_model_download_failed(win, sref, id, error),
    }
}

#[allow(clippy::too_many_arguments)]
fn on_model_download_done(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    models_dir: &Path,
    id: String,
    path: PathBuf,
    sha: String,
    size: u64,
) {
    set_model_row_status(
        sref,
        &id,
        crate::domain::i18n::tr("Terpasang", "Installed"),
        StatusTone::Ok,
        true,
        false,
    );
    refresh_model_options(win, sref, models_dir);
    refresh_disk_summary(win, models_dir);
    let name = find_model(&id)
        .map(|m| m.display_name)
        .unwrap_or(&id)
        .to_string();
    let fp = path.to_string_lossy().into_owned();
    let id_clone = id.clone();
    let engine = if Path::new(&id_clone)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        || id_clone.contains("abliterated")
    {
        "llama"
    } else {
        "whisper"
    };
    let _ = st.borrow().storage.submit(Box::new(move |db| {
        let _ = db.upsert_local_model(&StoredLocalModel {
            id: id_clone,
            engine: engine.into(),
            name,
            file_path: fp,
            size_bytes: size,
            sha256: sha,
            installed_at: 0,
        });
    }));
    shell::set_status(
        win,
        &format!(
            "{} {id} {}",
            crate::domain::i18n::tr("Model", "Model"),
            crate::domain::i18n::tr("selesai diunduh", "download complete")
        ),
        StatusTone::Ok,
    );
}

fn on_model_download_failed(
    win: &MainWindow,
    sref: &Rc<RefCell<SubtitleUiState>>,
    id: String,
    error: String,
) {
    let was_canceled = sref.borrow().model_cancel.load(Ordering::SeqCst)
        || error.to_ascii_lowercase().contains("batal");
    let (label, tone) = if was_canceled {
        (
            crate::domain::i18n::tr("Belum tersedia", "Not installed"),
            StatusTone::Neutral,
        )
    } else {
        (
            crate::domain::i18n::tr("Gagal", "Failed"),
            StatusTone::Error,
        )
    };
    set_model_row_status(sref, &id, label, tone, false, false);
    if was_canceled {
        shell::set_status(
            win,
            &format!(
                "{} {id} {}",
                crate::domain::i18n::tr("Unduhan", "Download of"),
                crate::domain::i18n::tr("dibatalkan", "cancelled")
            ),
            StatusTone::Neutral,
        );
    } else {
        shell::set_status(
            win,
            &format!(
                "{} {id}: {error}",
                crate::domain::i18n::tr("Gagal unduh", "Failed to download")
            ),
            StatusTone::Error,
        );
    }
}

fn set_model_row_status(
    sref: &Rc<RefCell<SubtitleUiState>>,
    model_id: &str,
    label: &str,
    tone: StatusTone,
    installed: bool,
    downloading: bool,
) {
    let s = sref.borrow();
    for i in 0..s.models_model.row_count() {
        if let Some(mut row) = s.models_model.row_data(i)
            && row.id.as_str() == model_id
        {
            row.status_label = label.into();
            row.status_tone = tone;
            row.installed = installed;
            row.downloading = downloading;
            s.models_model.set_row_data(i, row);
            break;
        }
    }
}

pub fn import_local_model(
    win: &MainWindow,
    st: &Rc<RefCell<AppState>>,
    sref: &Rc<RefCell<SubtitleUiState>>,
    src: &Path,
) {
    let Some(file_name) = src.file_name().and_then(|n| n.to_str()) else {
        shell::set_status(
            win,
            crate::domain::i18n::tr("Nama berkas model tidak valid", "Invalid model filename"),
            StatusTone::Error,
        );
        return;
    };
    let models_dir = PathBuf::from(MODELS_DIR_NAME);
    if let Err(err) = fs::create_dir_all(&models_dir) {
        shell::set_status(win, &err.to_string(), StatusTone::Error);
        return;
    }
    let dest = models_dir.join(file_name);
    if src != dest
        && let Err(err) = fs::copy(src, &dest)
    {
        shell::set_status(
            win,
            &format!("Gagal mengimpor model: {err}"),
            StatusTone::Error,
        );
        return;
    }
    let size = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    let sha = compute_sha256(&dest).unwrap_or_default();
    let matched = all_models().into_iter().find(|m| m.file_name == file_name);
    let (model_id, display_name) = if let Some(spec) = matched {
        set_model_row_status(sref, spec.id, "Terpasang", StatusTone::Ok, true, false);
        (spec.id.to_string(), spec.display_name.to_string())
    } else {
        let stem = Path::new(file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name);
        (stem.to_string(), file_name.to_string())
    };
    let engine = if file_name.to_ascii_lowercase().ends_with(".gguf") {
        "llama"
    } else {
        "whisper"
    };
    let fp = dest.to_string_lossy().into_owned();
    let _ = st.borrow().storage.submit(Box::new(move |db| {
        let _ = db.upsert_local_model(&StoredLocalModel {
            id: model_id,
            engine: engine.into(),
            name: display_name,
            file_path: fp,
            size_bytes: size,
            sha256: sha,
            installed_at: 0,
        });
    }));
    refresh_model_options(win, sref, &models_dir);
    refresh_disk_summary(win, &models_dir);
    shell::set_status(
        win,
        &format!("Model lokal diimpor: {file_name}"),
        StatusTone::Ok,
    );
}

#[must_use]
pub fn parse_model_id(option: &str) -> &str {
    option.split(" (").next().unwrap_or(option).trim()
}

fn refresh_model_options(win: &MainWindow, sref: &Rc<RefCell<SubtitleUiState>>, models_dir: &Path) {
    let stt_opts = build_model_option_items_from(catalog(), models_dir);
    let tr_opts = build_model_option_items_from(translator_catalog(), models_dir);
    {
        let s = sref.borrow();
        s.model_opts_model.set_vec(stt_opts);
        s.translator_opts_model.set_vec(tr_opts);
    }

    let mut d = win.get_auto_subtitle();
    let cur_stt = parse_model_id(d.model_label.as_str()).to_string();
    let cur_tr = parse_model_id(d.translator_model_label.as_str()).to_string();
    apply_selected_stt_model(&mut d, sref, &cur_stt, models_dir);
    apply_selected_translator_model(&mut d, sref, &cur_tr, models_dir);
    win.set_auto_subtitle(d);
}

fn refresh_disk_summary(win: &MainWindow, models_dir: &Path) {
    let bytes = total_models_disk_bytes(models_dir);
    let mut d = win.get_auto_subtitle();
    d.disk_summary = format!("{} MB", bytes / (1024 * 1024)).into();
    win.set_auto_subtitle(d);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_two_line_model_options_and_parses_ids() {
        let items =
            build_model_option_items_from(catalog(), Path::new("__nonexistent_models_dir__"));
        assert!(
            items
                .iter()
                .any(|i| i.id.as_str() == "kotoba-whisper-v2.0-q5_0"
                    && i.description.as_str() == "Khusus Bahasa Jepang")
        );
        let tr_items = build_model_option_items_from(
            translator_catalog(),
            Path::new("__nonexistent_models_dir__"),
        );
        assert!(
            tr_items
                .iter()
                .any(|i| i.id.as_str() == "qwen2.5-7b-abliterated")
        );
        assert_eq!(parse_model_id("tiny (Terpasang)"), "tiny");
        assert_eq!(
            parse_model_id("kotoba-whisper-v2.0-q5_0"),
            "kotoba-whisper-v2.0-q5_0"
        );
    }
}
