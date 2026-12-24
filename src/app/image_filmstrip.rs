//! Pemuatan lazy thumbnail `Filmstrip` di thread background (Plan 09 FR-IMG-06).

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

use slint::{ComponentHandle, Image, Model, SharedPixelBuffer, VecModel};

use crate::{
    infra::image_decoder,
    ui::{FilmstripItem, MainWindow},
};

use super::image_view::ImageUiState;

const THUMB_MAX_EDGE: u32 = 96;
const MAX_FILMSTRIP_THUMBS: usize = 60;

pub fn sync_filmstrip(ui: &MainWindow, iu: &Rc<RefCell<ImageUiState>>, rebuild: bool) {
    let (paths, active_idx, generation, model) = {
        let s = iu.borrow();
        let cur = s.gallery.current_index();
        if !rebuild {
            update_filmstrip_active(&s.filmstrip_model, cur);
            return;
        }
        let paths: Vec<PathBuf> = s
            .gallery
            .items()
            .iter()
            .take(MAX_FILMSTRIP_THUMBS)
            .cloned()
            .collect();
        let generation = s.thumb_gen.fetch_add(1, Ordering::Relaxed) + 1;
        (paths, cur, generation, Rc::clone(&s.filmstrip_model))
    };
    let placeholders: Vec<FilmstripItem> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let svg_thumb = is_svg_path(p)
                .then(|| Image::load_from_path(p).ok())
                .flatten();
            let has_thumb = svg_thumb.is_some();
            FilmstripItem {
                index: i32::try_from(i).unwrap_or(0),
                name: p.file_name().and_then(|n| n.to_str()).unwrap_or("").into(),
                has_thumb,
                thumb: svg_thumb.unwrap_or_default(),
                active: Some(i) == active_idx,
            }
        })
        .collect();
    model.set_vec(placeholders);
    spawn_thumbnail_loader(
        ui.as_weak(),
        Arc::clone(&iu.borrow().thumb_gen),
        generation,
        paths,
    );
}

fn is_svg_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

fn update_filmstrip_active(model: &Rc<VecModel<FilmstripItem>>, active: Option<usize>) {
    for i in 0..model.row_count() {
        if let Some(mut row) = model.row_data(i) {
            let is_active = Some(i) == active;
            if row.active != is_active {
                row.active = is_active;
                model.set_row_data(i, row);
            }
        }
    }
}

fn spawn_thumbnail_loader(
    weak: slint::Weak<MainWindow>,
    thumb_gen: Arc<AtomicU64>,
    generation: u64,
    paths: Vec<PathBuf>,
) {
    thread::spawn(move || {
        for (i, path) in paths.into_iter().enumerate() {
            if thumb_gen.load(Ordering::Relaxed) != generation {
                break;
            }
            if is_svg_path(&path) {
                continue;
            }
            let Some((w, h, rgba)) = image_decoder::decode_thumbnail_rgba(&path, THUMB_MAX_EDGE)
            else {
                continue;
            };
            let weak_row = weak.clone();
            let generation_check = Arc::clone(&thumb_gen);
            let dispatch = slint::invoke_from_event_loop(move || {
                if generation_check.load(Ordering::Relaxed) != generation {
                    return;
                }
                let Some(win) = weak_row.upgrade() else {
                    return;
                };
                let model = win.get_filmstrip_items();
                if let Some(mut row) = model.row_data(i) {
                    row.thumb = Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&rgba, w, h));
                    row.has_thumb = true;
                    model.set_row_data(i, row);
                }
            });
            if dispatch.is_err() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_svg_paths_case_insensitively() {
        assert!(is_svg_path(std::path::Path::new("logo.svg")));
        assert!(is_svg_path(std::path::Path::new("C:\\Icons\\play.SVG")));
        assert!(!is_svg_path(std::path::Path::new("photo.png")));
        assert!(!is_svg_path(std::path::Path::new("README")));
    }
}
