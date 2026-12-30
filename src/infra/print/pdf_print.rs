//! Pipeline cetak untuk dokumen PDF: meraster rentang halaman terpilih (normal / reverse)
//! pada DPI pratinjau atau 300 DPI cetak mengikuti rotasi aktif viewer.

use std::path::Path;

use hayro::RenderCache;
use image::RgbaImage;

use crate::domain::{
    document::Rotation,
    print::{PrintError, PrintJobConfig, resolve_page_sequence},
};
use crate::infra::pdf_renderer;

use super::{PrintPlanSummary, RenderedPrintPage, canvas::compose_content_onto_paper};

const PDF_PT_DPI: u32 = 72;

pub fn render_pdf_preview(
    path: &Path,
    password: Option<&str>,
    rotation: Rotation,
    config: &PrintJobConfig,
    current_page: usize,
    preview_seq_idx: usize,
    dpi: u32,
) -> Result<(PrintPlanSummary, RenderedPrintPage), PrintError> {
    let loaded = pdf_renderer::open_pdf(path, password)
        .map_err(|err| PrintError::RenderFailed(err.to_string()))?;
    let total_doc_pages = loaded.meta.page_count;
    let sequence = resolve_page_sequence(
        config.range_mode,
        &config.custom_range,
        current_page,
        total_doc_pages,
        config.reverse_order,
    )?;

    let idx = preview_seq_idx.min(sequence.len().saturating_sub(1));
    let real_page = sequence[idx];
    let cache = RenderCache::new();
    let page = render_single_pdf_page(
        &loaded,
        &cache,
        real_page,
        total_doc_pages,
        rotation,
        config,
        dpi,
    )?;
    Ok((
        PrintPlanSummary {
            sequence,
            total_doc_pages,
        },
        page,
    ))
}

pub fn render_pdf_all<F>(
    path: &Path,
    password: Option<&str>,
    rotation: Rotation,
    config: &PrintJobConfig,
    current_page: usize,
    dpi: u32,
    mut on_progress: F,
) -> Result<Vec<RenderedPrintPage>, PrintError>
where
    F: FnMut(usize, usize),
{
    let loaded = pdf_renderer::open_pdf(path, password)
        .map_err(|err| PrintError::RenderFailed(err.to_string()))?;
    let total_doc_pages = loaded.meta.page_count;
    let sequence = resolve_page_sequence(
        config.range_mode,
        &config.custom_range,
        current_page,
        total_doc_pages,
        config.reverse_order,
    )?;

    let cache = RenderCache::new();
    let total_jobs = sequence.len();
    let mut pages = Vec::with_capacity(total_jobs);
    for (i, &real_page) in sequence.iter().enumerate() {
        on_progress(i, total_jobs);
        let p = render_single_pdf_page(
            &loaded,
            &cache,
            real_page,
            total_doc_pages,
            rotation,
            config,
            dpi,
        )?;
        pages.push(p);
        on_progress(i + 1, total_jobs);
    }
    Ok(pages)
}

fn render_single_pdf_page<'a>(
    loaded: &'a pdf_renderer::LoadedPdf,
    cache: &RenderCache<'a>,
    real_page: usize,
    total_doc_pages: usize,
    rotation: Rotation,
    config: &PrintJobConfig,
    dpi: u32,
) -> Result<RenderedPrintPage, PrintError> {
    let scale = (dpi as f32 / PDF_PT_DPI as f32).clamp(1.0, 4.2);
    let rendered = pdf_renderer::render_pdf_page_with_cache(
        pdf_renderer::inner_pdf(loaded),
        cache,
        real_page.saturating_sub(1),
        scale,
        rotation,
    )
    .map_err(|err| PrintError::RenderFailed(err.to_string()))?;

    let src_rgba = RgbaImage::from_raw(rendered.width, rendered.height, rendered.rgba)
        .ok_or_else(|| PrintError::RenderFailed("buffer raster PDF tidak valid".into()))?;
    let src_dpi = (PDF_PT_DPI as f32 * scale).round() as u32;
    compose_content_onto_paper(
        src_rgba,
        src_dpi,
        dpi,
        config,
        &loaded.meta.file_name,
        real_page,
        total_doc_pages,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::print::{PrintPageRangeMode, PrintSourceKind};
    use crate::infra::print::{RenderedPrintPage, pdf_writer};

    #[test]
    fn renders_multipage_pdf_in_reverse_and_custom_order() {
        let tmp = std::env::temp_dir().join("mplay_test_src_pdf_print.pdf");
        let pages: Vec<RenderedPrintPage> = (1..=3)
            .map(|p| RenderedPrintPage {
                real_page_number: p,
                width: 100,
                height: 140,
                rgba: vec![220u8; 100 * 140 * 4],
                paper_w_pt: 595.28,
                paper_h_pt: 841.89,
            })
            .collect();
        pdf_writer::export_pages_to_pdf(&tmp, &pages).unwrap();

        let mut cfg = PrintJobConfig::for_source(PrintSourceKind::Pdf);
        cfg.range_mode = PrintPageRangeMode::Custom;
        cfg.custom_range = "1, 3".into();
        cfg.reverse_order = true;

        let (summary, preview) =
            render_pdf_preview(&tmp, None, Rotation::Deg90, &cfg, 2, 0, 96).unwrap();
        assert_eq!(summary.total_doc_pages, 3);
        assert_eq!(summary.sequence, vec![3, 1]);
        assert_eq!(preview.real_page_number, 3);

        let all = render_pdf_all(&tmp, None, Rotation::Deg0, &cfg, 1, 96, |_, _| {}).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].real_page_number, 3);
        assert_eq!(all[1].real_page_number, 1);

        let _ = std::fs::remove_file(&tmp);
    }
}
