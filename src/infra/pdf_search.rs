//! Ekstraktor teks Unicode dan kotak posisi per halaman PDF secara pure-Rust berbasis
//! `hayro-interpret` (tanpa `unsafe`, kompatibel penuh dengan enkripsi/CMap yang didukung `hayro`).

use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask,
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    interpret_page,
    util::TransformExt,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{BezPath, Rect};

use crate::domain::document_search::{PdfPageTextIndex, PdfRect};

/// Mengekstrak seluruh teks dan kotak posisi per karakter dari satu halaman (`0`-indexed).
#[must_use]
pub fn extract_page_text_index<'a>(
    pdf: &'a Pdf,
    cache: &InterpreterCache<'a>,
    page_index: usize,
) -> Option<PdfPageTextIndex> {
    let page = pdf.pages().get(page_index)?;
    let (w_pt, h_pt) = page.render_dimensions();
    let w = f64::from(w_pt.max(1.0));
    let h = f64::from(h_pt.max(1.0));

    let transform = page.initial_transform(true).to_kurbo();
    let target = Rect::new(0.0, 0.0, w, h);
    let mut ctx = Context::new(
        transform,
        target,
        cache,
        page.xref(),
        InterpreterSettings::default(),
    );

    let mut device = TextExtractDevice {
        page_w: w,
        page_h: h,
        text: String::new(),
        char_rects: Vec::new(),
        prev_end_x: None,
        prev_mid_y: None,
        prev_h: 10.0,
    };
    interpret_page(page, &mut ctx, &mut device);

    if device.text.trim().is_empty() {
        return None;
    }

    Some(PdfPageTextIndex {
        page_index,
        text: device.text,
        char_rects: device.char_rects,
    })
}

struct TextExtractDevice {
    page_w: f64,
    page_h: f64,
    text: String,
    char_rects: Vec<PdfRect>,
    prev_end_x: Option<f64>,
    prev_mid_y: Option<f64>,
    prev_h: f64,
}

impl TextExtractDevice {
    fn push_synthetic_space(&mut self) {
        if self.text.is_empty() || self.text.ends_with(' ') {
            return;
        }
        let anchor = self.char_rects.last().copied().unwrap_or(PdfRect {
            x_pt: 0.0,
            y_pt: 0.0,
            w_pt: 2.0,
            h_pt: self.prev_h,
        });
        self.text.push(' ');
        self.char_rects.push(PdfRect {
            x_pt: (anchor.x_pt + anchor.w_pt).clamp(0.0, self.page_w),
            y_pt: anchor.y_pt,
            w_pt: 2.0,
            h_pt: anchor.h_pt,
        });
    }

    fn append_glyph_str(&mut self, piece: &str, rect: PdfRect) {
        let count = piece.chars().count();
        if count == 0 {
            return;
        }
        let sub_w = (rect.w_pt / (count as f64)).max(0.5);
        for (idx, ch) in piece.chars().enumerate() {
            if ch == '\0' || (ch.is_control() && ch != '\t') {
                continue;
            }
            let normalized = if ch == '\t' || ch == '\u{00A0}' {
                ' '
            } else {
                ch
            };
            self.text.push(normalized);
            self.char_rects.push(PdfRect {
                x_pt: rect.x_pt + (idx as f64) * sub_w,
                y_pt: rect.y_pt,
                w_pt: sub_w,
                h_pt: rect.h_pt,
            });
        }
    }
}

