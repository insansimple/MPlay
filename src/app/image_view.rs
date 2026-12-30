//! Kontroler Penampil Gambar (Plan 09): decoding di thread background, navigasi folder
//! terurut natural, zoom/pan/rotasi/flip, slideshow timer, dan panel metadata EXIF.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::AtomicU64},
    thread,
    time::Duration,
};

use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};

use crate::{
    domain::image::{FolderGallery, ImageViewTransform, SlideshowConfig},
    infra::image_decoder,
    ui::{FilmstripItem, ImageMetaUi, MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, image_filmstrip, image_render, print_view, shell};

pub struct ImageUiState {
    pub gallery: FolderGallery,
    pub transform: ImageViewTransform,
    pub slideshow: SlideshowConfig,
    pub slideshow_timer: Timer,
    pub active_path: Option<PathBuf>,
    pub current_rgba: image_render::RgbaSlot,
    pub filmstrip_model: Rc<VecModel<FilmstripItem>>,
    pub gallery_dir: Option<PathBuf>,
    pub thumb_gen: Arc<AtomicU64>,
}

impl Default for ImageUiState {
    fn default() -> Self {
        Self {
            gallery: FolderGallery::default(),
            transform: ImageViewTransform::default(),
            slideshow: SlideshowConfig::default(),
            slideshow_timer: Timer::default(),
            active_path: None,
            current_rgba: Arc::new(std::sync::Mutex::new(None)),
            filmstrip_model: Rc::new(VecModel::default()),
            gallery_dir: None,
            thumb_gen: Arc::new(AtomicU64::new(0)),
        }
    }
}

pub fn wire_image_view(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    img_ui: &Rc<RefCell<ImageUiState>>,
) {
    ui.set_filmstrip_items(ModelRc::from(img_ui.borrow().filmstrip_model.clone()));

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let iu = Rc::clone(img_ui);
    ui.on_image_action(move |action| {
        if let Some(win) = weak.upgrade() {
            handle_action(&win, &st, &iu, action.as_str());
        }
    });

    let weak = ui.as_weak();
    let st = Rc::clone(state);
    let iu = Rc::clone(img_ui);
    ui.on_filmstrip_selected(move |idx| {
        let (Some(win), Ok(u)) = (weak.upgrade(), usize::try_from(idx)) else {
            return;
        };
        stop_slideshow(&win, &iu);
        let target = iu.borrow_mut().gallery.set_current(u).cloned();
        if let Some(path) = target {
            open_image(&win, &st, &path);
        }
    });

    let weak = ui.as_weak();
    let iu = Rc::clone(img_ui);
    ui.on_image_pan_delta(move |dx, dy| {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let mut s = iu.borrow_mut();
        s.transform.pan_x += f64::from(dx);
        s.transform.pan_y += f64::from(dy);
        win.set_image_pan_x(s.transform.pan_x as f32);
        win.set_image_pan_y(s.transform.pan_y as f32);
    });

    let weak = ui.as_weak();
    let iu = Rc::clone(img_ui);
    ui.on_image_zoom_wheel(move |dir, dx, dy| {
        let Some(win) = weak.upgrade() else {
            return;
        };
        let factor = if dir > 0.0 { 1.12 } else { 1.0 / 1.12 };
        let mut s = iu.borrow_mut();
        s.transform
            .zoom_at_cursor(factor, f64::from(dx), f64::from(dy));
        apply_transform_to_ui(&win, &s.transform);
        win.set_image_zoom_text(format!("{:.0}%", s.transform.zoom * 100.0).into());
    });
}

pub fn open_image(ui: &MainWindow, state: &Rc<RefCell<AppState>>, path: &Path) {
    let iu = Rc::clone(&state.borrow().image_ui);
    let path_buf = path.to_path_buf();
    let dir = path_buf.parent().map(Path::to_path_buf);
    let needs_filmstrip_rebuild = {
        let mut s = iu.borrow_mut();
        s.active_path = Some(path_buf.clone());
        s.transform.reset();
        let rebuild = s.gallery_dir != dir || s.gallery.is_empty();
        if rebuild {
            let siblings = image_decoder::scan_sibling_images(&path_buf);
            s.gallery = FolderGallery::from_paths(siblings, &path_buf);
            s.gallery_dir = dir;
        } else if let Some(idx) = s.gallery.items().iter().position(|p| p == &path_buf) {
            s.gallery.set_current(idx);
        }
        update_gallery_label(ui, &s.gallery);
        apply_transform_to_ui(ui, &s.transform);
        rebuild
    };
    image_filmstrip::sync_filmstrip(ui, &iu, needs_filmstrip_rebuild);

    let name = path_buf
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Gambar")
        .to_string();
    ui.set_image_meta(ImageMetaUi {
        file_name: name.into(),
        ..ImageMetaUi::default()
    });
    ui.set_image_view_state(VideoViewState::Loading);
    ui.set_image_error_detail("".into());
    shell::set_status(
        ui,
        crate::domain::i18n::tr("Memuat gambar...", "Loading image..."),
        StatusTone::Info,
    );

    let weak = ui.as_weak();
    let rgba_slot = Arc::clone(&iu.borrow().current_rgba);
    let storage_tx = state.borrow().storage.sender();
    spawn_image_decode_worker(weak, rgba_slot, storage_tx, path_buf);
}

fn spawn_image_decode_worker(
    weak: slint::Weak<MainWindow>,
    rgba_slot: image_render::RgbaSlot,
    storage_tx: Option<std::sync::mpsc::Sender<crate::infra::storage::StorageJob>>,
    target: PathBuf,
) {
    thread::spawn(move || {
        let is_svg = target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        if is_svg {
            if let Ok(mut g) = rgba_slot.lock() {
                *g = None;
            }
            image_render::load_svg_on_ui(weak, target, storage_tx);
            return;
        }
        let res = image_decoder::decode_image_file(&target);
        let dispatch = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            match res {
                Ok(decoded) => {
                    image_render::save_image_history(
                        storage_tx.as_ref(),
                        &decoded.metadata.path,
                        &decoded.metadata.file_name,
                    );
                    image_render::apply_decoded_to_ui(&win, &rgba_slot, decoded);
                }
                Err(err) => {
                    if let Ok(mut g) = rgba_slot.lock() {
                        *g = None;
                    }
                    let msg = err.to_string();
                    win.set_image_error_detail(msg.clone().into());
                    win.set_image_view_state(VideoViewState::Failed);
                    shell::set_status(&win, &msg, StatusTone::Error);
                }
            }
        });
        if let Err(err) = dispatch {
            tracing::trace!(error = %err, "gagal mengirim hasil decode gambar ke UI");
        }
    });
}

