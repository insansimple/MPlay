//! Mesin paginasi SVG mode cetak terang untuk dokumen Markdown & Teks (`.md`, `.markdown`, `.txt`).

use crate::domain::{
    markdown::MdBlock,
    print::{PrintJobConfig, PrintOrientation},
};
use crate::infra::markdown_renderer::{LoadedMarkdown, RenderedAsset, svg::xml_escape};

use super::canvas::paper_pt_with_orientation;

const PT_PER_MM: f64 = 72.0 / 25.4;

pub(super) struct ImagePatch {
    pub x_pt: f64,
    pub y_pt: f64,
    pub w_pt: f64,
    pub h_pt: f64,
    pub asset: RenderedAsset,
}

pub(super) struct PaginatedPage {
    pub svg_body: String,
    pub patches: Vec<ImagePatch>,
}

struct LayoutCursor<'a> {
    loaded: &'a LoadedMarkdown,
    margin_pt: f64,
    content_w: f64,
    y_top: f64,
    y_bottom: f64,
    y: f64,
    svg_body: String,
    patches: Vec<ImagePatch>,
    pages: Vec<PaginatedPage>,
}

impl<'a> LayoutCursor<'a> {
    fn new(
        loaded: &'a LoadedMarkdown,
        paper_w_pt: f64,
        paper_h_pt: f64,
        margin_pt: f64,
        has_footer: bool,
    ) -> Self {
        let footer_reserve = if has_footer { 22.0 } else { 0.0 };
        let m = margin_pt.max(12.0).min(paper_w_pt * 0.25);
        Self {
            loaded,
            margin_pt: m,
            content_w: (paper_w_pt - m * 2.0).max(120.0),
            y_top: m,
            y_bottom: (paper_h_pt - m - footer_reserve).max(m + 80.0),
            y: m,
            svg_body: String::new(),
            patches: Vec::new(),
            pages: Vec::new(),
        }
    }

    fn ensure_space(&mut self, needed_h: f64) {
        if self.y + needed_h > self.y_bottom && self.y > self.y_top + 1.0 {
            self.flush_page();
        }
    }

    fn flush_page(&mut self) {
        self.pages.push(PaginatedPage {
            svg_body: std::mem::take(&mut self.svg_body),
            patches: std::mem::take(&mut self.patches),
        });
        self.y = self.y_top;
    }

    fn finish(mut self) -> Vec<PaginatedPage> {
        if !self.svg_body.is_empty() || !self.patches.is_empty() || self.pages.is_empty() {
            self.flush_page();
        }
        self.pages
    }
}

pub(super) fn paginate_loaded_markdown(
    loaded: &LoadedMarkdown,
    raw_source_mode: bool,
    config: &PrintJobConfig,
) -> (Vec<PaginatedPage>, f64, f64, bool) {
    let landscape = config.orientation == PrintOrientation::Landscape;
    let (paper_w_pt, paper_h_pt) = paper_pt_with_orientation(config.paper_size, landscape);
    let margin_pt = config.margin_preset.margin_mm() * PT_PER_MM;
    let mut cur = LayoutCursor::new(
        loaded,
        paper_w_pt,
        paper_h_pt,
        margin_pt,
        config.include_header_footer,
    );

    if raw_source_mode || loaded.metadata.is_plain_text {
        layout_raw_lines(&mut cur, &loaded.raw_lines);
    } else {
        layout_markdown_blocks(&mut cur);
    }
    (cur.finish(), paper_w_pt, paper_h_pt, landscape)
}

fn layout_raw_lines(cur: &mut LayoutCursor<'_>, lines: &[String]) {
    let font_sz = 9.5;
    let line_h = 14.0;
    let num_w = 34.0;
    let max_chars = ((cur.content_w - num_w - 8.0) / (font_sz * 0.60))
        .floor()
        .max(20.0) as usize;
    for (i, raw) in lines.iter().enumerate() {
        let wrapped = wrap_text(raw, max_chars);
        let rows = wrapped.len().max(1);
        cur.ensure_space(rows as f64 * line_h + 2.0);
        let x0 = cur.margin_pt;
        let ln = i + 1;
        cur.svg_body.push_str(&format!(
            r##"<text x="{x0:.1}" y="{:.1}" fill="#64748B" font-family="IBM Plex Mono" font-size="8.5">{ln}</text>"##,
            cur.y + font_sz
        ));
        for wline in &wrapped {
            let esc = xml_escape(wline);
            cur.svg_body.push_str(&format!(
                r##"<text x="{:.1}" y="{:.1}" fill="#181B20" font-family="IBM Plex Mono" font-size="{font_sz}">{esc}</text>"##,
                x0 + num_w,
                cur.y + font_sz
            ));
            cur.y += line_h;
        }
    }
}

