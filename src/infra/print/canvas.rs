//! Pembantu kanvas kertas cetak bersama: komposisi gambar RGBA di atas kertas putih,
//! penskalaan cepat, dan stempel header/footer opsional berbasis SVG `resvg`.

use image::{
    DynamicImage, ImageBuffer, Rgba, RgbaImage,
    imageops::{self, FilterType},
};

use crate::domain::{
    document::Rotation,
    print::{
        ContentBoxInput, PaperSize, PrintError, PrintFitMode, PrintJobConfig,
        compute_content_box_px, effective_is_landscape, margin_px, paper_canvas_px,
    },
};
use crate::infra::markdown_renderer::svg::{rasterize_svg_exact, xml_escape};

use super::RenderedPrintPage;

pub(crate) fn paper_pt_with_orientation(paper: PaperSize, landscape: bool) -> (f64, f64) {
    let (w, h) = paper.dimensions_pt();
    if landscape { (h, w) } else { (w, h) }
}

pub(crate) fn apply_rotation_and_flip(
    rgba: RgbaImage,
    rotation: Rotation,
    flip_h: bool,
    flip_v: bool,
) -> RgbaImage {
    let mut img = DynamicImage::ImageRgba8(rgba);
    img = match rotation {
        Rotation::Deg0 => img,
        Rotation::Deg90 => img.rotate90(),
        Rotation::Deg180 => img.rotate180(),
        Rotation::Deg270 => img.rotate270(),
    };
    if flip_h {
        img = img.fliph();
    }
    if flip_v {
        img = img.flipv();
    }
    img.to_rgba8()
}

pub(crate) fn compose_content_onto_paper(
    src_rgba: RgbaImage,
    src_dpi: u32,
    dpi: u32,
    config: &PrintJobConfig,
    header_title: &str,
    real_page_number: usize,
    total_pages: usize,
) -> Result<RenderedPrintPage, PrintError> {
    let (sw, sh) = src_rgba.dimensions();
    if sw == 0 || sh == 0 {
        return Err(PrintError::RenderFailed(
            "dimensi konten cetak bernilai nol".into(),
        ));
    }

    let landscape = effective_is_landscape(config.orientation, f64::from(sw), f64::from(sh));
    let (cw, ch) = paper_canvas_px(config.paper_size, landscape, dpi);
    let margin = margin_px(config.margin_preset, dpi);
    let (x, y, dst_w, dst_h) = compute_content_box_px(ContentBoxInput {
        canvas_w: cw,
        canvas_h: ch,
        margin,
        src_w: sw,
        src_h: sh,
        fit: config.fit_mode,
        src_dpi,
        print_dpi: dpi,
    });

    let filter = if config.fit_mode == PrintFitMode::ActualSize && dst_w == sw && dst_h == sh {
        FilterType::Triangle
    } else {
        FilterType::CatmullRom
    };
    let scaled = if dst_w == sw && dst_h == sh {
        src_rgba
    } else {
        imageops::resize(&src_rgba, dst_w.max(1), dst_h.max(1), filter)
    };

    let mut canvas: RgbaImage = ImageBuffer::from_pixel(cw, ch, Rgba([255, 255, 255, 255]));
    blit_alpha(&mut canvas, &scaled, x, y);

    if config.include_header_footer {
        stamp_header_footer(
            &mut canvas,
            dpi,
            margin,
            header_title,
            real_page_number,
            total_pages,
        );
    }

    let (paper_w_pt, paper_h_pt) = paper_pt_with_orientation(config.paper_size, landscape);
    Ok(RenderedPrintPage {
        real_page_number,
        width: cw,
        height: ch,
        rgba: canvas.into_raw(),
        paper_w_pt,
        paper_h_pt,
    })
}

pub(crate) fn blit_alpha(dst: &mut RgbaImage, src: &RgbaImage, ox: i32, oy: i32) {
    let (dw, dh) = dst.dimensions();
    let (sw, sh) = src.dimensions();
    for sy in 0..sh {
        let dy_i = oy + sy as i32;
        if dy_i < 0 || dy_i >= dh as i32 {
            continue;
        }
        let dy = dy_i as u32;
        for sx in 0..sw {
            let dx_i = ox + sx as i32;
            if dx_i < 0 || dx_i >= dw as i32 {
                continue;
            }
            let dx = dx_i as u32;
            let sp = src.get_pixel(sx, sy);
            let a = u16::from(sp[3]);
            if a == 0 {
                continue;
            }
            if a == 255 {
                dst.put_pixel(dx, dy, *sp);
                continue;
            }
            let dp = dst.get_pixel_mut(dx, dy);
            let inv = 255 - a;
            dp[0] = ((u16::from(sp[0]) * a + u16::from(dp[0]) * inv) / 255) as u8;
            dp[1] = ((u16::from(sp[1]) * a + u16::from(dp[1]) * inv) / 255) as u8;
            dp[2] = ((u16::from(sp[2]) * a + u16::from(dp[2]) * inv) / 255) as u8;
            dp[3] = 255;
        }
    }
}

fn stamp_header_footer(
    canvas: &mut RgbaImage,
    dpi: u32,
    margin: u32,
    title: &str,
    page_num: usize,
    total_pages: usize,
) {
    let (cw, ch) = canvas.dimensions();
    let bar_h = (dpi / 4).max(20);
    let pad = margin.max(bar_h / 2).min(cw / 4);
    let font_px = (bar_h as f64 * 0.48).clamp(9.0, 26.0);
    let y_base = (bar_h as f64 * 0.72).round();
    let escaped = xml_escape(title);
    let right_txt = format!("Halaman {page_num} / {total_pages}");
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{cw}" height="{bar_h}">
            <text x="{pad}" y="{y_base}" fill="#475569" font-family="IBM Plex Sans" font-size="{font_px}">{escaped}</text>
            <text x="{rx}" y="{y_base}" text-anchor="end" fill="#475569" font-family="IBM Plex Sans" font-size="{font_px}">{right_txt}</text>
        </svg>"##,
        rx = cw.saturating_sub(pad),
    );
    if let Ok(bar) = rasterize_svg_exact(&svg, cw, bar_h)
        && let Some(patch) = RgbaImage::from_raw(bar.width, bar.height, bar.rgba)
    {
        let oy = i32::try_from(ch.saturating_sub(bar_h + 2)).unwrap_or(0);
        blit_alpha(canvas, &patch, 0, oy);
    }
}