impl<'a> Device<'a> for TextExtractDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(
        &mut self,
        glyph_run: &GlyphRun<'_, 'a>,
        props: DrawProps<'a>,
        _draw_mode: &DrawMode,
    ) {
        for g in glyph_run.glyphs() {
            let unicode = extract_glyph_string(g);
            let Some(text) = unicode else {
                continue;
            };
            if text.is_empty() {
                continue;
            }

            let adv = match &**g {
                Glyph::Outline(og) => f64::from(og.advance_width().unwrap_or(500.0)),
                Glyph::Type3(t3) => f64::from(t3.advance_width().unwrap_or(500.0)),
            }
            .clamp(120.0, 2000.0);

            let glyph_xform = props.transform * g.transform();
            let raw_box = Rect::new(0.0, -220.0, adv, 800.0);
            let mapped = glyph_xform.transform_rect_bbox(raw_box);
            let x_pt = mapped.x0.clamp(0.0, self.page_w);
            let y_pt = mapped.y0.clamp(0.0, self.page_h);
            let w_pt = (mapped.width()).clamp(1.0, self.page_w);
            let h_pt = (mapped.height()).clamp(4.0, self.page_h);
            let cur_mid_y = y_pt + h_pt * 0.5;

            if let (Some(prev_x), Some(prev_y)) = (self.prev_end_x, self.prev_mid_y) {
                let line_jump = (cur_mid_y - prev_y).abs() > h_pt.max(self.prev_h) * 0.55;
                let word_gap = (x_pt - prev_x) > h_pt * 0.22;
                if (line_jump || word_gap) && !text.starts_with(char::is_whitespace) {
                    self.push_synthetic_space();
                }
            }

            self.append_glyph_str(
                &text,
                PdfRect {
                    x_pt,
                    y_pt,
                    w_pt,
                    h_pt,
                },
            );
            self.prev_end_x = Some(x_pt + w_pt);
            self.prev_mid_y = Some(cur_mid_y);
            self.prev_h = h_pt;
        }
    }
}

fn extract_glyph_string(glyph: &Glyph<'_>) -> Option<String> {
    if let Some(bf) = glyph.as_unicode() {
        return Some(match bf {
            BfString::Char(c) => c.to_string(),
            BfString::String(s) => s,
        });
    }
    let code = glyph.char_code();
    if (32..=126).contains(&code) || (160..=255).contains(&code) {
        return char::from_u32(code).map(|c| c.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn sample_text_pdf() -> Pdf {
        let stream = "BT /F1 14 Tf 36 140 Td (Halo MPlay Reader) Tj 0 -24 Td (Cetak PDF) Tj ET";
        let objs = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
            &format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
                stream.len()
            ),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        ];
        let mut out = Vec::from(b"%PDF-1.4\n".as_slice());
        let mut offsets = vec![0usize];
        for o in &objs {
            offsets.push(out.len());
            out.extend_from_slice(o.as_bytes());
        }
        let xref_pos = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets.iter().skip(1) {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        Pdf::new(Arc::new(out)).expect("PDF uji valid")
    }

    #[test]
    fn extracts_unicode_text_and_bounding_boxes_from_pdf_page() {
        let pdf = sample_text_pdf();
        let cache = InterpreterCache::new();
        let idx = extract_page_text_index(&pdf, &cache, 0).expect("teks terekstrak");
        assert!(idx.text.contains("Halo MPlay Reader"));
        assert!(idx.text.contains("Cetak PDF"));
        assert_eq!(idx.text.chars().count(), idx.char_rects.len());
        assert!(idx.char_rects.iter().all(|r| r.w_pt > 0.0 && r.h_pt > 0.0));
    }

    #[test]
    fn returns_none_for_shape_or_scan_pdf_without_text() {
        let stream = "0.2 0.3 0.9 rg 10 10 100 50 re f";
        let objs = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>\nendobj\n",
            &format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
                stream.len()
            ),
        ];
        let mut out = Vec::from(b"%PDF-1.4\n".as_slice());
        let mut offsets = vec![0usize];
        for o in &objs {
            offsets.push(out.len());
            out.extend_from_slice(o.as_bytes());
        }
        let xref_pos = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets.iter().skip(1) {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        let pdf = Pdf::new(Arc::new(out)).expect("PDF uji valid");
        let cache = InterpreterCache::new();
        assert!(extract_page_text_index(&pdf, &cache, 0).is_none());
    }
}
