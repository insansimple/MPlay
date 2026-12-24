//! Kontroler Penampil Gambar (Plan 09): decoding di thread background, navigasi folder
//! terurut natural, zoom/pan/rotasi/flip, slideshow timer, dan panel metadata EXIF.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use slint::{
    ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, Timer, TimerMode, VecModel,
};

use crate::{
    domain::image::{
        FolderGallery, ImageMetadata, ImageViewTransform, SlideshowConfig, format_file_size,
    },
    infra::image_decoder::{self, DecodedImage},
    ui::{FilmstripItem, ImageMetaUi, MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, shell};

const THUMB_MAX_EDGE: u32 = 96;
const MAX_FILMSTRIP_THUMBS: usize = 60;

pub struct ImageUiState {
    pub gallery: FolderGallery,
    pub transform: ImageViewTransform,
    pub slideshow: SlideshowConfig,
    pub slideshow_timer: Timer,
    pub active_path: Option<PathBuf>,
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
    sync_filmstrip(ui, &iu, needs_filmstrip_rebuild);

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
    shell::set_status(ui, "Memuat gambar...", StatusTone::Info);

    let weak = ui.as_weak();
    let target = path_buf.clone();
    thread::spawn(move || {
        let is_svg = target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        if is_svg {
            load_svg_on_ui(weak, target);
            return;
        }
        let res = image_decoder::decode_image_file(&target);
        let dispatch = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            match res {
                Ok(decoded) => apply_decoded_to_ui(&win, decoded),
                Err(err) => {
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

fn load_svg_on_ui(weak: slint::Weak<MainWindow>, target: PathBuf) {
    let meta = ImageMetadata {
        path: target.clone(),
        file_name: target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("SVG")
            .into(),
        format_label: "SVG".into(),
        color_space: "Vektor".into(),
        ..ImageMetadata::default()
    };
    let dispatch = slint::invoke_from_event_loop(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        match Image::load_from_path(&target) {
            Ok(img) => {
                win.set_image_display(img);
                win.set_image_meta(to_meta_ui(&meta));
                win.set_image_view_state(VideoViewState::Active);
                shell::set_status(&win, "Siap", StatusTone::Ok);
            }
            Err(err) => {
                win.set_image_error_detail(err.to_string().into());
                win.set_image_view_state(VideoViewState::Failed);
                shell::set_status(&win, &err.to_string(), StatusTone::Error);
            }
        }
    });
    if let Err(err) = dispatch {
        tracing::trace!(error = %err, "gagal mengirim SVG ke UI");
    }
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
        "zoom-in" => zoom_step(ui, iu, 1.25),
        "zoom-out" => zoom_step(ui, iu, 0.8),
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
        }
        "flip-v" => {
            let mut s = iu.borrow_mut();
            s.transform.flip_v = !s.transform.flip_v;
            ui.set_image_flip_v(s.transform.flip_v);
        }
        "slideshow" => toggle_slideshow(ui, state, iu),
        "info" => ui.set_image_info_open(!ui.get_image_info_open()),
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
    let st = Rc::clone(state);
    let iu_t = Rc::clone(iu);
    iu.borrow()
        .slideshow_timer
        .start(TimerMode::Repeated, Duration::from_secs(secs), move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            let next = iu_t.borrow_mut().gallery.next().cloned();
            if let Some(p) = next {
                open_image(&win, &st, &p);
            }
        });
}

fn apply_decoded_to_ui(win: &MainWindow, decoded: DecodedImage) {
    let buf =
        SharedPixelBuffer::clone_from_slice(&decoded.rgba_bytes, decoded.width, decoded.height);
    win.set_image_display(Image::from_rgba8(buf));
    win.set_image_meta(to_meta_ui(&decoded.metadata));
    win.set_image_view_state(VideoViewState::Active);
    shell::set_status(win, "Siap", StatusTone::Ok);
}

fn apply_transform_to_ui(ui: &MainWindow, t: &ImageViewTransform) {
    ui.set_image_zoom_ratio(t.zoom as f32);
    ui.set_image_pan_x(t.pan_x as f32);
    ui.set_image_pan_y(t.pan_y as f32);
    ui.set_image_rotation(t.rotation.degrees() as f32);
}

fn sync_filmstrip(ui: &MainWindow, iu: &Rc<RefCell<ImageUiState>>, rebuild: bool) {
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
        .map(|(i, p)| FilmstripItem {
            index: i32::try_from(i).unwrap_or(0),
            name: p.file_name().and_then(|n| n.to_str()).unwrap_or("").into(),
            has_thumb: false,
            thumb: Image::default(),
            active: Some(i) == active_idx,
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

fn update_gallery_label(ui: &MainWindow, gallery: &FolderGallery) {
    if let Some(idx) = gallery.current_index() {
        ui.set_image_gallery_text(format!("{} / {}", idx + 1, gallery.len()).into());
    } else {
        ui.set_image_gallery_text("".into());
    }
}

fn to_meta_ui(meta: &ImageMetadata) -> ImageMetaUi {
    let exif = meta.exif.as_ref();
    ImageMetaUi {
        file_name: meta.file_name.clone().into(),
        format_label: meta.format_label.clone().into(),
        resolution: if meta.width > 0 && meta.height > 0 {
            format!("{}x{}", meta.width, meta.height).into()
        } else {
            "".into()
        },
        file_size: if meta.file_size_bytes > 0 {
            format_file_size(meta.file_size_bytes).into()
        } else {
            "".into()
        },
        color_space: meta.color_space.clone().into(),
        orientation: exif
            .filter(|e| e.orientation > 1)
            .map(|e| format!("EXIF #{}", e.orientation))
            .unwrap_or_default()
            .into(),
        camera: exif.map(|e| e.camera.as_str()).unwrap_or("").into(),
        lens: exif.map(|e| e.lens.as_str()).unwrap_or("").into(),
        iso: exif.map(|e| e.iso.as_str()).unwrap_or("").into(),
        shutter: exif.map(|e| e.shutter.as_str()).unwrap_or("").into(),
        aperture: exif.map(|e| e.aperture.as_str()).unwrap_or("").into(),
        taken_at: exif.map(|e| e.taken_at.as_str()).unwrap_or("").into(),
        gps: exif.map(|e| e.gps.as_str()).unwrap_or("").into(),
    }
}
