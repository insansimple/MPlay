//! Dialog berkas asinkron khusus modul Auto Subtitle (buka media, buka/simpan subtitle, import model).

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
};

use crate::{
    domain::{
        media_kind::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS},
        subtitle::SubtitleFormat,
    },
    ui::MainWindow,
};

use super::{AppState, subtitle_models, subtitle_view};

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub", "idx"];
const MODEL_EXTENSIONS: &[&str] = &["bin", "gguf"];

#[derive(Clone, Default)]
pub struct SubtitleDialogSlots {
    picked_media: Arc<Mutex<Option<PathBuf>>>,
    picked_edit: Arc<Mutex<Option<PathBuf>>>,
    picked_model: Arc<Mutex<Option<PathBuf>>>,
    picked_save: Arc<Mutex<Option<PathBuf>>>,
}

pub fn pick_media_async(state: &Rc<RefCell<AppState>>) {
    let (dialogs, slot) = {
        let st = state.borrow();
        (
            st.pending_dialogs.clone(),
            st.subtitle_dialogs.picked_media.clone(),
        )
    };
    if !dialogs.try_begin() {
        return;
    }
    thread::spawn(move || {
        let mut av: Vec<&str> = VIDEO_EXTENSIONS.to_vec();
        av.extend_from_slice(AUDIO_EXTENSIONS);
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Pilih video atau audio untuk subtitle")
            .add_filter("Video & Audio", &av)
            .add_filter("Video", VIDEO_EXTENSIONS)
            .add_filter("Audio", AUDIO_EXTENSIONS)
            .pick_file()
            && let Ok(mut g) = slot.lock()
        {
            *g = Some(path);
        }
        dialogs.finish();
    });
}

pub fn pick_open_subtitle_async(state: &Rc<RefCell<AppState>>) {
    pick_single_async(
        state,
        "Buka berkas subtitle",
        "Subtitle",
        SUBTITLE_EXTENSIONS,
        |s| s.picked_edit.clone(),
    );
}

pub fn pick_import_model_async(state: &Rc<RefCell<AppState>>) {
    pick_single_async(
        state,
        "Import model Whisper lokal",
        "Model Whisper",
        MODEL_EXTENSIONS,
        |s| s.picked_model.clone(),
    );
}

pub fn pick_save_subtitle_async(
    state: &Rc<RefCell<AppState>>,
    suggested_name: String,
    default_dir: Option<PathBuf>,
    format: SubtitleFormat,
) {
    let (dialogs, slot) = {
        let st = state.borrow();
        (
            st.pending_dialogs.clone(),
            st.subtitle_dialogs.picked_save.clone(),
        )
    };
    if !dialogs.try_begin() {
        return;
    }
    thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Simpan subtitle sebagai")
            .set_file_name(&suggested_name);
        if let Some(dir) = default_dir.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        for (label, exts) in ordered_save_filters(format) {
            dialog = dialog.add_filter(label, exts);
        }
        if let Some(path) = dialog.save_file()
            && let Ok(mut g) = slot.lock()
        {
            *g = Some(path);
        }
        dialogs.finish();
    });
}

fn pick_single_async(
    state: &Rc<RefCell<AppState>>,
    title: &'static str,
    filter_label: &'static str,
    exts: &'static [&'static str],
    slot_fn: impl FnOnce(&SubtitleDialogSlots) -> Arc<Mutex<Option<PathBuf>>>,
) {
    let (dialogs, slot) = {
        let st = state.borrow();
        (st.pending_dialogs.clone(), slot_fn(&st.subtitle_dialogs))
    };
    if !dialogs.try_begin() {
        return;
    }
    thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(filter_label, exts)
            .pick_file()
            && let Ok(mut g) = slot.lock()
        {
            *g = Some(path);
        }
        dialogs.finish();
    });
}

pub fn drain_dialogs(ui: &MainWindow, state: &Rc<RefCell<AppState>>) {
    let (media, edit, model, save) = {
        let s = &state.borrow().subtitle_dialogs;
        (
            take_slot(&s.picked_media),
            take_slot(&s.picked_edit),
            take_slot(&s.picked_model),
            take_slot(&s.picked_save),
        )
    };
    let sub_ui = Rc::clone(&state.borrow().subtitle_ui);
    if let Some(path) = media {
        subtitle_view::set_input_media(ui, state, &sub_ui, path);
    }
    if let Some(path) = edit {
        subtitle_view::open_subtitle_file(ui, &sub_ui, &path);
    }
    if let Some(path) = model {
        subtitle_models::import_local_model(ui, state, &sub_ui, &path);
    }
    if let Some(path) = save {
        subtitle_view::save_subtitle_to_path(ui, &sub_ui, &path);
    }
}

#[must_use]
pub fn infer_save_format(path: &Path, fallback: SubtitleFormat) -> SubtitleFormat {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("srt") => SubtitleFormat::Srt,
        Some("vtt") => SubtitleFormat::Vtt,
        Some("ass" | "ssa") => SubtitleFormat::Ass,
        Some("txt") => SubtitleFormat::Txt,
        _ => fallback,
    }
}

#[must_use]
pub fn build_suggested_save_name(
    subtitle_path: Option<&Path>,
    input_path: Option<&Path>,
    format: SubtitleFormat,
) -> String {
    let stem = subtitle_path
        .or(input_path)
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("subtitle");
    format!("{stem}.{}", format.extension())
}

fn ordered_save_filters(primary: SubtitleFormat) -> Vec<(&'static str, &'static [&'static str])> {
    let all = [
        (SubtitleFormat::Srt, "SubRip (*.srt)", &["srt"][..]),
        (SubtitleFormat::Vtt, "WebVTT (*.vtt)", &["vtt"][..]),
        (
            SubtitleFormat::Ass,
            "SubStation Alpha (*.ass)",
            &["ass"][..],
        ),
        (SubtitleFormat::Txt, "Teks Polos (*.txt)", &["txt"][..]),
    ];
    let mut out = Vec::with_capacity(all.len());
    for (fmt, label, exts) in all {
        if fmt == primary {
            out.insert(0, (label, exts));
        } else {
            out.push((label, exts));
        }
    }
    out
}

fn take_slot(slot: &Arc<Mutex<Option<PathBuf>>>) -> Option<PathBuf> {
    slot.lock().ok().and_then(|mut g| g.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_save_format_and_suggested_filename() {
        assert_eq!(
            infer_save_format(Path::new("out.VTT"), SubtitleFormat::Srt),
            SubtitleFormat::Vtt
        );
        assert_eq!(
            infer_save_format(Path::new("out.ass"), SubtitleFormat::Srt),
            SubtitleFormat::Ass
        );
        assert_eq!(
            infer_save_format(Path::new("noext"), SubtitleFormat::Txt),
            SubtitleFormat::Txt
        );
        assert_eq!(
            build_suggested_save_name(None, Some(Path::new("video_ku.mp4")), SubtitleFormat::Vtt),
            "video_ku.vtt"
        );
        assert_eq!(
            ordered_save_filters(SubtitleFormat::Ass)[0].0,
            "SubStation Alpha (*.ass)"
        );
    }
}
