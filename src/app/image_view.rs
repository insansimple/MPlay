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

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, Timer, TimerMode, VecModel};

use crate::{
    domain::image::{
        FolderGallery, ImageMetadata, ImageViewTransform, SlideshowConfig, format_file_size,
    },
    infra::image_decoder::{self, DecodedImage},
    ui::{FilmstripItem, ImageMetaUi, MainWindow, StatusTone, VideoViewState},
};

use super::{AppState, image_filmstrip, shell};

type RgbaSlot = Arc<std::sync::Mutex<Option<(u32, u32, Vec<u8>)>>>;

pub struct ImageUiState {
    pub gallery: FolderGallery,
    pub transform: ImageViewTransform,
    pub slideshow: SlideshowConfig,
    pub slideshow_timer: Timer,
    pub active_path: Option<PathBuf>,
    pub current_rgba: RgbaSlot,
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
    shell::set_status(ui, "Memuat gambar...", StatusTone::Info);

    let weak = ui.as_weak();
    let rgba_slot = Arc::clone(&iu.borrow().current_rgba);
    let target = path_buf.clone();
    thread::spawn(move || {
        let is_svg = target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        if is_svg {
            if let Ok(mut g) = rgba_slot.lock() {
                *g = None;
            }
            load_svg_on_ui(weak, target);
            return;
        }
        let res = image_decoder::decode_image_file(&target);
        let dispatch = slint::invoke_from_event_loop(move || {
            let Some(win) = weak.upgrade() else {
                return;
            };
            match res {
                Ok(decoded) => apply_decoded_to_ui(&win, &rgba_slot, decoded),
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
            let (fh, fv) = (s.transform.flip_h, s.transform.flip_v);
            let slot = Arc::clone(&s.current_rgba);
            drop(s);
            reapply_flipped_image(ui, &slot, fh, fv);
        }
        "flip-v" => {
            let mut s = iu.borrow_mut();
            s.transform.flip_v = !s.transform.flip_v;
            ui.set_image_flip_v(s.transform.flip_v);
            let (fh, fv) = (s.transform.flip_h, s.transform.flip_v);
            let slot = Arc::clone(&s.current_rgba);
            drop(s);
            reapply_flipped_image(ui, &slot, fh, fv);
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

fn apply_decoded_to_ui(win: &MainWindow, rgba_slot: &RgbaSlot, decoded: DecodedImage) {
    let buf =
        SharedPixelBuffer::clone_from_slice(&decoded.rgba_bytes, decoded.width, decoded.height);
    if let Ok(mut g) = rgba_slot.lock() {
        *g = Some((decoded.width, decoded.height, decoded.rgba_bytes));
    }
    win.set_image_display(Image::from_rgba8(buf));
    win.set_image_meta(to_meta_ui(&decoded.metadata));
    win.set_image_view_state(VideoViewState::Active);
    shell::set_status(win, "Siap", StatusTone::Ok);
}

fn reapply_flipped_image(win: &MainWindow, rgba_slot: &RgbaSlot, flip_h: bool, flip_v: bool) {
    let Ok(guard) = rgba_slot.lock() else {
        return;
    };
    let Some((w, h, src)) = guard.as_ref() else {
        return;
    };
    let flipped = flip_rgba_bytes(*w, *h, src, flip_h, flip_v);
    let buf = SharedPixelBuffer::clone_from_slice(&flipped, *w, *h);
    win.set_image_display(Image::from_rgba8(buf));
}

#[must_use]
fn flip_rgba_bytes(width: u32, height: u32, src: &[u8], flip_h: bool, flip_v: bool) -> Vec<u8> {
    if !flip_h && !flip_v {
        return src.to_vec();
    }
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let dy = if flip_v { h - 1 - y } else { y };
        for x in 0..w {
            let dx = if flip_h { w - 1 - x } else { x };
            let si = (y * w + x) * 4;
            let di = (dy * w + dx) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_rgba_buffer_horizontally_and_vertically() {
        // 2x2 piksel: [TL=1, TR=2, BL=3, BR=4]
        let src = vec![
            1, 0, 0, 255, 2, 0, 0, 255, // baris 0
            3, 0, 0, 255, 4, 0, 0, 255, // baris 1
        ];
        let fh = flip_rgba_bytes(2, 2, &src, true, false);
        assert_eq!((fh[0], fh[4], fh[8], fh[12]), (2, 1, 4, 3));

        let fv = flip_rgba_bytes(2, 2, &src, false, true);
        assert_eq!((fv[0], fv[4], fv[8], fv[12]), (3, 4, 1, 2));

        let fhv = flip_rgba_bytes(2, 2, &src, true, true);
        assert_eq!((fhv[0], fhv[4], fhv[8], fhv[12]), (4, 3, 2, 1));
    }
}
