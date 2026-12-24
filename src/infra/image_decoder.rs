//! Decoder gambar multi-format & pembaca EXIF (`kamadak-exif`) di thread background.
//!
//! Mendukung decode native `image` crate (JPEG, PNG, WebP, GIF, BMP, TIFF, ICO, HDR, EXR, AVIF)
//! dan JPEG XL (`.jxl`) via `jxl-oxide`, beserta orientasi EXIF otomatis (tag 1–8). Format yang
//! memerlukan decoder tambahan (HEIC/HEIF/RAW/PSD) mengembalikan `ImageError::UnsupportedFormat`
//! secara rapi tanpa crash.

use std::{
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use exif::{In, Reader, Tag};
use image::{DynamicImage, GenericImageView, ImageReader};

use crate::domain::{
    image::{ExifSummary, ImageError, ImageMetadata},
    media_kind::{MediaKind, classify_path},
};

const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_DISPLAY_EDGE: u32 = 4096;

pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba_bytes: Vec<u8>,
    pub metadata: ImageMetadata,
}

pub fn decode_image_file(path: &Path) -> Result<DecodedImage, ImageError> {
    if !path.is_file() {
        return Err(ImageError::NotFound(path.display().to_string()));
    }
    let meta = fs::metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            ImageError::PermissionDenied(path.display().to_string())
        } else {
            ImageError::DecodeFailed(err.to_string())
        }
    })?;
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge {
            path: path.display().to_string(),
            bytes: meta.len(),
        });
    }

    let exif = read_exif_summary(path);
    let orientation = exif.as_ref().map_or(1, |e| e.orientation);

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "cr2" | "nef" | "arw" | "dng" | "psd") {
        return Err(ImageError::UnsupportedFormat(format!(
            "format .{ext} belum didukung secara langsung"
        )));
    }

    let img = if ext == "jxl" {
        decode_jxl_image(path)?
    } else if matches!(ext.as_str(), "heic" | "heif") {
        decode_heic_via_ffmpeg(path, &ext)?
    } else {
        ImageReader::open(path)
            .map_err(|err| ImageError::DecodeFailed(err.to_string()))?
            .with_guessed_format()
            .map_err(|err| ImageError::DecodeFailed(err.to_string()))?
            .decode()
            .map_err(|err| ImageError::DecodeFailed(err.to_string()))?
    };

    let oriented = apply_exif_orientation(img, orientation);
    let (orig_w, orig_h) = oriented.dimensions();
    let display_img = if orig_w > MAX_DISPLAY_EDGE || orig_h > MAX_DISPLAY_EDGE {
        oriented.thumbnail(MAX_DISPLAY_EDGE, MAX_DISPLAY_EDGE)
    } else {
        oriented
    };
    let rgba = display_img.to_rgba8();
    let (w, h) = rgba.dimensions();

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Gambar")
        .to_string();
    let format_label = ext.to_ascii_uppercase();

    Ok(DecodedImage {
        width: w,
        height: h,
        rgba_bytes: rgba.into_raw(),
        metadata: ImageMetadata {
            path: path.to_path_buf(),
            file_name,
            format_label,
            width: orig_w,
            height: orig_h,
            file_size_bytes: meta.len(),
            color_space: "RGBA8 / sRGB".into(),
            exif,
        },
    })
}

/// Membuat thumbnail RGBA kecil secara aman di thread background untuk strip `Filmstrip`.
#[must_use]
pub fn decode_thumbnail_rgba(path: &Path, max_edge: u32) -> Option<(u32, u32, Vec<u8>)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "cr2" | "nef" | "arw" | "dng" | "psd" | "svg") {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if meta.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let img = if ext == "jxl" {
        decode_jxl_image(path).ok()?
    } else if matches!(ext.as_str(), "heic" | "heif") {
        decode_heic_via_ffmpeg(path, &ext).ok()?
    } else {
        ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?
    };
    let orientation = read_exif_summary(path).map_or(1, |e| e.orientation);
    let oriented = apply_exif_orientation(img, orientation);
    let thumb = oriented.thumbnail(max_edge.max(16), max_edge.max(16));
    let rgba = thumb.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, rgba.into_raw()))
}

/// Memindai seluruh berkas gambar di folder yang sama dengan `active_path`.
#[must_use]
pub fn scan_sibling_images(active_path: &Path) -> Vec<PathBuf> {
    let Some(dir) = active_path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && classify_path(p) == MediaKind::Image)
        .collect()
}

fn decode_jxl_image(path: &Path) -> Result<DynamicImage, ImageError> {
    let file = File::open(path).map_err(|err| ImageError::DecodeFailed(err.to_string()))?;
    let decoder = jxl_oxide::integration::JxlDecoder::new(BufReader::new(file))
        .map_err(|err| ImageError::DecodeFailed(format!("JXL: {err}")))?;
    DynamicImage::from_decoder(decoder)
        .map_err(|err| ImageError::DecodeFailed(format!("JXL: {err}")))
}