pub fn stop_slideshow(ui: &MainWindow, img_ui: &Rc<RefCell<ImageUiState>>) {
    let mut s = img_ui.borrow_mut();
    s.slideshow.active = false;
    s.slideshow_timer.stop();
    ui.set_image_slideshow_active(false);
}

fn handle_action(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    iu: &Rc<RefCell<ImageUiState>>,
    action: &str,
) {
    match action {
        "retry" => {
            let p = iu.borrow().active_path.clone();
            if let Some(path) = p {
                open_image(ui, state, &path);
            }
        }
        "prev" => {
            stop_slideshow(ui, iu);
            let next = iu.borrow_mut().gallery.prev().cloned();
            if let Some(p) = next {
                open_image(ui, state, &p);
            }
        }
        "next" => {
            stop_slideshow(ui, iu);
            let next = iu.borrow_mut().gallery.next().cloned();
            if let Some(p) = next {
                open_image(ui, state, &p);
            }
        }
        "zoom-in" => zoom_step(ui, iu, 1.16),
        "zoom-out" => zoom_step(ui, iu, 1.0 / 1.16),
        "zoom-fit" | "zoom-actual" => {
            let mut s = iu.borrow_mut();
            s.transform.zoom = 1.0;
            s.transform.pan_x = 0.0;
            s.transform.pan_y = 0.0;
            apply_transform_to_ui(ui, &s.transform);
            ui.set_image_zoom_text(if action == "zoom-fit" { "Fit" } else { "100%" }.into());
        }
        "rotate-ccw" => {
            let mut s = iu.borrow_mut();
            s.transform.rotation = s.transform.rotation.rotate_ccw();
            apply_transform_to_ui(ui, &s.transform);
        }
        "rotate-cw" => {
            let mut s = iu.borrow_mut();
            s.transform.rotation = s.transform.rotation.rotate_cw();
            apply_transform_to_ui(ui, &s.transform);
        }
        "flip-h" => {
            let mut s = iu.borrow_mut();
            s.transform.flip_h = !s.transform.flip_h;
            ui.set_image_flip_h(s.transform.flip_h);
            let (fh, fv) = (s.transform.flip_h, s.transform.flip_v);
            let slot = Arc::clone(&s.current_rgba);
            drop(s);
            image_render::reapply_flipped_image(ui, &slot, fh, fv);
        }
        "flip-v" => {
            let mut s = iu.borrow_mut();
            s.transform.flip_v = !s.transform.flip_v;
            ui.set_image_flip_v(s.transform.flip_v);
            let (fh, fv) = (s.transform.flip_h, s.transform.flip_v);
            let slot = Arc::clone(&s.current_rgba);
            drop(s);
            image_render::reapply_flipped_image(ui, &slot, fh, fv);
        }
        "slideshow" => toggle_slideshow(ui, state, iu),
        "info" => ui.set_image_info_open(!ui.get_image_info_open()),
        "print" => print_view::open_print_for_image(ui, state),
        _ => {}
    }
}

