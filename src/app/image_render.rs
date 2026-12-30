//! Penyajian frame gambar (raster/SVG), metadata EXIF, transform flip, dan pencatatan riwayat.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::Sender},
    time::{SystemTime, UNIX_EPOCH},
};

use slint::{Image, SharedPixelBuffer};

use crate::{
    domain::{
        i18n,
        image::{ImageMetadata, format_file_size},
        storage::{HistoryRepository, MediaHistoryEntry, MediaType},
    },
    infra::{image_decoder::DecodedImage, storage::StorageJob},
    ui::{ImageMetaUi, MainWindow, StatusTone, VideoViewState},
};

use super::shell;

pub(super) type RgbaSlot = Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>;

pub(super) fn apply_decoded_to_ui(win: &MainWindow, rgba_slot: &RgbaSlot, decoded: DecodedImage) {
    let buf =
        SharedPixelBuffer::clone_from_slice(&decoded.rgba_bytes, decoded.width, decoded.height);
    if let Ok(mut g) = rgba_slot.lock() {
        *g = Some((decoded.width, decoded.height, decoded.rgba_bytes));
    }
    win.set_image_display(Image::from_rgba8(buf));
    win.set_image_meta(to_meta_ui(&decoded.metadata));
    win.set_image_view_state(VideoViewState::Active);
    shell::set_status(win, i18n::tr("Siap", "Ready"), StatusTone::Ok);
}

pub(super) fn load_svg_on_ui(
    weak: slint::Weak<MainWindow>,
    target: PathBuf,
    storage_tx: Option<Sender<StorageJob>>,
) {
    let meta = ImageMetadata {
        path: target.clone(),
        file_name: target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("SVG")
            .into(),
        format_label: "SVG".into(),
        color_space: i18n::tr("Vektor", "Vector").into(),
        ..ImageMetadata::default()
    };
    let dispatch = slint::invoke_from_event_loop(move || {
        let Some(win) = weak.upgrade() else {
            return;
        };
        match Image::load_from_path(&target) {
            Ok(img) => {
                save_image_history(storage_tx.as_ref(), &target, &meta.file_name);
                win.set_image_display(img);
                win.set_image_meta(to_meta_ui(&meta));
                win.set_image_view_state(VideoViewState::Active);
                shell::set_status(&win, i18n::tr("Siap", "Ready"), StatusTone::Ok);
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

pub(super) fn reapply_flipped_image(
    win: &MainWindow,
    rgba_slot: &RgbaSlot,
    flip_h: bool,
    flip_v: bool,
) {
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
pub(super) fn flip_rgba_bytes(
    width: u32,
    height: u32,
    src: &[u8],
    flip_h: bool,
    flip_v: bool,
) -> Vec<u8> {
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

#[must_use]
pub(super) fn build_image_history_entry(
    path: &Path,
    file_name: &str,
    ts: i64,
) -> MediaHistoryEntry {
    let title = if file_name.trim().is_empty() {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Gambar")
            .to_string()
    } else {
        file_name.to_string()
    };
    MediaHistoryEntry {
        path_or_url: path.to_string_lossy().into_owned(),
        media_type: MediaType::Image,
        title,
        last_position_ms: 0,
        duration_ms: 0,
        play_count: 1,
        last_played_at: ts,
    }
}

pub(super) fn save_image_history(tx: Option<&Sender<StorageJob>>, path: &Path, file_name: &str) {
    let Some(tx) = tx else { return };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let entry = build_image_history_entry(path, file_name, ts);
    if let Err(err) = tx.send(Box::new(move |db| {
        if let Err(db_err) = db.upsert_entry(&entry) {
            tracing::warn!(error = %db_err, "gagal menyimpan riwayat gambar");
        }
    })) {
        tracing::warn!(error = %err, "gagal mengirim tugas simpan riwayat gambar");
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

    #[test]
    fn builds_image_history_entry_with_fallback_title() {
        let e = build_image_history_entry(Path::new("D:\\Foto\\Sunset.png"), "", 123);
        assert_eq!(e.media_type, MediaType::Image);
        assert_eq!(e.title, "Sunset.png");
        assert_eq!(e.last_played_at, 123);
    }
}