fn layout_markdown_blocks(cur: &mut LayoutCursor<'_>) {
    for (idx, blk) in cur.loaded.blocks.iter().enumerate() {
        match blk {
            MdBlock::Heading { level, text, .. } => emit_heading(cur, *level, text),
            MdBlock::Paragraph { text, .. } => emit_paragraph(cur, text, 10.5, "#181B20", 0.0),
            MdBlock::CodeBlock { lang, code } => emit_code_block(cur, lang, code),
            MdBlock::BlockQuote { text, callout_kind } => {
                emit_blockquote(cur, text, callout_kind.as_deref());
            }
            MdBlock::ListItem {
                ordered,
                index,
                depth,
                checked,
                text,
                ..
            } => emit_list_item(cur, *ordered, *index, *depth, *checked, text),
            MdBlock::TableHeader { cells, .. } => emit_table_row(cur, cells, true),
            MdBlock::TableRow { cells, .. } => emit_table_row(cur, cells, false),
            MdBlock::Image { alt, src, .. }
            | MdBlock::Diagram {
                kind: alt,
                source: src,
            } => {
                let caption = if matches!(blk, MdBlock::Image { .. }) {
                    if alt.is_empty() { src } else { alt }
                } else {
                    ""
                };
                emit_visual_block(cur, idx, caption, src);
            }
            MdBlock::ThematicBreak => {
                cur.ensure_space(14.0);
                let y = cur.y + 6.0;
                cur.svg_body.push_str(&format!(
                    r##"<line x1="{:.1}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#CBD5E1" stroke-width="1"/>"##,
                    cur.margin_pt,
                    cur.margin_pt + cur.content_w
                ));
                cur.y += 14.0;
            }
            MdBlock::PlainTextLine { text, .. } => emit_paragraph(cur, text, 9.5, "#181B20", 0.0),
        }
    }
}

fn emit_heading(cur: &mut LayoutCursor<'_>, level: u8, text: &str) {
    let font_sz = match level {
        1 => 18.0,
        2 => 14.5,
        3 => 12.2,
        _ => 10.8,
    };
    let line_h = font_sz * 1.4;
    let max_chars = (cur.content_w / (font_sz * 0.54)).floor().max(16.0) as usize;
    let lines = wrap_text(text, max_chars);
    let block_h = (lines.len() as f64) * line_h + if level <= 2 { 10.0 } else { 6.0 };
    cur.ensure_space(block_h);
    cur.y += 4.0;
    for line in &lines {
        let esc = xml_escape(line);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="#0F172A" font-family="IBM Plex Sans" font-weight="600" font-size="{font_sz}">{esc}</text>"##,
            cur.margin_pt,
            cur.y + font_sz
        ));
        cur.y += line_h;
    }
    if level <= 2 {
        cur.svg_body.push_str(&format!(
            r##"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#CBD5E1" stroke-width="0.9"/>"##,
            cur.margin_pt,
            cur.y + 1.0,
            cur.margin_pt + cur.content_w,
            cur.y + 1.0
        ));
        cur.y += 5.0;
    }
    cur.y += 4.0;
}

fn emit_paragraph(cur: &mut LayoutCursor<'_>, text: &str, font_sz: f64, color: &str, indent: f64) {
    let line_h = font_sz * 1.5;
    let avail = (cur.content_w - indent).max(80.0);
    let max_chars = (avail / (font_sz * 0.52)).floor().max(18.0) as usize;
    let lines = wrap_text(text, max_chars);
    for line in &lines {
        cur.ensure_space(line_h);
        let esc = xml_escape(line);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="{color}" font-family="IBM Plex Sans" font-size="{font_sz}">{esc}</text>"##,
            cur.margin_pt + indent,
            cur.y + font_sz
        ));
        cur.y += line_h;
    }
    cur.y += 5.0;
}

fn emit_blockquote(cur: &mut LayoutCursor<'_>, text: &str, kind: Option<&str>) {
    let font_sz = 10.0;
    let line_h = 15.0;
    let pad = 12.0;
    let max_chars = ((cur.content_w - pad * 2.0) / (font_sz * 0.52))
        .floor()
        .max(18.0) as usize;
    let lines = wrap_text(text, max_chars);
    let extra_title = if kind.is_some() { 14.0 } else { 0.0 };
    let total_h = (lines.len() as f64) * line_h + extra_title + 10.0;
    cur.ensure_space(total_h.min(cur.y_bottom - cur.y_top));

    let bar_color = match kind {
        Some("WARNING" | "CAUTION") => "#D97706",
        Some("TIP") => "#16A34A",
        _ => "#3B82F6",
    };
    let y0 = cur.y;
    let rect_h = total_h - 4.0;
    cur.svg_body.push_str(&format!(
        r##"<rect x="{:.1}" y="{y0:.1}" width="{:.1}" height="{rect_h:.1}" rx="3" fill="#F8FAFC" stroke="#E2E8F0" stroke-width="0.8"/>"##,
        cur.margin_pt,
        cur.content_w
    ));
    cur.svg_body.push_str(&format!(
        r##"<rect x="{:.1}" y="{y0:.1}" width="3" height="{rect_h:.1}" fill="{bar_color}"/>"##,
        cur.margin_pt
    ));
    cur.y += 5.0;
    if let Some(k) = kind {
        let esc = xml_escape(k);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="{bar_color}" font-family="IBM Plex Sans" font-weight="600" font-size="8.5">{esc}</text>"##,
            cur.margin_pt + pad,
            cur.y + 8.5
        ));
        cur.y += 14.0;
    }
    for line in &lines {
        let esc = xml_escape(line);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="#334155" font-family="IBM Plex Sans" font-size="{font_sz}">{esc}</text>"##,
            cur.margin_pt + pad,
            cur.y + font_sz
        ));
        cur.y += line_h;
    }
    cur.y += 8.0;
}

