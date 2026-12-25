//! Parser CommonMark + GFM (via `pulldown-cmark`) serta pembungkus berkas teks `.txt`
//! menjadi daftar blok terstruktur dan outline navigasi untuk UI Slint.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use super::{
    MarkdownMetadata, MdBlock, MdLink, OutlineItem, TableAlignment, calc_reading_minutes,
    parser_helpers::{
        extract_frontmatter, extract_html_img, extract_svg_fragment, heading_num, latex_to_unicode,
        map_align, parse_callout, preprocess_latex_delimiters, slugify,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub metadata: MarkdownMetadata,
    pub blocks: Vec<MdBlock>,
    pub outline: Vec<OutlineItem>,
    pub raw_lines: Vec<String>,
}

pub fn parse_document(
    file_name: &str,
    file_size_bytes: u64,
    content: &str,
    is_plain_text: bool,
) -> ParsedDocument {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let raw_lines: Vec<String> = clean.lines().map(ToString::to_string).collect();
    let line_count = raw_lines.len().max(usize::from(!clean.is_empty()));
    let word_count = clean.split_whitespace().count();

    if is_plain_text {
        let blocks = raw_lines
            .iter()
            .enumerate()
            .map(|(i, text)| MdBlock::PlainTextLine {
                line_number: i + 1,
                text: text.clone(),
            })
            .collect();
        return ParsedDocument {
            metadata: MarkdownMetadata {
                file_name: file_name.to_string(),
                title: file_name.to_string(),
                line_count,
                word_count,
                heading_count: 0,
                reading_minutes: calc_reading_minutes(word_count),
                file_size_bytes,
                is_plain_text: true,
            },
            blocks,
            outline: Vec::new(),
            raw_lines,
        };
    }

    let (frontmatter_title, body) = extract_frontmatter(clean);
    let normalized_body = preprocess_latex_delimiters(body);
    let mut builder = MdBuilder::default();
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_HEADING_ATTRIBUTES;
    for ev in Parser::new_ext(&normalized_body, opts) {
        builder.push_event(ev);
    }
    builder.finish();

    let title = frontmatter_title
        .or_else(|| builder.outline.first().map(|h| h.title.clone()))
        .unwrap_or_else(|| file_name.to_string());
    let heading_count = builder.outline.len();

    ParsedDocument {
        metadata: MarkdownMetadata {
            file_name: file_name.to_string(),
            title,
            line_count,
            word_count,
            heading_count,
            reading_minutes: calc_reading_minutes(word_count),
            file_size_bytes,
            is_plain_text: false,
        },
        blocks: builder.blocks,
        outline: builder.outline,
        raw_lines,
    }
}

#[derive(Default)]
struct ListFrame {
    ordered: bool,
    next_index: usize,
}

#[derive(Default)]
struct MdBuilder {
    blocks: Vec<MdBlock>,
    outline: Vec<OutlineItem>,
    buf: String,
    links: Vec<MdLink>,
    active_link: Option<(String, String)>,
    active_image: Option<(String, String)>,
    heading_level: Option<u8>,
    code_lang: Option<String>,
    in_quote: bool,
    list_stack: Vec<ListFrame>,
    in_item: bool,
    item_checked: Option<bool>,
    table_aligns: Vec<TableAlignment>,
    table_cells: Vec<String>,
    in_table: bool,
    in_table_head: bool,
    in_table_cell: bool,
    in_html_block: bool,
}

impl MdBuilder {
    fn push_event(&mut self, ev: Event<'_>) {
        match ev {
            Event::Start(tag) => self.on_start(tag),
            Event::End(end) => self.on_end(end),
            Event::Text(t) => self.push_text(&t),
            Event::Code(c) => self.push_inline_code(&c),
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_text("\n"),
            Event::Rule => self.blocks.push(MdBlock::ThematicBreak),
            Event::TaskListMarker(checked) => self.item_checked = Some(checked),
            Event::Html(html) | Event::InlineHtml(html) => self.on_html(&html),
            Event::FootnoteReference(name) => self.push_text(&format!("[^{name}]")),
            Event::InlineMath(m) => self.push_text(&latex_to_unicode(&m)),
            Event::DisplayMath(m) => self.push_display_math(&m),
        }
    }

    fn finish(&mut self) {
        if self.in_html_block && !self.buf.trim().is_empty() {
            self.flush_html_buffer();
        }
        self.buf.clear();
    }

