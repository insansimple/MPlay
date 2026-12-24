//! Model domain murni untuk Penampil Gambar (Plan 09): transformasi view, galeri folder
//! dengan pengurutan natural, ringkasan metadata/EXIF, slideshow, dan tipe galat `ImageError`.

use std::{cmp::Ordering, path::PathBuf};

use thiserror::Error;

pub const MIN_ZOOM: f64 = 0.05;
pub const MAX_ZOOM: f64 = 16.0;
pub const MIN_SLIDESHOW_SECS: u8 = 1;
pub const MAX_SLIDESHOW_SECS: u8 = 60;
pub const DEFAULT_SLIDESHOW_SECS: u8 = 4;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ImageError {
    #[error("berkas gambar tidak ditemukan: {0}")]
    NotFound(String),
    #[error("format gambar belum didukung: {0}")]
    UnsupportedFormat(String),
    #[error("gagal mendekode gambar: {0}")]
    DecodeFailed(String),
    #[error("izin akses berkas ditolak: {0}")]
    PermissionDenied(String),
    #[error("ukuran berkas terlalu besar untuk dimuat ({bytes} byte): {path}")]
    TooLarge { path: String, bytes: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    #[must_use]
    pub const fn rotate_cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    #[must_use]
    pub const fn rotate_ccw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg270,
            Self::Deg90 => Self::Deg0,
            Self::Deg180 => Self::Deg90,
            Self::Deg270 => Self::Deg180,
        }
    }

    #[must_use]
    pub const fn degrees(self) -> i32 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageViewTransform {
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub rotation: Rotation,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Default for ImageViewTransform {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: Rotation::Deg0,
            flip_h: false,
            flip_v: false,
        }
    }
}

impl ImageViewTransform {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn zoom_at_cursor(&mut self, factor: f64, cursor_dx: f64, cursor_dy: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let old = self.zoom;
        let next = (old * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = next / old;
        self.pan_x = (self.pan_x - cursor_dx) * ratio + cursor_dx;
        self.pan_y = (self.pan_y - cursor_dy) * ratio + cursor_dy;
        self.zoom = next;
    }

    pub fn clamp_pan(&mut self, img_w: f64, img_h: f64, view_w: f64, view_h: f64) {
        let max_x = ((img_w * self.zoom - view_w) * 0.5).max(0.0);
        let max_y = ((img_h * self.zoom - view_h) * 0.5).max(0.0);
        self.pan_x = self.pan_x.clamp(-max_x, max_x);
        self.pan_y = self.pan_y.clamp(-max_y, max_y);
    }
}

#[must_use]
pub fn fit_zoom_ratio(img_w: f64, img_h: f64, view_w: f64, view_h: f64) -> f64 {
    if img_w <= 0.0 || img_h <= 0.0 || view_w <= 0.0 || view_h <= 0.0 {
        return 1.0;
    }
    let rx = view_w / img_w;
    let ry = view_h / img_h;
    rx.min(ry).clamp(MIN_ZOOM, MAX_ZOOM)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExifSummary {
    pub orientation: u32,
    pub camera: String,
    pub lens: String,
    pub iso: String,
    pub shutter: String,
    pub aperture: String,
    pub taken_at: String,
    pub gps: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImageMetadata {
    pub path: PathBuf,
    pub file_name: String,
    pub format_label: String,
    pub width: u32,
    pub height: u32,
    pub file_size_bytes: u64,
    pub color_space: String,
    pub exif: Option<ExifSummary>,
}

#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlideshowConfig {
    pub active: bool,
    pub interval_secs: u8,
}

impl Default for SlideshowConfig {
    fn default() -> Self {
        Self {
            active: false,
            interval_secs: DEFAULT_SLIDESHOW_SECS,
        }
    }
}

impl SlideshowConfig {
    #[must_use]
    pub fn with_interval(mut self, secs: u8) -> Self {
        self.interval_secs = secs.clamp(MIN_SLIDESHOW_SECS, MAX_SLIDESHOW_SECS);
        self
    }
}

#[derive(Debug, Clone, Default)]
pub struct FolderGallery {
    items: Vec<PathBuf>,
    current_index: Option<usize>,
}

impl FolderGallery {
    #[must_use]
    pub fn from_paths(mut items: Vec<PathBuf>, active: &PathBuf) -> Self {
        items.sort_by(|a, b| {
            let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_cmp(na, nb)
        });
        let idx = items.iter().position(|p| p == active);
        Self {
            items,
            current_index: idx,
        }
    }

    #[must_use]
    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&PathBuf> {
        self.items.get(index)
    }

    pub fn set_current(&mut self, index: usize) -> Option<&PathBuf> {
        if index >= self.items.len() {
            return None;
        }
        self.current_index = Some(index);
        self.items.get(index)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }

    #[must_use]
    pub fn current(&self) -> Option<&PathBuf> {
        self.current_index.and_then(|i| self.items.get(i))
    }

    pub fn next(&mut self) -> Option<&PathBuf> {
        if self.items.is_empty() {
            return None;
        }
        let next = match self.current_index {
            Some(i) => (i + 1) % self.items.len(),
            None => 0,
        };
        self.current_index = Some(next);
        self.items.get(next)
    }

    pub fn prev(&mut self) -> Option<&PathBuf> {
        if self.items.is_empty() {
            return None;
        }
        let prev = match self.current_index {
            Some(0) | None => self.items.len() - 1,
            Some(i) => i - 1,
        };
        self.current_index = Some(prev);
        self.items.get(prev)
    }
}

/// Pengurutan natural agar `foto2.jpg` selalu berada sebelum `foto10.jpg`.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let na = take_number(&mut ia);
                let nb = take_number(&mut ib);
                match na.cmp(&nb) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            (Some(_), Some(_)) => {
                let ca = ia.next().unwrap_or('\0').to_ascii_lowercase();
                let cb = ib.next().unwrap_or('\0').to_ascii_lowercase();
                match ca.cmp(&cb) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
        }
    }
}

