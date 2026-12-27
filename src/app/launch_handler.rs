//! Penangan `LaunchRequest` dari argumen CLI awal, Windows Explorer, Jump List, atau IPC Single-Instance.

use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};

use crate::{
    domain::{
        desktop_integration::LaunchRequest,
        media_kind::{MediaKind, classify_path},
        storage::ActivePageKind,
    },
    ui::{AppPage, MainWindow, StatusTone},
};

use super::{AppState, audio_view, convert_view, document_view, input, markdown_view, shell};

/// Menerapkan permintaan peluncuran dari CLI awal atau handoff instance kedua.
pub fn apply_launch_request(ui: &MainWindow, state: &Rc<RefCell<AppState>>, req: LaunchRequest) {
    if let Some(tab) = req.initial_tab {
        shell::apply_page(ui, tab);
        let mut st = state.borrow_mut();
        st.settings.active_page = tab;
        st.persist_settings();
    }
    if let Some(bridge_req) = req.bridge_payload {
        super::download_view::handle_bridge_request(ui, state, bridge_req);
    }
    if req.files.is_empty() {
        return;
    }
    let expanded = expand_launch_paths(&req.files);
    if expanded.is_empty() {
        return;
    }

    if req.enqueue {
        enqueue_launch_paths(ui, state, &expanded);
        return;
    }

    let docs: Vec<PathBuf> = expanded
        .iter()
        .filter(|p| classify_path(p) == MediaKind::Document)
        .cloned()
        .collect();
    if docs.len() > 1 && docs.len() == expanded.len() {
        input::activate_doc_page(
            ui,
            state,
            ActivePageKind::DocumentViewer,
            docs[docs.len() - 1].clone(),
        );
        document_view::open_documents(ui, state, &docs);
        return;
    }

    let mds: Vec<PathBuf> = expanded
        .iter()
        .filter(|p| classify_path(p) == MediaKind::Markdown)
        .cloned()
        .collect();
    if mds.len() > 1 && mds.len() == expanded.len() {
        input::activate_doc_page(
            ui,
            state,
            ActivePageKind::MarkdownViewer,
            mds[mds.len() - 1].clone(),
        );
        markdown_view::open_markdowns(ui, state, &mds);
        return;
    }

    if let Some((first, rest)) = expanded.split_first() {
        input::open_media_path(ui, state, first.clone());
        let extra_audio: Vec<PathBuf> = rest
            .iter()
            .filter(|p| classify_path(p) == MediaKind::Audio)
            .cloned()
            .collect();
        if !extra_audio.is_empty() {
            let audio = Rc::clone(&state.borrow().audio_ui);
            audio_view::append_queue_files(&audio, extra_audio);
        }
    }
}

fn enqueue_launch_paths(ui: &MainWindow, state: &Rc<RefCell<AppState>>, files: &[PathBuf]) {
    let audio_files: Vec<PathBuf> = files
        .iter()
        .filter(|p| classify_path(p) == MediaKind::Audio)
        .cloned()
        .collect();
    if !audio_files.is_empty() {
        let count = audio_files.len();
        let should_autoplay = !ui.get_has_playback_media();
        let first = audio_files[0].clone();
        let audio = Rc::clone(&state.borrow().audio_ui);
        audio_view::append_queue_files(&audio, audio_files);
        if should_autoplay {
            input::open_media_path(ui, state, first);
        } else {
            shell::set_status(
                ui,
                &format!("{count} berkas audio ditambahkan ke antrean"),
                StatusTone::Ok,
            );
        }
        return;
    }
    if ui.get_active_page() == AppPage::Converter {
        convert_view::enqueue_paths(ui, state, files.to_vec());
        return;
    }
    if let Some(first) = files.first() {
        input::open_media_path(ui, state, first.clone());
    }
}

fn expand_launch_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            if let Ok(entries) = fs::read_dir(p) {
                let mut dir_files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|child| {
                        child.is_file() && classify_path(child) != MediaKind::Unsupported
                    })
                    .collect();
                dir_files.sort();
                out.extend(dir_files);
            }
        } else {
            out.push(p.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_directory_to_sorted_supported_media_only() {
        let dir = std::env::temp_dir().join(format!("mplay_launch_expand_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("02_track.mp3"), b"");
        let _ = fs::write(dir.join("01_track.flac"), b"");
        let _ = fs::write(dir.join("notes.xyz"), b"");

        let out = expand_launch_paths(std::slice::from_ref(&dir));
        assert_eq!(
            out,
            vec![dir.join("01_track.flac"), dir.join("02_track.mp3")]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