fn emit_list_item(
    cur: &mut LayoutCursor<'_>,
    ordered: bool,
    index: usize,
    depth: u8,
    checked: Option<bool>,
    text: &str,
) {
    let indent = f64::from(depth) * 14.0;
    let bullet_w = 18.0;
    let font_sz = 10.5;
    let line_h = 15.5;
    let avail = (cur.content_w - indent - bullet_w).max(80.0);
    let max_chars = (avail / (font_sz * 0.52)).floor().max(16.0) as usize;
    let lines = wrap_text(text, max_chars);

    cur.ensure_space(line_h);
    let bx = cur.margin_pt + indent;
    let by = cur.y;
    if let Some(done) = checked {
        let fill = if done { "#2563EB" } else { "#FFFFFF" };
        cur.svg_body.push_str(&format!(
            r##"<rect x="{bx:.1}" y="{:.1}" width="9" height="9" rx="1.5" fill="{fill}" stroke="#64748B" stroke-width="0.9"/>"##,
            by + 3.0
        ));
    } else if ordered {
        cur.svg_body.push_str(&format!(
            r##"<text x="{bx:.1}" y="{:.1}" fill="#2563EB" font-family="IBM Plex Mono" font-size="9.5">{index}.</text>"##,
            by + font_sz
        ));
    } else {
        cur.svg_body.push_str(&format!(
            r##"<circle cx="{:.1}" cy="{:.1}" r="2.2" fill="#2563EB"/>"##,
            bx + 4.0,
            by + font_sz * 0.65
        ));
    }

    for line in &lines {
        cur.ensure_space(line_h);
        let esc = xml_escape(line);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" fill="#181B20" font-family="IBM Plex Sans" font-size="{font_sz}">{esc}</text>"##,
            bx + bullet_w,
            cur.y + font_sz
        ));
        cur.y += line_h;
    }
    cur.y += 2.0;
}

fn emit_code_block(cur: &mut LayoutCursor<'_>, lang: &str, code: &str) {
    let font_sz = 8.8;
    let line_h = 13.0;
    let pad = 8.0;
    let max_chars = ((cur.content_w - pad * 2.0) / (font_sz * 0.60))
        .floor()
        .max(20.0) as usize;
    let mut wrapped = Vec::new();
    for raw in code.lines() {
        wrapped.extend(wrap_text(raw, max_chars));
    }
    if wrapped.is_empty() {
        wrapped.push(String::new());
    }

    let mut chunk_start = 0usize;
    while chunk_start < wrapped.len() {
        let avail_h = (cur.y_bottom - cur.y - pad * 2.0 - 14.0).max(line_h);
        let max_lines = (avail_h / line_h).floor().max(1.0) as usize;
        let end = (chunk_start + max_lines).min(wrapped.len());
        let slice = &wrapped[chunk_start..end];
        let hdr_h = if chunk_start == 0 && !lang.is_empty() {
            14.0
        } else {
            0.0
        };
        let box_h = (slice.len() as f64) * line_h + pad * 2.0 + hdr_h;

        cur.ensure_space(box_h);
        let y0 = cur.y;
        cur.svg_body.push_str(&format!(
            r##"<rect x="{:.1}" y="{y0:.1}" width="{:.1}" height="{box_h:.1}" rx="3" fill="#F4F6F8" stroke="#D0D7DE" stroke-width="0.8"/>"##,
            cur.margin_pt,
            cur.content_w
        ));
        cur.y += pad;
        if hdr_h > 0.0 {
            let esc_lang = xml_escape(lang);
            cur.svg_body.push_str(&format!(
                r##"<text x="{:.1}" y="{:.1}" fill="#64748B" font-family="IBM Plex Mono" font-size="8">{esc_lang}</text>"##,
                cur.margin_pt + pad,
                cur.y + 8.0
            ));
            cur.y += hdr_h;
        }
        for line in slice {
            let esc = xml_escape(line);
            cur.svg_body.push_str(&format!(
                r##"<text x="{:.1}" y="{:.1}" fill="#181B20" font-family="IBM Plex Mono" font-size="{font_sz}">{esc}</text>"##,
                cur.margin_pt + pad,
                cur.y + font_sz
            ));
            cur.y += line_h;
        }
        cur.y += pad + 6.0;
        chunk_start = end;
        if chunk_start < wrapped.len() {
            cur.flush_page();
        }
    }
}

