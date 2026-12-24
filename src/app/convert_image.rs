//! Konversi gambar native Rust (`image` crate + `jxl-oxide` + fallback HEIC FFmpeg)
//! agar sumber `.jxl`, `.heic`, `.avif`, dll. dapat dikonversi tanpa bergantung pada `libjxl` FFmpeg.

use std::{
    fs::{self, File},
    io::BufWriter,
    path::Path,
};

use image::{DynamicImage, ImageFormat, RgbaImage, codecs::jpeg::JpegEncoder};

use crate::infra::image_decoder;

pub fn convert_image_to_file(
    input_path: &Path,
    part_path: &Path,
    final_path: &Path,
    target_ext: &str,
    quality: Option<u8>,
) -> Result<(), String> {
    let decoded = image_decoder::decode_image_file(input_path).map_err(|e| e.to_string())?;
    let rgba = RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba_bytes)
        .ok_or_else(|| "buffer RGBA gambar tidak valid".to_string())?;
    let img = DynamicImage::ImageRgba8(rgba);

    let ext = target_ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let file = File::create(part_path).map_err(|e| format!("gagal membuat .part: {e}"))?;
    let mut writer = BufWriter::new(file);

    let write_res = match ext.as_str() {
        "jpg" | "jpeg" => {
            let rgb = img.to_rgb8();
            let q = quality.unwrap_or(88).clamp(1, 100);
            let mut enc = JpegEncoder::new_with_quality(&mut writer, q);
            enc.encode_image(&DynamicImage::ImageRgb8(rgb))
                .map_err(|e| format!("encode JPEG gagal: {e}"))
        }
        "png" => img
            .write_to(&mut writer, ImageFormat::Png)
            .map_err(|e| format!("encode PNG gagal: {e}")),
        "webp" => img
            .write_to(&mut writer, ImageFormat::WebP)
            .map_err(|e| format!("encode WebP gagal: {e}")),
        "bmp" => img
            .write_to(&mut writer, ImageFormat::Bmp)
            .map_err(|e| format!("encode BMP gagal: {e}")),
        "tiff" | "tif" => img
            .write_to(&mut writer, ImageFormat::Tiff)
            .map_err(|e| format!("encode TIFF gagal: {e}")),
        "gif" => img
            .write_to(&mut writer, ImageFormat::Gif)
            .map_err(|e| format!("encode GIF gagal: {e}")),
        "avif" => img
            .write_to(&mut writer, ImageFormat::Avif)
            .map_err(|e| format!("encode AVIF gagal: {e}")),
        other => Err(format!("format gambar target belum didukung: .{other}")),
    };

    drop(writer);
    if let Err(err) = write_res {
        let _ = fs::remove_file(part_path);
        return Err(err);
    }

    fs::rename(part_path, final_path)
        .map_err(|e| format!("gagal memindahkan berkas hasil: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_png_to_jpg_png_webp_atomically() {
        let dir = std::env::temp_dir().join(format!("mplay_img_conv_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let src = dir.join("in.png");
        let img = RgbaImage::from_pixel(16, 12, image::Rgba([40, 120, 200, 255]));
        DynamicImage::ImageRgba8(img)
            .save_with_format(&src, ImageFormat::Png)
            .unwrap();

        for ext in ["jpg", "png", "webp", "avif"] {
            let part = dir.join(format!("out.{ext}.part"));
            let final_p = dir.join(format!("out.{ext}"));
            convert_image_to_file(&src, &part, &final_p, ext, Some(85)).unwrap();
            assert!(final_p.is_file(), "target {ext} harus ada");
            assert!(!part.exists(), "file .part {ext} harus sudah di-rename");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