    fn on_start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.heading_level = Some(heading_num(level));
                self.reset_inline();
            }
            Tag::Paragraph if !self.in_item && !self.in_quote => self.reset_inline(),
            Tag::CodeBlock(kind) => {
                self.code_lang = Some(match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                });
                self.reset_inline();
            }
            Tag::BlockQuote(_) => {
                self.in_quote = true;
                self.reset_inline();
            }
            Tag::List(start) => self.list_stack.push(ListFrame {
                ordered: start.is_some(),
                next_index: usize::try_from(start.unwrap_or(1)).unwrap_or(1),
            }),
            Tag::Item => {
                self.in_item = true;
                self.item_checked = None;
                self.reset_inline();
            }
            Tag::Table(aligns) => {
                self.in_table = true;
                self.table_aligns = aligns.into_iter().map(map_align).collect();
            }
            Tag::TableHead => {
                self.in_table_head = true;
                self.table_cells.clear();
            }
            Tag::TableRow => self.table_cells.clear(),
            Tag::TableCell => {
                self.in_table_cell = true;
                self.buf.clear();
            }
            Tag::Link { dest_url, .. } => {
                self.active_link = Some((String::new(), dest_url.to_string()));
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.active_image = Some((dest_url.to_string(), title.to_string()));
            }
            Tag::HtmlBlock => {
                self.in_html_block = true;
                self.buf.clear();
            }
            _ => {}
        }
    }

    fn on_end(&mut self, end: TagEnd) {
        match end {
            TagEnd::Heading(_) => self.flush_heading(),
            TagEnd::Paragraph if !self.in_item && !self.in_quote => self.flush_paragraph(),
            TagEnd::CodeBlock => self.flush_code_block(),
            TagEnd::BlockQuote(_) => self.flush_blockquote(),
            TagEnd::List(_) => {
                self.list_stack.pop();
            }
            TagEnd::Item => self.flush_list_item(),
            TagEnd::TableCell => {
                self.in_table_cell = false;
                self.table_cells.push(self.buf.trim().to_string());
                self.buf.clear();
            }
            TagEnd::TableHead => {
                self.in_table_head = false;
                if !self.table_cells.is_empty() {
                    self.blocks.push(MdBlock::TableHeader {
                        cells: std::mem::take(&mut self.table_cells),
                        alignments: self.table_aligns.clone(),
                    });
                }
            }
            TagEnd::TableRow => {
                if !self.table_cells.is_empty() {
                    self.blocks.push(MdBlock::TableRow {
                        cells: std::mem::take(&mut self.table_cells),
                        alignments: self.table_aligns.clone(),
                    });
                }
            }
            TagEnd::Table => {
                self.in_table = false;
                self.table_aligns.clear();
            }
            TagEnd::Link => {
                if let Some((label, url)) = self.active_link.take()
                    && !url.is_empty()
                {
                    self.links.push(MdLink { label, url });
                }
            }
            TagEnd::Image => self.flush_image(),
            TagEnd::HtmlBlock => {
                self.in_html_block = false;
                self.flush_html_buffer();
            }
            _ => {}
        }
    }

    fn push_text(&mut self, txt: &str) {
        if let Some((_, ref mut label)) = self.active_image {
            label.push_str(txt);
            return;
        }
        if let Some((ref mut label, _)) = self.active_link {
            label.push_str(txt);
        }
        self.buf.push_str(txt);
    }

    fn push_inline_code(&mut self, code: &str) {
        let wrapped = format!("`{code}`");
        self.push_text(&wrapped);
    }

    fn on_html(&mut self, html: &str) {
        if self.in_html_block {
            self.buf.push_str(html);
            return;
        }
        if let Some(svg) = extract_svg_fragment(html) {
            self.blocks.push(MdBlock::Diagram {
                kind: "svg".into(),
                source: svg,
            });
        }
    }

    fn flush_html_buffer(&mut self) {
        let raw = std::mem::take(&mut self.buf);
        if let Some(svg) = extract_svg_fragment(&raw) {
            self.blocks.push(MdBlock::Diagram {
                kind: "svg".into(),
                source: svg,
            });
        } else if let Some((src, alt)) = extract_html_img(&raw) {
            self.blocks.push(MdBlock::Image {
                alt,
                src,
                title: String::new(),
            });
        }
    }

    fn flush_heading(&mut self) {
        let level = self.heading_level.take().unwrap_or(1);
        let text = self.buf.trim().to_string();
        self.reset_inline();
        if text.is_empty() {
            return;
        }
        let anchor = slugify(&text);
        let block_index = self.blocks.len();
        self.outline.push(OutlineItem {
            level,
            title: text.clone(),
            anchor: anchor.clone(),
            block_index,
        });
        self.blocks.push(MdBlock::Heading {
            level,
            text,
            anchor,
        });
    }

    fn flush_paragraph(&mut self) {
        let text = self.buf.trim().to_string();
        let links = std::mem::take(&mut self.links);
        self.buf.clear();
        if !text.is_empty() {
            self.blocks.push(MdBlock::Paragraph { text, links });
        }
    }

    fn flush_code_block(&mut self) {
        let lang = self.code_lang.take().unwrap_or_default();
        let code = self.buf.trim_end_matches(['\r', '\n']).to_string();
        self.reset_inline();
        if lang.eq_ignore_ascii_case("mermaid") {
            self.blocks.push(MdBlock::Diagram {
                kind: "mermaid".into(),
                source: code,
            });
        } else if matches!(lang.to_ascii_lowercase().as_str(), "math" | "latex" | "tex") {
            self.blocks.push(MdBlock::Diagram {
                kind: "math".into(),
                source: code,
            });
        } else {
            self.blocks.push(MdBlock::CodeBlock { lang, code });
        }
    }

    fn push_display_math(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if !self.in_item && !self.in_quote && !self.in_table_cell && !self.buf.trim().is_empty() {
            self.flush_paragraph();
        }
        self.blocks.push(MdBlock::Diagram {
            kind: "math".into(),
            source: trimmed.to_string(),
        });
    }

    fn flush_blockquote(&mut self) {
        self.in_quote = false;
        let raw = self.buf.trim().to_string();
        self.reset_inline();
        if raw.is_empty() {
            return;
        }
        let (callout_kind, text) = parse_callout(&raw);
        self.blocks.push(MdBlock::BlockQuote { text, callout_kind });
    }

    fn flush_list_item(&mut self) {
        self.in_item = false;
        let checked = self.item_checked.take();
        let text = self.buf.trim().to_string();
        let links = std::mem::take(&mut self.links);
        self.buf.clear();
        let depth = u8::try_from(self.list_stack.len().saturating_sub(1)).unwrap_or(0);
        let (ordered, index) = if let Some(frame) = self.list_stack.last_mut() {
            let idx = frame.next_index;
            frame.next_index = frame.next_index.saturating_add(1);
            (frame.ordered, idx)
        } else {
            (false, 1)
        };
        if !text.is_empty() {
            self.blocks.push(MdBlock::ListItem {
                ordered,
                index,
                depth,
                checked,
                text,
                links,
            });
        }
    }

    fn flush_image(&mut self) {
        let Some((src, title)) = self.active_image.take() else {
            return;
        };
        let alt = self.buf.trim().to_string();
        self.buf.clear();
        if !src.is_empty() {
            self.blocks.push(MdBlock::Image { alt, src, title });
        }
    }

    fn reset_inline(&mut self) {
        self.buf.clear();
        self.links.clear();
        self.active_link = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gfm_headings_tables_tasks_diagrams_and_images() {
        let md = "\
---
title: Panduan Lengkap
---
# Judul Utama

Teks dengan [Tautan](sub/doc.md) dan `kode`.

- [x] Tugas selesai
- [ ] Tugas tertunda

| Fitur | Status |
| :--- | ---: |
| Viewer | Aktif |

```mermaid
pie title Distribusi
  \"Video\" : 60
  \"Dokumen\" : 40
```

```rust
fn main() {}
```

![Diagram](assets/chart.png)
";
        let doc = parse_document("readme.md", 512, md, false);
        assert_eq!(doc.metadata.title, "Panduan Lengkap");
        assert_eq!(doc.outline.len(), 1);
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MdBlock::TableHeader { .. }))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MdBlock::TableRow { .. }))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MdBlock::Diagram { kind, .. } if kind == "mermaid"))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MdBlock::CodeBlock { lang, .. } if lang == "rust"))
        );
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b, MdBlock::Image { src, .. } if src == "assets/chart.png"))
        );
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            MdBlock::ListItem {
                checked: Some(true),
                ..
            }
        )));
    }

    #[test]
    fn parses_plain_text_preserving_empty_lines() {
        let doc = parse_document("catatan.txt", 30, "baris 1\n\nbaris 3", true);
        assert!(doc.metadata.is_plain_text);
        assert_eq!(doc.metadata.line_count, 3);
        assert_eq!(doc.blocks.len(), 3);
        assert!(doc.outline.is_empty());
    }
}