fn zoom_step(ui: &MainWindow, iu: &Rc<RefCell<ImageUiState>>, factor: f64) {
    let mut s = iu.borrow_mut();
    s.transform.zoom_at_cursor(factor, 0.0, 0.0);
    apply_transform_to_ui(ui, &s.transform);
    ui.set_image_zoom_text(format!("{:.0}%", s.transform.zoom * 100.0).into());
}

fn toggle_slideshow(
    ui: &MainWindow,
    state: &Rc<RefCell<AppState>>,
    iu: &Rc<RefCell<ImageUiState>>,
) {
    let active = {
        let mut s = iu.borrow_mut();
        s.slideshow.active = !s.slideshow.active;
        s.slideshow.active
    };
    ui.set_image_slideshow_active(active);
    if !active {
        iu.borrow().slideshow_timer.stop();
        return;
    }
    let secs = u64::from(iu.borrow().slideshow.interval_secs);
    let weak = ui.as_weak();
    let st = Rc::downgrade(state);
    let iu_t = Rc::downgrade(iu);
    iu.borrow()
        .slideshow_timer
        .start(TimerMode::Repeated, Duration::from_secs(secs), move || {
            let (Some(win), Some(st_rc), Some(iu_rc)) =
                (weak.upgrade(), st.upgrade(), iu_t.upgrade())
            else {
                return;
            };
            let next = iu_rc.borrow_mut().gallery.next().cloned();
            if let Some(p) = next {
                open_image(&win, &st_rc, &p);
            }
        });
}

fn apply_transform_to_ui(ui: &MainWindow, t: &ImageViewTransform) {
    ui.set_image_zoom_ratio(t.zoom as f32);
    ui.set_image_pan_x(t.pan_x as f32);
    ui.set_image_pan_y(t.pan_y as f32);
    ui.set_image_rotation(t.rotation.degrees() as f32);
    ui.set_image_flip_h(t.flip_h);
    ui.set_image_flip_v(t.flip_v);
}

fn update_gallery_label(ui: &MainWindow, gallery: &FolderGallery) {
    if let Some(idx) = gallery.current_index() {
        ui.set_image_gallery_text(format!("{} / {}", idx + 1, gallery.len()).into());
    } else {
        ui.set_image_gallery_text("".into());
    }
}
