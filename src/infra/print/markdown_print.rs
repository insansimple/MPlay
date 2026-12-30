//! Tata letak & rasterisasi cetak mode terang untuk dokumen Markdown/Teks (`.md`, `.markdown`, `.txt`).

use std::path::Path;

use image::{RgbaImage, imageops::FilterType};

use crate::domain::print::{PrintError, PrintJobConfig, paper_canvas_px, resolve_page_sequence};
use crate::infra::markdown_renderer::{
    load_markdown_file,
    svg::{rasterize_svg_exact, xml_escape},
};

use super::{
    PrintPlanSummary, RenderedPrintPage,
    canvas::blit_alpha,
    markdown_print_layout::{PaginatedPage, paginate_loaded_markdown},
};

const PT_PER_MM: f64 = 72.0 / 25.4;

pub fn render_markdown_preview(
    path: &Path,
    raw_source_mode: bool,
    load_remote_images: bool,
    config: &PrintJobConfig,
    current_page: usize,
    preview_seq_idx: usize,
    dpi: u32,
) -> Result<(PrintPlanSummary, RenderedPrintPage), PrintError> {
    let loaded = load_markdown_file(path, false, load_remote_images)
        .map_err(|err| PrintError::RenderFailed(err.to_string()))?;
    let (pages, paper_w_pt, paper_h_pt, landscape) =
        paginate_loaded_markdown(&loaded, raw_source_mode, config);
    let total_doc_pages = pages.len().max(1);
    let sequence = resolve_page_sequence(
        config.range_mode,
        &config.custom_range,
        current_page,
        total_doc_pages,
        config.reverse_order,
    )?;

    let idx = preview_seq_idx.min(sequence.len().saturating_sub(1));
    let real_page = sequence[idx];
    let rendered = rasterize_paginated_page(RasterPageCtx {
        page: &pages[real_page - 1],
        real_page,
        total_doc_pages,
        file_name: &loaded.metadata.file_name,
        paper_w_pt,
        paper_h_pt,
        landscape,
        config,
        dpi,
    })?;

    Ok((
        PrintPlanSummary {
            sequence,
            total_doc_pages,
        },
        rendered,
    ))
}

pub fn render_markdown_all<F>(
    path: &Path,
    raw_source_mode: bool,
    load_remote_images: bool,
    config: &PrintJobConfig,
    current_page: usize,
    dpi: u32,
    mut on_progress: F,
) -> Result<Vec<RenderedPrintPage>, PrintError>
where
    F: FnMut(usize, usize),
{
    let loaded = load_markdown_file(path, false, load_remote_images)
        .map_err(|err| PrintError::RenderFailed(err.to_string()))?;
    let (pages, paper_w_pt, paper_h_pt, landscape) =
        paginate_loaded_markdown(&loaded, raw_source_mode, config);
    let total_doc_pages = pages.len().max(1);
    let sequence = resolve_page_sequence(
        config.range_mode,
        &config.custom_range,
        current_page,
        total_doc_pages,
        config.reverse_order,
    )?;

    let total_jobs = sequence.len();
    let mut out = Vec::with_capacity(total_jobs);
    for (i, &real_page) in sequence.iter().enumerate() {
        on_progress(i, total_jobs);
        out.push(rasterize_paginated_page(RasterPageCtx {
            page: &pages[real_page - 1],
            real_page,
            total_doc_pages,
            file_name: &loaded.metadata.file_name,
            paper_w_pt,
            paper_h_pt,
            landscape,
            config,
            dpi,
        })?);
        on_progress(i + 1, total_jobs);
    }
    Ok(out)
}

struct RasterPageCtx<'a> {
    page: &'a PaginatedPage,
    real_page: usize,
    total_doc_pages: usize,
    file_name: &'a str,
    paper_w_pt: f64,
    paper_h_pt: f64,
    landscape: bool,
    config: &'a PrintJobConfig,
    dpi: u32,
}

