//! Layanan cetak lintas media (Gambar, Markdown/Teks, PDF): pratinjau halaman, rasterisasi 300 DPI,
//! ekspor PDF multi-halaman pure-Rust, dan pengiriman ke spooler printer OS (Plan 30).

pub(crate) mod canvas;
pub mod image_print;
pub mod markdown_print;
mod markdown_print_layout;
pub mod pdf_print;
pub mod pdf_writer;
pub mod printer_spool;

use std::path::PathBuf;

use crate::domain::{
    document::Rotation,
    print::{PrintError, PrintJobConfig},
};

pub const PREVIEW_DPI: u32 = 110;
pub const PRINT_DPI: u32 = 300;

#[derive(Debug, Clone)]
pub enum PrintSourceData {
    Image {
        path: PathBuf,
        rotation: Rotation,
        flip_h: bool,
        flip_v: bool,
    },
    Markdown {
        path: PathBuf,
        raw_source_mode: bool,
        load_remote_images: bool,
    },
    Pdf {
        path: PathBuf,
        password: Option<String>,
        rotation: Rotation,
    },
}

#[derive(Debug, Clone)]
pub struct RenderedPrintPage {
    pub real_page_number: usize,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub paper_w_pt: f64,
    pub paper_h_pt: f64,
}

#[derive(Debug, Clone)]
pub struct PrintPlanSummary {
    pub sequence: Vec<usize>,
    pub total_doc_pages: usize,
}

/// Menghitung urutan halaman cetak aktual dan merender satu halaman pratinjau.
pub fn build_preview_page(
    source: &PrintSourceData,
    config: &PrintJobConfig,
    current_page: usize,
    preview_seq_idx: usize,
) -> Result<(PrintPlanSummary, RenderedPrintPage), PrintError> {
    match source {
        PrintSourceData::Image {
            path,
            rotation,
            flip_h,
            flip_v,
        } => {
            let page = image_print::render_image_print_page(
                path,
                *rotation,
                *flip_h,
                *flip_v,
                config,
                PREVIEW_DPI,
            )?;
            let summary = PrintPlanSummary {
                sequence: vec![1],
                total_doc_pages: 1,
            };
            Ok((summary, page))
        }
        PrintSourceData::Markdown {
            path,
            raw_source_mode,
            load_remote_images,
        } => markdown_print::render_markdown_preview(
            path,
            *raw_source_mode,
            *load_remote_images,
            config,
            current_page,
            preview_seq_idx,
            PREVIEW_DPI,
        ),
        PrintSourceData::Pdf {
            path,
            password,
            rotation,
        } => pdf_print::render_pdf_preview(
            path,
            password.as_deref(),
            *rotation,
            config,
            current_page,
            preview_seq_idx,
            PREVIEW_DPI,
        ),
    }
}

/// Merender seluruh halaman terpilih (300 DPI) untuk dicetak atau diekspor menjadi PDF.
pub fn render_all_target_pages<F>(
    source: &PrintSourceData,
    config: &PrintJobConfig,
    current_page: usize,
    mut on_progress: F,
) -> Result<Vec<RenderedPrintPage>, PrintError>
where
    F: FnMut(usize, usize),
{
    match source {
        PrintSourceData::Image {
            path,
            rotation,
            flip_h,
            flip_v,
        } => {
            on_progress(0, 1);
            let page = image_print::render_image_print_page(
                path, *rotation, *flip_h, *flip_v, config, PRINT_DPI,
            )?;
            on_progress(1, 1);
            Ok(vec![page])
        }
        PrintSourceData::Markdown {
            path,
            raw_source_mode,
            load_remote_images,
        } => markdown_print::render_markdown_all(
            path,
            *raw_source_mode,
            *load_remote_images,
            config,
            current_page,
            PRINT_DPI,
            on_progress,
        ),
        PrintSourceData::Pdf {
            path,
            password,
            rotation,
        } => pdf_print::render_pdf_all(
            path,
            password.as_deref(),
            *rotation,
            config,
            current_page,
            PRINT_DPI,
            on_progress,
        ),
    }
}