fn decode_heic_via_ffmpeg(path: &Path, ext: &str) -> Result<DynamicImage, ImageError> {
    let paths = super::ffmpeg::locate_ffmpeg_paths(None).map_err(|_| {
        ImageError::UnsupportedFormat(format!(
            "format .{ext} memerlukan binary ffmpeg di vendor/ffmpeg atau PATH"
        ))
    })?;
    let mut cmd = Command::new(&paths.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    super::ffmpeg::configure_command(&mut cmd, true);

    let out = cmd
        .output()
        .map_err(|err| ImageError::DecodeFailed(format!("HEIC/FFmpeg: {err}")))?;
    if !out.status.success() || out.stdout.is_empty() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let detail = if msg.is_empty() {
            "gagal men-decode berkas HEIC/HEIF".into()
        } else {
            msg
        };
        return Err(ImageError::DecodeFailed(detail));
    }
    image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)
        .map_err(|err| ImageError::DecodeFailed(format!("HEIC/PNG: {err}")))
}

fn read_exif_summary(path: &Path) -> Option<ExifSummary> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let exif = Reader::new().read_from_container(&mut reader).ok()?;

    let field_str = |tag: Tag| -> String {
        exif.get_field(tag, In::PRIMARY)
            .map(|f| f.display_value().with_unit(&exif).to_string())
            .unwrap_or_default()
    };

    let orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);

    let make = field_str(Tag::Make);
    let model = field_str(Tag::Model);
    let camera = [make, model]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");

    Some(ExifSummary {
        orientation,
        camera,
        lens: field_str(Tag::LensModel),
        iso: field_str(Tag::PhotographicSensitivity),
        shutter: field_str(Tag::ExposureTime),
        aperture: field_str(Tag::FNumber),
        taken_at: field_str(Tag::DateTimeOriginal),
        gps: field_str(Tag::GPSLatitude),
    })
}

fn apply_exif_orientation(img: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_clear_error_on_missing_or_corrupt_file() {
        let missing = Path::new("tidak_ada_sama_sekali.png");
        assert!(matches!(
            decode_image_file(missing),
            Err(ImageError::NotFound(_))
        ));

        let temp = std::env::temp_dir().join(format!("mplay_corrupt_{}.png", std::process::id()));
        fs::write(&temp, b"bukan file png valid").unwrap();
        assert!(matches!(
            decode_image_file(&temp),
            Err(ImageError::DecodeFailed(_))
        ));
        let _ = fs::remove_file(&temp);
    }

    #[test]
    fn applies_all_eight_exif_orientations() {
        use image::Rgba;
        // Buat gambar asimetris 4x2 dengan 4 warna sudut berbeda.
        let mut base = image::RgbaImage::new(4, 2);
        base.put_pixel(0, 0, Rgba([255, 0, 0, 255])); // TL merah
        base.put_pixel(3, 0, Rgba([0, 255, 0, 255])); // TR hijau
        base.put_pixel(0, 1, Rgba([0, 0, 255, 255])); // BL biru
        base.put_pixel(3, 1, Rgba([255, 255, 0, 255])); // BR kuning
        let src = DynamicImage::ImageRgba8(base);

        let red = Rgba([255, 0, 0, 255]);
        let green = Rgba([0, 255, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        let yellow = Rgba([255, 255, 0, 255]);

        let cases: &[(u32, u32, u32, Rgba<u8>)] = &[
            (1, 4, 2, red),
            (2, 4, 2, green),
            (3, 4, 2, yellow),
            (4, 4, 2, blue),
            (5, 2, 4, red),
            (6, 2, 4, blue),
            (7, 2, 4, yellow),
            (8, 2, 4, green),
        ];
        for &(tag, exp_w, exp_h, exp_tl) in cases {
            let out = apply_exif_orientation(src.clone(), tag);
            assert_eq!(out.dimensions(), (exp_w, exp_h), "tag={tag}");
            assert_eq!(out.get_pixel(0, 0), exp_tl, "tag={tag} pixel(0,0)");
        }
    }

    #[test]
    fn decodes_multiple_image_formats_and_rejects_heic_cleanly() {
        let dir = std::env::temp_dir().join(format!("mplay_img_formats_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let sample = DynamicImage::new_rgba8(8, 6);
        let formats = [
            ("png", image::ImageFormat::Png),
            ("jpg", image::ImageFormat::Jpeg),
            ("webp", image::ImageFormat::WebP),
            ("gif", image::ImageFormat::Gif),
            ("bmp", image::ImageFormat::Bmp),
            ("tiff", image::ImageFormat::Tiff),
            ("ico", image::ImageFormat::Ico),
        ];
        for (ext, fmt) in formats {
            let p = dir.join(format!("test.{ext}"));
            sample.save_with_format(&p, fmt).unwrap();
            let decoded = decode_image_file(&p).unwrap();
            assert_eq!((decoded.width, decoded.height), (8, 6), "ext={ext}");
        }

        let heic = dir.join("sample.heic");
        fs::write(&heic, b"fake").unwrap();
        assert!(matches!(
            decode_image_file(&heic),
            Err(ImageError::DecodeFailed(_) | ImageError::UnsupportedFormat(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
