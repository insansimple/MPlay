//! Pipeline cetak & ekspor PDF untuk berkas gambar (termasuk `.svg`, `.psd`, `.jxl`, `.avif`).

use std::{fs, path::Path};

use image::RgbaImage;

use crate::domain::{
    document::Rotation,
    print::{PrintError, PrintJobConfig},
};
use crate::infra::{image_decoder, markdown_renderer::svg::rasterize_svg_str};

use super::{
    RenderedPrintPage,
    canvas::{apply_rotation_and_flip, compose_content_onto_paper},
};

const SCREEN_BASELINE_DPI: u32 = 96;

pub fn render_image_print_page(
    path: &Path,
    rotation: Rotation,
    flip_h: bool,
    flip_v: bool,
    config: &PrintJobConfig,
    dpi: u32,
) -> Result<RenderedPrintPage, PrintError> {
    let rgba = load_image_rgba(path, dpi)?;
    let transformed = apply_rotation_and_flip(rgba, rotation, flip_h, flip_v);
    let title = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Gambar");
    compose_content_onto_paper(transformed, SCREEN_BASELINE_DPI, dpi, config, title, 1, 1)
}

fn load_image_rgba(path: &Path, dpi: u32) -> Result<RgbaImage, PrintError> {
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        let xml = fs::read_to_string(path)
            .map_err(|err| PrintError::RenderFailed(format!("gagal membaca SVG: {err}")))?;
        let target_edge = (dpi * 10).clamp(640, 2400);
        let ras = rasterize_svg_str(&xml, target_edge).map_err(PrintError::RenderFailed)?;
        return RgbaImage::from_raw(ras.width, ras.height, ras.rgba)
            .ok_or_else(|| PrintError::RenderFailed("buffer raster SVG tidak valid".into()));
    }

    let decoded = image_decoder::decode_image_file(path)
        .map_err(|err| PrintError::RenderFailed(err.to_string()))?;
    RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba_bytes)
        .ok_or_else(|| PrintError::RenderFailed("buffer gambar hasil dekode tidak valid".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_rotated_and_flipped_image_onto_paper() {
        let tmp = std::env::temp_dir().join("mplay_test_img_print.png");
        let img = image::RgbaImage::from_pixel(120, 60, image::Rgba([30, 120, 220, 255]));
        img.save(&tmp).unwrap();

        let cfg = PrintJobConfig::for_source(crate::domain::print::PrintSourceKind::Image);
        let page = render_image_print_page(&tmp, Rotation::Deg90, true, false, &cfg, 110).unwrap();
        assert_eq!(page.real_page_number, 1);
        assert!(page.width > 100 && page.height > 100);
        assert_eq!(page.rgba.len(), (page.width * page.height * 4) as usize);
        let _ = fs::remove_file(&tmp);
    }
}
