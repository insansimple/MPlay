//! Model domain murni untuk Penampil Dokumen PDF (Plan 21): navigasi halaman, zoom/fit,
//! rotasi, metadata dokumen, dan tipe galat `DocumentError`.

use thiserror::Error;

pub use super::image::Rotation;

pub const MIN_DOC_ZOOM: f64 = 0.25;
pub const MAX_DOC_ZOOM: f64 = 4.0;
pub const DEFAULT_DOC_ZOOM: f64 = 1.0;
pub const MAX_FIT_DIM_PX: u32 = 2200;
pub const MAX_RENDER_DIM_PX: u32 = 4096;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DocumentError {
    #[error("berkas dokumen tidak ditemukan: {0}")]
    NotFound(String),
    #[error("izin akses dokumen ditolak: {0}")]
    PermissionDenied(String),
    #[error("dokumen PDF dilindungi kata sandi")]
    PasswordRequired(String),
    #[error("kata sandi PDF tidak cocok")]
    InvalidPassword(String),
    #[error("berkas PDF rusak atau tidak valid: {0}")]
    CorruptFile(String),
    #[error("gagal merender halaman PDF: {0}")]
    RenderFailed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FitMode {
    #[default]
    FitWidth,
    FitPage,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DocumentViewMode {
    #[default]
    SinglePage,
    Scroll,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentMetadata {
    pub file_name: String,
    pub title: String,
    pub author: String,
    pub subject: String,
    pub page_count: usize,
    pub pdf_version: String,
    pub file_size_bytes: u64,
    pub is_encrypted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocumentViewState {
    pub current_page: usize,
    pub page_count: usize,
    pub zoom: f64,
    pub fit_mode: FitMode,
    pub view_mode: DocumentViewMode,
    pub rotation: Rotation,
}

impl Default for DocumentViewState {
    fn default() -> Self {
        Self {
            current_page: 1,
            page_count: 0,
            zoom: DEFAULT_DOC_ZOOM,
            fit_mode: FitMode::FitWidth,
            view_mode: DocumentViewMode::SinglePage,
            rotation: Rotation::Deg0,
        }
    }
}

impl DocumentViewState {
    pub fn reset_for_document(&mut self, page_count: usize, resume_page: Option<usize>) {
        self.page_count = page_count;
        self.zoom = DEFAULT_DOC_ZOOM;
        self.fit_mode = FitMode::FitWidth;
        self.rotation = Rotation::Deg0;
        self.current_page = if page_count == 0 {
            1
        } else {
            resume_page.unwrap_or(1).clamp(1, page_count)
        };
    }

    pub fn next_page(&mut self) -> bool {
        if self.page_count > 0 && self.current_page < self.page_count {
            self.current_page += 1;
            true
        } else {
            false
        }
    }

    pub fn prev_page(&mut self) -> bool {
        if self.current_page > 1 {
            self.current_page -= 1;
            true
        } else {
            false
        }
    }

    pub fn go_to_page(&mut self, page: usize) -> bool {
        if self.page_count == 0 || page == 0 || page > self.page_count || page == self.current_page
        {
            return false;
        }
        self.current_page = page;
        true
    }

    pub fn zoom_in(&mut self) {
        self.fit_mode = FitMode::Custom;
        self.zoom = (self.zoom * 1.12).clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM);
    }

    pub fn zoom_out(&mut self) {
        self.fit_mode = FitMode::Custom;
        self.zoom = (self.zoom / 1.12).clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM);
    }

    pub fn zoom_from_fit(&mut self, effective_zoom: f64, zoom_in: bool) {
        if self.fit_mode != FitMode::Custom {
            self.zoom = effective_zoom.clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM);
        }
        if zoom_in {
            self.zoom_in();
        } else {
            self.zoom_out();
        }
    }

    pub fn set_fit_width(&mut self) {
        self.fit_mode = FitMode::FitWidth;
        self.zoom = DEFAULT_DOC_ZOOM;
    }

    pub fn set_fit_page(&mut self) {
        self.fit_mode = FitMode::FitPage;
        self.zoom = DEFAULT_DOC_ZOOM;
    }

    pub fn toggle_view_mode(&mut self) -> DocumentViewMode {
        self.view_mode = match self.view_mode {
            DocumentViewMode::SinglePage => DocumentViewMode::Scroll,
            DocumentViewMode::Scroll => DocumentViewMode::SinglePage,
        };
        self.view_mode
    }

    pub fn rotate_cw(&mut self) {
        self.rotation = self.rotation.rotate_cw();
    }

    pub fn rotate_ccw(&mut self) {
        self.rotation = self.rotation.rotate_ccw();
    }
}

/// Masukan kalkulasi skala rasterisasi `hayro` sesuai dimensi halaman dan viewport.
#[derive(Debug, Clone, Copy)]
pub struct RenderScaleInput {
    pub page_pt_w: f64,
    pub page_pt_h: f64,
    pub view_w: f64,
    pub view_h: f64,
    pub dpr: f64,
    pub zoom: f64,
    pub fit_mode: FitMode,
    pub rotation: Rotation,
}

/// Menghitung skala rasterisasi `hayro` (koordinat PDF 72 DPI) sesuai ukuran viewport, mode fit,
/// rotasi, dan DPI layar dengan batas aman maksimal `MAX_RENDER_DIM_PX`.
#[must_use]
pub fn compute_render_scale(input: &RenderScaleInput) -> f32 {
    let (eff_w, eff_h) = match input.rotation {
        Rotation::Deg90 | Rotation::Deg270 => (input.page_pt_h.max(1.0), input.page_pt_w.max(1.0)),
        Rotation::Deg0 | Rotation::Deg180 => (input.page_pt_w.max(1.0), input.page_pt_h.max(1.0)),
    };
    let safe_vw = (input.view_w - 40.0).max(240.0);
    let safe_vh = (input.view_h - 40.0).max(240.0);
    let base_scale = match input.fit_mode {
        FitMode::FitWidth => safe_vw / eff_w,
        FitMode::FitPage => (safe_vw / eff_w).min(safe_vh / eff_h),
        FitMode::Custom => input.zoom.clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM) * (96.0 / 72.0),
    };
    let dpr_cap = input.dpr.clamp(1.0, 2.0);
    let desired = (base_scale * dpr_cap).clamp(0.35, 5.5);
    let max_dim = match input.fit_mode {
        FitMode::FitWidth | FitMode::FitPage => f64::from(MAX_FIT_DIM_PX),
        FitMode::Custom => f64::from(MAX_RENDER_DIM_PX),
    };
    let cap_w = max_dim / input.page_pt_w.max(1.0);
    let cap_h = max_dim / input.page_pt_h.max(1.0);
    desired.min(cap_w).min(cap_h).max(0.25) as f32
}

