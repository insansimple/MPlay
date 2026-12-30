//! Model domain murni untuk pencarian teks lintas halaman PDF dan proyeksi kotak sorot (Plan 30).

use crate::domain::document::Rotation;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfRect {
    pub x_pt: f64,
    pub y_pt: f64,
    pub w_pt: f64,
    pub h_pt: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfPageTextIndex {
    pub page_index: usize,
    pub text: String,
    pub char_rects: Vec<PdfRect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfSearchMatch {
    pub page_index: usize,
    pub rects: Vec<PdfRect>,
    pub snippet: String,
}

#[derive(Debug, Clone, Default)]
pub struct PdfSearchState {
    pub query: String,
    pub case_sensitive: bool,
    pub indexed_pages: usize,
    pub total_pages: usize,
    pub indexing: bool,
    pub matches: Vec<PdfSearchMatch>,
    pub active_idx: usize,
}

impl PdfSearchState {
    pub fn reset_for_document(&mut self, total_pages: usize) {
        self.query.clear();
        self.indexed_pages = 0;
        self.total_pages = total_pages;
        self.indexing = total_pages > 0;
        self.matches.clear();
        self.active_idx = 0;
    }

    pub fn toggle_case_sensitive(&mut self) -> bool {
        self.case_sensitive = !self.case_sensitive;
        self.case_sensitive
    }

    pub fn recompute_matches(&mut self, pages: &[Option<PdfPageTextIndex>]) {
        self.matches = search_indexed_pages(pages, &self.query, self.case_sensitive);
        self.active_idx = 0;
    }

    pub fn next_match(&mut self) -> Option<&PdfSearchMatch> {
        if self.matches.is_empty() {
            return None;
        }
        self.active_idx = (self.active_idx + 1) % self.matches.len();
        self.matches.get(self.active_idx)
    }

    pub fn prev_match(&mut self) -> Option<&PdfSearchMatch> {
        if self.matches.is_empty() {
            return None;
        }
        let len = self.matches.len();
        self.active_idx = (self.active_idx + len - 1) % len;
        self.matches.get(self.active_idx)
    }

    #[must_use]
    pub fn active_match(&self) -> Option<&PdfSearchMatch> {
        self.matches.get(self.active_idx)
    }

    #[must_use]
    pub fn status_text(&self, any_text_found: bool) -> String {
        let q = self.query.trim();
        if q.is_empty() {
            return if self.indexing && self.total_pages > 0 {
                format!(
                    "{} {}/{}",
                    super::i18n::tr("Mengindeks", "Indexing"),
                    self.indexed_pages,
                    self.total_pages
                )
            } else {
                String::new()
            };
        }
        if !self.matches.is_empty() {
            return format!("{} / {}", self.active_idx + 1, self.matches.len());
        }
        if self.indexing {
            return format!(
                "{} ({}/{})",
                super::i18n::tr("Mencari", "Searching"),
                self.indexed_pages,
                self.total_pages
            );
        }
        if !any_text_found && self.total_pages > 0 {
            return super::i18n::tr("Tanpa teks", "No text").into();
        }
        super::i18n::tr("0 hasil", "0 results").into()
    }
}

/// Mencari kemunculan `query` pada seluruh halaman terindeks dan menggabungkan kotak per baris.
#[must_use]
pub fn search_indexed_pages(
    pages: &[Option<PdfPageTextIndex>],
    query: &str,
    case_sensitive: bool,
) -> Vec<PdfSearchMatch> {
    let needle_raw = query.trim();
    if needle_raw.is_empty() {
        return Vec::new();
    }
    let needle_folded: Vec<char> = if case_sensitive {
        needle_raw.chars().collect()
    } else {
        needle_raw.to_lowercase().chars().collect()
    };
    if needle_folded.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for page in pages.iter().flatten() {
        collect_page_matches(page, &needle_folded, case_sensitive, &mut out);
    }
    out
}

fn collect_page_matches(
    page: &PdfPageTextIndex,
    needle: &[char],
    case_sensitive: bool,
    out: &mut Vec<PdfSearchMatch>,
) {
    let orig_chars: Vec<char> = page.text.chars().collect();
    if orig_chars.is_empty() || orig_chars.len() != page.char_rects.len() {
        return;
    }

    let mut folded: Vec<char> = Vec::with_capacity(orig_chars.len());
    let mut folded_to_orig: Vec<usize> = Vec::with_capacity(orig_chars.len());
    for (idx, ch) in orig_chars.iter().enumerate() {
        if case_sensitive {
            folded.push(*ch);
            folded_to_orig.push(idx);
        } else {
            for lc in ch.to_lowercase() {
                folded.push(lc);
                folded_to_orig.push(idx);
            }
        }
    }

    if needle.len() > folded.len() {
        return;
    }

    let mut i = 0usize;
    while i + needle.len() <= folded.len() {
        if folded[i..i + needle.len()] == *needle {
            let start_char = folded_to_orig[i];
            let end_char = folded_to_orig[i + needle.len() - 1];
            let rects = merge_line_rects(&page.char_rects[start_char..=end_char]);
            let snippet = build_snippet(&orig_chars, start_char, end_char);
            out.push(PdfSearchMatch {
                page_index: page.page_index,
                rects,
                snippet,
            });
            i += needle.len();
        } else {
            i += 1;
        }
    }
}

fn build_snippet(chars: &[char], start: usize, end: usize) -> String {
    let from = start.saturating_sub(24);
    let to = (end + 25).min(chars.len());
    chars[from..to]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
}

fn merge_line_rects(char_rects: &[PdfRect]) -> Vec<PdfRect> {
    let mut merged: Vec<PdfRect> = Vec::new();
    for &r in char_rects {
        if r.w_pt <= 0.0 || r.h_pt <= 0.0 {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            let last_mid_y = last.y_pt + last.h_pt * 0.5;
            let cur_mid_y = r.y_pt + r.h_pt * 0.5;
            let same_line = (last_mid_y - cur_mid_y).abs() <= last.h_pt.max(r.h_pt) * 0.65;
            let close_x = r.x_pt <= last.x_pt + last.w_pt + last.h_pt * 1.5
                && r.x_pt + r.w_pt >= last.x_pt - last.h_pt * 0.5;
            if same_line && close_x {
                let x0 = last.x_pt.min(r.x_pt);
                let y0 = last.y_pt.min(r.y_pt);
                let x1 = (last.x_pt + last.w_pt).max(r.x_pt + r.w_pt);
                let y1 = (last.y_pt + last.h_pt).max(r.y_pt + r.h_pt);
                *last = PdfRect {
                    x_pt: x0,
                    y_pt: y0,
                    w_pt: (x1 - x0).max(1.0),
                    h_pt: (y1 - y0).max(1.0),
                };
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

/// Memproyeksikan kotak titik PDF (`0°` top-left) ke koordinat piksel tampilan sesuai rotasi aktif.
#[must_use]
pub fn project_pdf_rect(
    rect: PdfRect,
    page_w_pt: f64,
    page_h_pt: f64,
    display_w_px: f64,
    display_h_px: f64,
    rotation: Rotation,
) -> (f32, f32, f32, f32) {
    let pw = page_w_pt.max(1.0);
    let ph = page_h_pt.max(1.0);
    let (nx0, ny0, nw, nh) = match rotation {
        Rotation::Deg0 => (
            rect.x_pt / pw,
            rect.y_pt / ph,
            rect.w_pt / pw,
            rect.h_pt / ph,
        ),
        Rotation::Deg90 => (
            (ph - (rect.y_pt + rect.h_pt)) / ph,
            rect.x_pt / pw,
            rect.h_pt / ph,
            rect.w_pt / pw,
        ),
        Rotation::Deg180 => (
            (pw - (rect.x_pt + rect.w_pt)) / pw,
            (ph - (rect.y_pt + rect.h_pt)) / ph,
            rect.w_pt / pw,
            rect.h_pt / ph,
        ),
        Rotation::Deg270 => (
            rect.y_pt / ph,
            (pw - (rect.x_pt + rect.w_pt)) / pw,
            rect.h_pt / ph,
            rect.w_pt / pw,
        ),
    };
    (
        (nx0.clamp(0.0, 1.0) * display_w_px) as f32,
        (ny0.clamp(0.0, 1.0) * display_h_px) as f32,
        (nw.clamp(0.0, 1.0) * display_w_px).max(2.0) as f32,
        (nh.clamp(0.0, 1.0) * display_h_px).max(2.0) as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_page(page_index: usize, text: &str) -> PdfPageTextIndex {
        let char_rects = text
            .chars()
            .enumerate()
            .map(|(i, _)| PdfRect {
                x_pt: 20.0 + (i as f64) * 8.0,
                y_pt: 40.0,
                w_pt: 7.5,
                h_pt: 12.0,
            })
            .collect();
        PdfPageTextIndex {
            page_index,
            text: text.to_string(),
            char_rects,
        }
    }

    #[test]
    fn searches_case_insensitive_and_sensitive_and_cycles() {
        let pages = vec![
            Some(sample_page(0, "Halo MPlay Reader")),
            None,
            Some(sample_page(2, "Cetak mplay dokumen")),
        ];
        let mut st = PdfSearchState::default();
        st.reset_for_document(3);
        st.indexing = false;
        st.indexed_pages = 3;
        st.query = "mplay".into();
        st.recompute_matches(&pages);
        assert_eq!(st.matches.len(), 2);
        assert_eq!(st.matches[0].page_index, 0);
        assert_eq!(st.matches[1].page_index, 2);
        assert_eq!(st.status_text(true), "1 / 2");

        st.next_match();
        assert_eq!(st.active_match().map(|m| m.page_index), Some(2));
        st.prev_match();
        assert_eq!(st.active_match().map(|m| m.page_index), Some(0));

        st.toggle_case_sensitive();
        st.recompute_matches(&pages);
        assert_eq!(st.matches.len(), 1);
        assert_eq!(st.matches[0].page_index, 2);
    }

    #[test]
    fn projects_highlight_rect_across_rotations() {
        let r = PdfRect {
            x_pt: 10.0,
            y_pt: 20.0,
            w_pt: 40.0,
            h_pt: 10.0,
        };
        let (x0, y0, w0, h0) = project_pdf_rect(r, 100.0, 200.0, 100.0, 200.0, Rotation::Deg0);
        assert_eq!((x0, y0, w0, h0), (10.0, 20.0, 40.0, 10.0));

        let (x90, y90, w90, h90) = project_pdf_rect(r, 100.0, 200.0, 200.0, 100.0, Rotation::Deg90);
        assert_eq!((x90, y90, w90, h90), (170.0, 10.0, 10.0, 40.0));
    }
}
