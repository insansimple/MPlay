//! Model domain murni untuk pratinjau cetak, parser rentang halaman, urutan terbalik,
//! dan kalkulasi tata letak kertas lintas gambar, Markdown/teks, serta PDF (Plan 30).

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintSourceKind {
    Image,
    Markdown,
    Pdf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaperSize {
    #[default]
    A4,
    Letter,
    Legal,
    F4,
}

impl PaperSize {
    pub const ALL: [Self; 4] = [Self::A4, Self::Letter, Self::Legal, Self::F4];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::A4 => "a4",
            Self::Letter => "letter",
            Self::Legal => "legal",
            Self::F4 => "f4",
        }
    }

    /// Dimensi potret standar `(width_mm, height_mm)`.
    #[must_use]
    pub const fn dimensions_mm(self) -> (f64, f64) {
        match self {
            Self::A4 => (210.0, 297.0),
            Self::Letter => (215.9, 279.4),
            Self::Legal => (215.9, 355.6),
            Self::F4 => (215.0, 330.0),
        }
    }

    /// Dimensi potret dalam poin PDF (`72 pt = 25.4 mm`).
    #[must_use]
    pub fn dimensions_pt(self) -> (f64, f64) {
        let (w_mm, h_mm) = self.dimensions_mm();
        (w_mm * 72.0 / 25.4, h_mm * 72.0 / 25.4)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintOrientation {
    #[default]
    Auto,
    Portrait,
    Landscape,
}

impl PrintOrientation {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintFitMode {
    #[default]
    FitToPage,
    FillPage,
    ActualSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintMarginPreset {
    None,
    Narrow,
    #[default]
    Normal,
    Wide,
}

impl PrintMarginPreset {
    #[must_use]
    pub const fn margin_mm(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Narrow => 8.0,
            Self::Normal => 14.0,
            Self::Wide => 22.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintPageRangeMode {
    #[default]
    All,
    CurrentPage,
    Custom,
}

impl PrintPageRangeMode {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::CurrentPage => "current",
            Self::Custom => "custom",
        }
    }

    #[must_use]
    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "current" => Self::CurrentPage,
            "custom" => Self::Custom,
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub is_virtual_pdf: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintJobConfig {
    pub source_kind: PrintSourceKind,
    pub printer_name: String,
    pub copies: u16,
    pub paper_size: PaperSize,
    pub orientation: PrintOrientation,
    pub fit_mode: PrintFitMode,
    pub margin_preset: PrintMarginPreset,
    pub range_mode: PrintPageRangeMode,
    pub custom_range: String,
    pub reverse_order: bool,
    pub include_header_footer: bool,
}

impl PrintJobConfig {
    #[must_use]
    pub fn for_source(source_kind: PrintSourceKind) -> Self {
        Self {
            source_kind,
            printer_name: String::new(),
            copies: 1,
            paper_size: PaperSize::A4,
            orientation: PrintOrientation::Auto,
            fit_mode: PrintFitMode::FitToPage,
            margin_preset: if source_kind == PrintSourceKind::Image {
                PrintMarginPreset::Narrow
            } else {
                PrintMarginPreset::Normal
            },
            range_mode: PrintPageRangeMode::All,
            custom_range: String::new(),
            reverse_order: false,
            include_header_footer: source_kind == PrintSourceKind::Markdown,
        }
    }

    pub fn set_copies_clamped(&mut self, copies: i32) {
        self.copies = copies.clamp(1, 99) as u16;
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PrintError {
    #[error("tidak ada printer terpasang di sistem")]
    NoPrintersAvailable,
    #[error("rentang halaman tidak valid: {0}")]
    InvalidPageRange(String),
    #[error("gagal merender halaman cetak: {0}")]
    RenderFailed(String),
    #[error("gagal mengekspor PDF cetak: {0}")]
    ExportPdfFailed(String),
    #[error("gagal mengirim pekerjaan ke spooler printer: {0}")]
    SpoolFailed(String),
}

/// Mem-parsing ekspresi rentang halaman 1-indexed seperti `"1-3, 5, 8"` menjadi daftar unik terurut.
pub fn parse_page_range(raw: &str, total_pages: usize) -> Result<Vec<usize>, PrintError> {
    if total_pages == 0 {
        return Err(PrintError::InvalidPageRange(
            "dokumen tidak memiliki halaman".into(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PrintError::InvalidPageRange(
            "isi rentang halaman terlebih dahulu (mis. 1-3, 5)".into(),
        ));
    }

    let mut seen = vec![false; total_pages + 1];
    let mut pages = Vec::new();
    for part in trimmed.split(',') {
        let token = part.trim();
        if token.is_empty() {
            return Err(PrintError::InvalidPageRange(
                "ada bagian koma yang kosong".into(),
            ));
        }
        if let Some((a_str, b_str)) = token.split_once('-') {
            let start = parse_page_num(a_str, total_pages)?;
            let end = parse_page_num(b_str, total_pages)?;
            if start > end {
                return Err(PrintError::InvalidPageRange(format!(
                    "rentang terbalik ({start}-{end})"
                )));
            }
            for (p, slot) in seen.iter_mut().enumerate().take(end + 1).skip(start) {
                if !*slot {
                    *slot = true;
                    pages.push(p);
                }
            }
        } else {
            let p = parse_page_num(token, total_pages)?;
            if !seen[p] {
                seen[p] = true;
                pages.push(p);
            }
        }
    }
    pages.sort_unstable();
    Ok(pages)
}

fn parse_page_num(raw: &str, total_pages: usize) -> Result<usize, PrintError> {
    let val = raw.trim().parse::<usize>().map_err(|_| {
        PrintError::InvalidPageRange(format!("angka halaman tidak valid: '{}'", raw.trim()))
    })?;
    if val == 0 || val > total_pages {
        return Err(PrintError::InvalidPageRange(format!(
            "halaman {val} di luar rentang 1..={total_pages}"
        )));
    }
    Ok(val)
}

/// Menghasilkan urutan nomor halaman 1-indexed final yang akan dicetak atau diekspor.
pub fn resolve_page_sequence(
    mode: PrintPageRangeMode,
    custom_range: &str,
    current_page: usize,
    total_pages: usize,
    reverse_order: bool,
) -> Result<Vec<usize>, PrintError> {
    if total_pages == 0 {
        return Err(PrintError::InvalidPageRange(
            "dokumen tidak memiliki halaman".into(),
        ));
    }
    let mut seq = match mode {
        PrintPageRangeMode::All => (1..=total_pages).collect(),
        PrintPageRangeMode::CurrentPage => vec![current_page.clamp(1, total_pages)],
        PrintPageRangeMode::Custom => parse_page_range(custom_range, total_pages)?,
    };
    if reverse_order && seq.len() > 1 {
        seq.reverse();
    }
    Ok(seq)
}

#[must_use]
pub fn effective_is_landscape(
    orientation: PrintOrientation,
    content_w: f64,
    content_h: f64,
) -> bool {
    match orientation {
        PrintOrientation::Auto => content_w > content_h * 1.04,
        PrintOrientation::Portrait => false,
        PrintOrientation::Landscape => true,
    }
}

#[must_use]
pub fn paper_canvas_px(paper: PaperSize, landscape: bool, dpi: u32) -> (u32, u32) {
    let (w_mm, h_mm) = paper.dimensions_mm();
    let (pw, ph) = if landscape {
        (h_mm, w_mm)
    } else {
        (w_mm, h_mm)
    };
    let px_per_mm = f64::from(dpi.max(72)) / 25.4;
    (
        (pw * px_per_mm).round().max(64.0) as u32,
        (ph * px_per_mm).round().max(64.0) as u32,
    )
}

#[must_use]
pub fn margin_px(margin: PrintMarginPreset, dpi: u32) -> u32 {
    let px_per_mm = f64::from(dpi.max(72)) / 25.4;
    (margin.margin_mm() * px_per_mm).round().max(0.0) as u32
}

#[derive(Debug, Clone, Copy)]
pub struct ContentBoxInput {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub margin: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub fit: PrintFitMode,
    pub src_dpi: u32,
    pub print_dpi: u32,
}

/// Menghitung kotak penempatan `(x, y, w, h)` di atas kanvas kertas dalam piksel.
#[must_use]
pub fn compute_content_box_px(input: ContentBoxInput) -> (i32, i32, u32, u32) {
    let m = input.margin.min(input.canvas_w / 3).min(input.canvas_h / 3);
    let area_w = f64::from(input.canvas_w.saturating_sub(m * 2).max(1));
    let area_h = f64::from(input.canvas_h.saturating_sub(m * 2).max(1));
    let sw = f64::from(input.src_w.max(1));
    let sh = f64::from(input.src_h.max(1));

    let scale = match input.fit {
        PrintFitMode::FitToPage => (area_w / sw).min(area_h / sh),
        PrintFitMode::FillPage => (area_w / sw).max(area_h / sh),
        PrintFitMode::ActualSize => {
            f64::from(input.print_dpi.max(72)) / f64::from(input.src_dpi.max(72))
        }
    };

    let dst_w = (sw * scale).round().max(1.0);
    let dst_h = (sh * scale).round().max(1.0);
    let x = f64::from(m) + (area_w - dst_w) / 2.0;
    let y = f64::from(m) + (area_h - dst_h) / 2.0;
    (
        x.round() as i32,
        y.round() as i32,
        dst_w as u32,
        dst_h as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_page_ranges_and_rejects_bad_inputs() {
        assert_eq!(parse_page_range("1-3, 5, 2", 10).unwrap(), vec![1, 2, 3, 5]);
        assert_eq!(parse_page_range("4", 4).unwrap(), vec![4]);
        assert!(parse_page_range("", 5).is_err());
        assert!(parse_page_range("0-2", 5).is_err());
        assert!(parse_page_range("5-2", 5).is_err());
        assert!(parse_page_range("1, 6", 5).is_err());
        assert!(parse_page_range("1,,2", 5).is_err());
        assert!(parse_page_range("abc", 5).is_err());
    }

    #[test]
    fn resolves_current_custom_and_reverse_order_sequences() {
        assert_eq!(
            resolve_page_sequence(PrintPageRangeMode::All, "", 2, 4, true).unwrap(),
            vec![4, 3, 2, 1]
        );
        assert_eq!(
            resolve_page_sequence(PrintPageRangeMode::Custom, "1-2, 5", 1, 6, true).unwrap(),
            vec![5, 2, 1]
        );
        assert_eq!(
            resolve_page_sequence(PrintPageRangeMode::CurrentPage, "", 3, 6, true).unwrap(),
            vec![3]
        );
        assert_eq!(
            resolve_page_sequence(PrintPageRangeMode::CurrentPage, "", 9, 5, false).unwrap(),
            vec![5]
        );
        assert_eq!(
            resolve_page_sequence(PrintPageRangeMode::All, "", 1, 1, true).unwrap(),
            vec![1]
        );
    }

    #[test]
    fn computes_paper_canvas_and_fit_boxes() {
        let (pw, ph) = paper_canvas_px(PaperSize::A4, false, 300);
        assert!((2475..=2485).contains(&pw));
        assert!((3500..=3515).contains(&ph));
        assert!(effective_is_landscape(
            PrintOrientation::Auto,
            1920.0,
            1080.0
        ));
        assert!(!effective_is_landscape(
            PrintOrientation::Portrait,
            1920.0,
            1080.0
        ));

        let (x, y, w, h) = compute_content_box_px(ContentBoxInput {
            canvas_w: 1000,
            canvas_h: 1400,
            margin: 50,
            src_w: 2000,
            src_h: 1000,
            fit: PrintFitMode::FitToPage,
            src_dpi: 96,
            print_dpi: 300,
        });
        assert_eq!(x, 50);
        assert_eq!(w, 900);
        assert_eq!(h, 450);
        assert_eq!(y, 50 + (1300 - 450) / 2);
    }
}