fn take_number(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u64 {
    let mut num = 0u64;
    while let Some(&c) = iter.peek() {
        if let Some(d) = c.to_digit(10) {
            num = num.saturating_mul(10).saturating_add(u64::from(d));
            iter.next();
        } else {
            break;
        }
    }
    num
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_fit_zoom_and_cursor_zoom_safely() {
        assert!((fit_zoom_ratio(2000.0, 1000.0, 1000.0, 800.0) - 0.5).abs() < 1e-6);
        assert!((fit_zoom_ratio(500.0, 1000.0, 1000.0, 500.0) - 0.5).abs() < 1e-6);
        assert_eq!(fit_zoom_ratio(0.0, 100.0, 800.0, 600.0), 1.0);

        let mut t = ImageViewTransform::default();
        t.zoom_at_cursor(2.0, 100.0, 50.0);
        assert_eq!(t.zoom, 2.0);
        assert_eq!(t.pan_x, -100.0);
        assert_eq!(t.pan_y, -50.0);
        t.clamp_pan(1000.0, 1000.0, 800.0, 600.0);
        assert_eq!(t.pan_x, -100.0);

        t.rotation = t.rotation.rotate_cw().rotate_cw();
        assert_eq!(t.rotation.degrees(), 180);
        assert_eq!(t.rotation.rotate_ccw().degrees(), 90);
    }

    #[test]
    fn sorts_gallery_naturally_and_wraps_navigation() {
        let p2 = PathBuf::from("img2.png");
        let p10 = PathBuf::from("img10.png");
        let p1 = PathBuf::from("img1.png");
        let mut g = FolderGallery::from_paths(vec![p10.clone(), p2.clone(), p1.clone()], &p1);
        assert_eq!(g.current(), Some(&p1));
        assert_eq!(g.next(), Some(&p2));
        assert_eq!(g.next(), Some(&p10));
        assert_eq!(g.next(), Some(&p1));
        assert_eq!(g.prev(), Some(&p10));

        let mut empty = FolderGallery::default();
        assert!(empty.is_empty());
        assert!(!g.is_empty());
        assert!(empty.next().is_none());
        assert!(empty.prev().is_none());
    }

    #[test]
    fn clamps_slideshow_and_formats_file_size() {
        let s = SlideshowConfig::default().with_interval(0);
        assert_eq!(s.interval_secs, MIN_SLIDESHOW_SECS);
        let s2 = s.with_interval(200);
        assert_eq!(s2.interval_secs, MAX_SLIDESHOW_SECS);
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(5 * 1024 * 1024), "5.00 MB");
    }
}