fn rasterize_paginated_page(ctx: RasterPageCtx<'_>) -> Result<RenderedPrintPage, PrintError> {
    let RasterPageCtx {
        page,
        real_page,
        total_doc_pages,
        file_name,
        paper_w_pt,
        paper_h_pt,
        landscape,
        config,
        dpi,
    } = ctx;
    let (cw, ch) = paper_canvas_px(config.paper_size, landscape, dpi);
    let mut footer_svg = String::new();
    if config.include_header_footer {
        let m = (config.margin_preset.margin_mm() * PT_PER_MM).max(12.0);
        let y_ft = paper_h_pt - (m * 0.5).max(8.0);
        let esc_name = xml_escape(file_name);
        footer_svg = format!(
            r##"<text x="{m:.1}" y="{y_ft:.1}" fill="#64748B" font-family="IBM Plex Sans" font-size="8.5">{esc_name}</text>
            <text x="{:.1}" y="{y_ft:.1}" text-anchor="end" fill="#64748B" font-family="IBM Plex Sans" font-size="8.5">Halaman {real_page} / {total_doc_pages}</text>"##,
            paper_w_pt - m
        );
    }

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{paper_w_pt:.2}" height="{paper_h_pt:.2}" viewBox="0 0 {paper_w_pt:.2} {paper_h_pt:.2}">
            <rect x="0" y="0" width="{paper_w_pt:.2}" height="{paper_h_pt:.2}" fill="#FFFFFF"/>
            {body}
            {footer_svg}
        </svg>"##,
        body = page.svg_body,
    );
    let ras = rasterize_svg_exact(&svg, cw, ch).map_err(PrintError::RenderFailed)?;
    let mut canvas = RgbaImage::from_raw(ras.width, ras.height, ras.rgba)
        .ok_or_else(|| PrintError::RenderFailed("buffer halaman Markdown tidak valid".into()))?;

    let scale_x = f64::from(cw) / paper_w_pt.max(1.0);
    let scale_y = f64::from(ch) / paper_h_pt.max(1.0);
    for patch in &page.patches {
        let Some(src) = RgbaImage::from_raw(
            patch.asset.width,
            patch.asset.height,
            patch.asset.rgba.clone(),
        ) else {
            continue;
        };
        let dw = (patch.w_pt * scale_x).round().max(1.0) as u32;
        let dh = (patch.h_pt * scale_y).round().max(1.0) as u32;
        let scaled = image::imageops::resize(&src, dw, dh, FilterType::CatmullRom);
        let ox = (patch.x_pt * scale_x).round() as i32;
        let oy = (patch.y_pt * scale_y).round() as i32;
        blit_alpha(&mut canvas, &scaled, ox, oy);
    }

    Ok(RenderedPrintPage {
        real_page_number: real_page,
        width: cw,
        height: ch,
        rgba: canvas.into_raw(),
        paper_w_pt,
        paper_h_pt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::print::{PrintPageRangeMode, PrintSourceKind};

    #[test]
    fn paginates_multipage_markdown_and_supports_reverse_order() {
        let tmp = std::env::temp_dir().join("mplay_test_md_print.md");
        let mut md = String::from("# Dokumen Uji Cetak\n\n");
        for i in 1..=70 {
            md.push_str(&format!(
                "Paragraf nomor {i} berisi teks cukup panjang untuk menguji pembungkus baris dan pemecahan halaman cetak MPlay secara otomatis.\n\n"
            ));
        }
        std::fs::write(&tmp, md).unwrap();

        let mut cfg = PrintJobConfig::for_source(PrintSourceKind::Markdown);
        cfg.reverse_order = true;
        cfg.range_mode = PrintPageRangeMode::All;

        let (summary, preview) =
            render_markdown_preview(&tmp, false, false, &cfg, 1, 0, 96).unwrap();
        assert!(summary.total_doc_pages >= 2);
        assert_eq!(
            summary.sequence.first().copied(),
            Some(summary.total_doc_pages)
        );
        assert_eq!(summary.sequence.last().copied(), Some(1));
        assert_eq!(preview.real_page_number, summary.total_doc_pages);

        cfg.range_mode = PrintPageRangeMode::Custom;
        cfg.custom_range = "1-2".into();
        let exported = render_markdown_all(&tmp, false, false, &cfg, 1, 96, |_, _| {}).unwrap();
        assert_eq!(exported.len(), 2);
        assert_eq!(exported[0].real_page_number, 2);
        assert_eq!(exported[1].real_page_number, 1);

        let _ = std::fs::remove_file(&tmp);
    }
}