fn emit_table_row(cur: &mut LayoutCursor<'_>, cells: &[String], is_header: bool) {
    let cols = cells.len().max(1);
    let col_w = cur.content_w / (cols as f64);
    let font_sz = 9.0;
    let max_chars = ((col_w - 8.0) / (font_sz * 0.54)).floor().max(6.0) as usize;
    let mut col_lines: Vec<Vec<String>> = cells.iter().map(|c| wrap_text(c, max_chars)).collect();
    let max_rows = col_lines.iter().map(|v| v.len().max(1)).max().unwrap_or(1);
    let row_h = (max_rows as f64) * 13.0 + 8.0;
    cur.ensure_space(row_h);

    let bg = if is_header { "#EEF2F6" } else { "#FFFFFF" };
    let weight = if is_header { "600" } else { "400" };
    let y0 = cur.y;
    for (ci, lines) in col_lines.drain(..).enumerate() {
        let cx = cur.margin_pt + (ci as f64) * col_w;
        cur.svg_body.push_str(&format!(
            r##"<rect x="{cx:.1}" y="{y0:.1}" width="{col_w:.1}" height="{row_h:.1}" fill="{bg}" stroke="#CBD5E1" stroke-width="0.7"/>"##
        ));
        for (li, line) in lines.iter().enumerate() {
            let esc = xml_escape(line);
            cur.svg_body.push_str(&format!(
                r##"<text x="{:.1}" y="{:.1}" fill="#181B20" font-family="IBM Plex Sans" font-weight="{weight}" font-size="{font_sz}">{esc}</text>"##,
                cx + 5.0,
                y0 + 13.0 + (li as f64) * 13.0
            ));
        }
    }
    cur.y += row_h;
}

fn emit_visual_block(cur: &mut LayoutCursor<'_>, idx: usize, caption: &str, fallback: &str) {
    let Some(asset) = cur.loaded.assets.get(&idx).cloned() else {
        if !fallback.is_empty() {
            emit_paragraph(cur, fallback, 9.2, "#475569", 4.0);
        }
        return;
    };
    let max_h = (cur.y_bottom - cur.y_top) * 0.72;
    let src_w = f64::from(asset.width.max(1));
    let src_h = f64::from(asset.height.max(1));
    let scale = (cur.content_w / src_w).min(max_h / src_h).min(1.0);
    let w_pt = (src_w * scale).max(24.0);
    let h_pt = (src_h * scale).max(16.0);
    let cap_h = if caption.is_empty() { 0.0 } else { 14.0 };

    cur.ensure_space(h_pt + cap_h + 10.0);
    let x_pt = cur.margin_pt + (cur.content_w - w_pt) / 2.0;
    let y_pt = cur.y + 2.0;
    cur.patches.push(ImagePatch {
        x_pt,
        y_pt,
        w_pt,
        h_pt,
        asset,
    });
    cur.y += h_pt + 6.0;
    if !caption.is_empty() {
        let esc = xml_escape(caption);
        cur.svg_body.push_str(&format!(
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" fill="#475569" font-family="IBM Plex Sans" font-size="8.5">{esc}</text>"##,
            cur.margin_pt + cur.content_w / 2.0,
            cur.y + 9.0
        ));
        cur.y += 14.0;
    }
    cur.y += 4.0;
}

fn wrap_text(raw: &str, max_chars: usize) -> Vec<String> {
    let cap = max_chars.max(8);
    if raw.trim().is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in raw.split_whitespace() {
        let wlen = word.chars().count();
        let clen = current.chars().count();
        if clen == 0 {
            if wlen <= cap {
                current.push_str(word);
            } else {
                push_broken_word(word, cap, &mut out, &mut current);
            }
        } else if clen + 1 + wlen <= cap {
            current.push(' ');
            current.push_str(word);
        } else {
            out.push(std::mem::take(&mut current));
            if wlen <= cap {
                current.push_str(word);
            } else {
                push_broken_word(word, cap, &mut out, &mut current);
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn push_broken_word(word: &str, cap: usize, out: &mut Vec<String>, current: &mut String) {
    for ch in word.chars() {
        current.push(ch);
        if current.chars().count() >= cap {
            out.push(std::mem::take(current));
        }
    }
}