/// Menghitung dimensi tampilan logis `(width_px, height_px)` sebuah halaman PDF
/// agar placeholder di mode gulir dan kanvas tunggal memiliki ukuran stabil sebelum render selesai.
#[must_use]
pub fn page_display_size(input: &RenderScaleInput) -> (f32, f32) {
    let (eff_w, eff_h) = match input.rotation {
        Rotation::Deg90 | Rotation::Deg270 => (input.page_pt_h.max(1.0), input.page_pt_w.max(1.0)),
        Rotation::Deg0 | Rotation::Deg180 => (input.page_pt_w.max(1.0), input.page_pt_h.max(1.0)),
    };
    let safe_vw = (input.view_w - 40.0).max(240.0);
    let safe_vh = (input.view_h - 40.0).max(240.0);
    let logical_scale = match input.fit_mode {
        FitMode::FitWidth => safe_vw / eff_w,
        FitMode::FitPage => (safe_vw / eff_w).min(safe_vh / eff_h),
        FitMode::Custom => input.zoom.clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM) * (96.0 / 72.0),
    }
    .clamp(0.25, 6.0);
    (
        (eff_w * logical_scale) as f32,
        (eff_h * logical_scale) as f32,
    )
}

#[must_use]
pub fn effective_custom_zoom(input: &RenderScaleInput) -> f64 {
    let (eff_w, eff_h) = match input.rotation {
        Rotation::Deg90 | Rotation::Deg270 => (input.page_pt_h.max(1.0), input.page_pt_w.max(1.0)),
        Rotation::Deg0 | Rotation::Deg180 => (input.page_pt_w.max(1.0), input.page_pt_h.max(1.0)),
    };
    let safe_vw = (input.view_w - 40.0).max(240.0);
    let safe_vh = (input.view_h - 40.0).max(240.0);
    let logical_scale = match input.fit_mode {
        FitMode::FitWidth => safe_vw / eff_w,
        FitMode::FitPage => (safe_vw / eff_w).min(safe_vh / eff_h),
        FitMode::Custom => input.zoom.clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM) * (96.0 / 72.0),
    };
    (logical_scale / (96.0 / 72.0)).clamp(MIN_DOC_ZOOM, MAX_DOC_ZOOM)
}

