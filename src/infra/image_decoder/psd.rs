//! Decoder berkas Adobe Photoshop (`.psd`) pure Rust via `zune-psd`
//! dengan fallback FFmpeg jika tersedia untuk kompresi/mode warna khusus.

use std::{fs::File, io::BufReader, path::Path};

use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage};
use zune_core::{colorspace::ColorSpace, options::DecoderOptions, result::DecodingResult};
use zune_psd::PSDDecoder;

use crate::domain::image::ImageError;

const MAX_PSD_DIMENSION: usize = 32_768;

/// Men-decode berkas `.psd` dari disk menjadi `DynamicImage`.
pub(super) fn decode_psd_image(path: &Path) -> Result<DynamicImage, ImageError> {
    match decode_psd_native(path) {
        Ok(img) => Ok(img),
        Err(native_err) => {
            if let Ok(img) = super::decode_via_ffmpeg(path, "psd") {
                return Ok(img);
            }
            Err(ImageError::DecodeFailed(format!("PSD: {native_err}")))
        }
    }
}

fn decode_psd_native(path: &Path) -> Result<DynamicImage, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let opts = DecoderOptions::default()
        .set_max_width(MAX_PSD_DIMENSION)
        .set_max_height(MAX_PSD_DIMENSION);
    let mut decoder = PSDDecoder::new_with_options(BufReader::new(file), opts);
    let result = decoder.decode().map_err(|err| format!("{err:?}"))?;

    let (w, h) = decoder
        .dimensions()
        .ok_or_else(|| "dimensi PSD tidak terbaca".to_string())?;
    let width = u32::try_from(w).map_err(|_| "lebar PSD melebihi batas u32".to_string())?;
    let height = u32::try_from(h).map_err(|_| "tinggi PSD melebihi batas u32".to_string())?;
    let cs = decoder
        .colorspace()
        .ok_or_else(|| "mode warna PSD tidak dikenali".to_string())?;

    let bytes = to_u8_samples(result)?;
    build_dynamic_image(cs, width, height, bytes)
}

fn to_u8_samples(result: DecodingResult) -> Result<Vec<u8>, String> {
    match result {
        DecodingResult::U8(buf) => Ok(buf),
        DecodingResult::U16(buf) => Ok(buf.into_iter().map(|s| (s >> 8) as u8).collect()),
        _ => Err("kedalaman bit PSD tidak didukung".into()),
    }
}

fn build_dynamic_image(
    cs: ColorSpace,
    width: u32,
    height: u32,
    bytes: Vec<u8>,
) -> Result<DynamicImage, String> {
    let err_buf = || "ukuran buffer piksel PSD tidak sesuai dimensi".to_string();
    match cs {
        ColorSpace::RGBA => RgbaImage::from_raw(width, height, bytes)
            .map(DynamicImage::ImageRgba8)
            .ok_or_else(err_buf),
        ColorSpace::RGB => RgbImage::from_raw(width, height, bytes)
            .map(DynamicImage::ImageRgb8)
            .ok_or_else(err_buf),
        ColorSpace::Luma => GrayImage::from_raw(width, height, bytes)
            .map(DynamicImage::ImageLuma8)
            .ok_or_else(err_buf),
        ColorSpace::LumaA => GrayAlphaImage::from_raw(width, height, bytes)
            .map(DynamicImage::ImageLumaA8)
            .ok_or_else(err_buf),
        ColorSpace::CMYK => {
            let rgb = cmyk_inverted_to_rgb(&bytes);
            RgbImage::from_raw(width, height, rgb)
                .map(DynamicImage::ImageRgb8)
                .ok_or_else(err_buf)
        }
        other => Err(format!("mode warna PSD {other:?} belum didukung")),
    }
}

// Data CMYK pada berkas Photoshop PSD tersimpan terbalik (255 = 0% tinta, 0 = 100% tinta).
fn cmyk_inverted_to_rgb(cmyk: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((cmyk.len() / 4) * 3);
    for px in cmyk.as_chunks::<4>().0 {
        let k = u16::from(px[3]);
        rgb.push(((u16::from(px[0]) * k) / 255) as u8);
        rgb.push(((u16::from(px[1]) * k) / 255) as u8);
        rgb.push(((u16::from(px[2]) * k) / 255) as u8);
    }
    rgb
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::{GenericImageView, Rgba};

    use super::*;

    fn build_uncompressed_psd(
        width: u32,
        height: u32,
        channels: u16,
        color_mode: u16,
        planar_planes: &[&[u8]],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"8BPS");
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        out.extend_from_slice(&channels.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&8u16.to_be_bytes());
        out.extend_from_slice(&color_mode.to_be_bytes());
        // Panjang Mode Data, Image Resources, Layer & Mask Information (semua 0).
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        // Compression = 0 (Raw)
        out.extend_from_slice(&0u16.to_be_bytes());
        for plane in planar_planes {
            out.extend_from_slice(plane);
        }
        out
    }

    #[test]
    fn decodes_rgb_grayscale_and_cmyk_psd_files() {
        let dir = std::env::temp_dir().join(format!("mplay_psd_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // RGB 2x1: piksel kiri merah (255,0,0), piksel kanan biru (0,0,255)
        let rgb_path = dir.join("sample_rgb.psd");
        let rgb_bytes = build_uncompressed_psd(2, 1, 3, 3, &[&[255, 0], &[0, 0], &[0, 255]]);
        fs::write(&rgb_path, rgb_bytes).unwrap();
        let rgb_img = decode_psd_image(&rgb_path).unwrap();
        assert_eq!(rgb_img.dimensions(), (2, 1));
        assert_eq!(rgb_img.get_pixel(0, 0), Rgba([255, 0, 0, 255]));
        assert_eq!(rgb_img.get_pixel(1, 0), Rgba([0, 0, 255, 255]));

        // Grayscale 2x1
        let gray_path = dir.join("sample_gray.psd");
        let gray_bytes = build_uncompressed_psd(2, 1, 1, 1, &[&[10, 220]]);
        fs::write(&gray_path, gray_bytes).unwrap();
        let gray_img = decode_psd_image(&gray_path).unwrap();
        assert_eq!(gray_img.dimensions(), (2, 1));
        assert_eq!(gray_img.get_pixel(0, 0), Rgba([10, 10, 10, 255]));

        // CMYK 2x1: putih (255,255,255,255) & cyan murni (0,255,255,255)
        let cmyk_path = dir.join("sample_cmyk.psd");
        let cmyk_bytes = build_uncompressed_psd(
            2,
            1,
            4,
            4,
            &[&[255, 0], &[255, 255], &[255, 255], &[255, 255]],
        );
        fs::write(&cmyk_path, cmyk_bytes).unwrap();
        let cmyk_img = decode_psd_image(&cmyk_path).unwrap();
        assert_eq!(cmyk_img.dimensions(), (2, 1));
        assert_eq!(cmyk_img.get_pixel(0, 0), Rgba([255, 255, 255, 255]));
        assert_eq!(cmyk_img.get_pixel(1, 0), Rgba([0, 255, 255, 255]));

        // Korup
        let bad_path = dir.join("broken.psd");
        fs::write(&bad_path, b"not a psd").unwrap();
        assert!(matches!(
            decode_psd_image(&bad_path),
            Err(ImageError::DecodeFailed(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