/// Menentukan halaman aktif (1-indexed) dan rentang halaman terlihat `(first_idx..=last_idx)`
/// pada mode gulir vertikal berdasarkan daftar tinggi baris dan offset viewport saat ini.
#[must_use]
pub fn visible_pages_in_viewport(
    row_heights: &[f64],
    scroll_top: f64,
    viewport_h: f64,
) -> Option<(usize, usize, usize)> {
    if row_heights.is_empty() {
        return None;
    }
    let top = scroll_top.max(0.0);
    let bottom = (top + viewport_h.max(100.0)).max(top + 1.0);
    let mid = top + viewport_h.max(100.0) * 0.35;

    let mut y = 0.0_f64;
    let mut first = None;
    let mut last = 0usize;
    let mut active = 1usize;

    for (idx, &h) in row_heights.iter().enumerate() {
        let row_h = h.max(1.0);
        let row_end = y + row_h;
        if row_end >= top && y <= bottom {
            if first.is_none() {
                first = Some(idx);
            }
            last = idx;
        }
        if mid >= y && mid <= row_end {
            active = idx + 1;
        }
        y = row_end;
    }

    let first_idx = first.unwrap_or_else(|| row_heights.len().saturating_sub(1));
    if last < first_idx {
        last = first_idx;
    }
    if mid > y {
        active = row_heights.len();
    }
    Some((active.clamp(1, row_heights.len()), first_idx, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_within_page_bounds_and_validates_input() {
        let mut st = DocumentViewState::default();
        st.reset_for_document(5, Some(99));
        assert_eq!(st.current_page, 5);
        assert!(!st.next_page());
        assert!(st.prev_page());
        assert_eq!(st.current_page, 4);
        assert!(!st.go_to_page(0));
        assert!(!st.go_to_page(6));
        assert!(!st.go_to_page(4));
        assert!(st.go_to_page(1));
        assert!(!st.prev_page());

        let mut empty = DocumentViewState::default();
        empty.reset_for_document(0, None);
        assert!(!empty.next_page());
        assert!(!empty.go_to_page(1));
    }

    #[test]
    fn computes_fit_scales_and_respects_pixel_cap() {
        let s_width = compute_render_scale(&RenderScaleInput {
            page_pt_w: 595.0,
            page_pt_h: 842.0,
            view_w: 900.0,
            view_h: 600.0,
            dpr: 1.0,
            zoom: 1.0,
            fit_mode: FitMode::FitWidth,
            rotation: Rotation::Deg0,
        });
        let s_page = compute_render_scale(&RenderScaleInput {
            page_pt_w: 595.0,
            page_pt_h: 842.0,
            view_w: 900.0,
            view_h: 600.0,
            dpr: 1.0,
            zoom: 1.0,
            fit_mode: FitMode::FitPage,
            rotation: Rotation::Deg0,
        });
        assert!(s_width > s_page);

        let capped = compute_render_scale(&RenderScaleInput {
            page_pt_w: 10_000.0,
            page_pt_h: 10_000.0,
            view_w: 1200.0,
            view_h: 800.0,
            dpr: 2.0,
            zoom: 4.0,
            fit_mode: FitMode::Custom,
            rotation: Rotation::Deg90,
        });
        assert!((f64::from(capped) * 10_000.0) <= f64::from(MAX_RENDER_DIM_PX) + 1.0);
    }

    #[test]
    fn computes_visible_pages_in_scroll_viewport() {
        let heights = vec![400.0, 400.0, 400.0, 400.0];
        let vis0 = visible_pages_in_viewport(&heights, 0.0, 500.0).unwrap();
        assert_eq!(vis0, (1, 0, 1));

        let vis2 = visible_pages_in_viewport(&heights, 750.0, 500.0).unwrap();
        assert_eq!(vis2, (3, 1, 3));

        assert!(visible_pages_in_viewport(&[], 0.0, 500.0).is_none());
    }
}
