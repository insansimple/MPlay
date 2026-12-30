//! Model domain murni untuk Penampil Dokumen Markdown & Teks (`.md`, `.markdown`, `.txt`).

pub mod parser;
mod parser_helpers;
pub mod tabs;

use std::path::{Path, PathBuf};

use thiserror::Error;

pub const MIN_MD_ZOOM: f64 = 0.5;
pub const MAX_MD_ZOOM: f64 = 2.5;
pub const DEFAULT_MD_ZOOM: f64 = 1.0;
pub const MD_ZOOM_STEP: f64 = 0.05;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MarkdownError {
    #[error("berkas dokumen tidak ditemukan: {0}")]
    NotFound(String),
    #[error("izin akses dokumen ditolak: {0}")]
    PermissionDenied(String),
    #[error("ukuran berkas dokumen melebihi batas aman: {0}")]
    TooLarge(String),
    #[error("gagal membaca berkas dokumen: {0}")]
    ReadFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarkdownMetadata {
    pub file_name: String,
    pub title: String,
    pub line_count: usize,
    pub word_count: usize,
    pub heading_count: usize,
    pub reading_minutes: usize,
    pub file_size_bytes: u64,
    pub is_plain_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub level: u8,
    pub title: String,
    pub anchor: String,
    pub block_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlignment {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdBlock {
    Heading {
        level: u8,
        text: String,
        anchor: String,
    },
    Paragraph {
        text: String,
        links: Vec<MdLink>,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    Diagram {
        kind: String,
        source: String,
    },
    BlockQuote {
        text: String,
        callout_kind: Option<String>,
    },
    ListItem {
        ordered: bool,
        index: usize,
        depth: u8,
        checked: Option<bool>,
        text: String,
        links: Vec<MdLink>,
    },
    TableHeader {
        cells: Vec<String>,
        alignments: Vec<TableAlignment>,
    },
    TableRow {
        cells: Vec<String>,
        alignments: Vec<TableAlignment>,
    },
    Image {
        alt: String,
        src: String,
        title: String,
    },
    ThematicBreak,
    PlainTextLine {
        line_number: usize,
        text: String,
    },
}

impl MdBlock {
    #[must_use]
    pub fn primary_text(&self) -> String {
        match self {
            Self::Heading { text, .. }
            | Self::Paragraph { text, .. }
            | Self::BlockQuote { text, .. }
            | Self::ListItem { text, .. }
            | Self::PlainTextLine { text, .. } => text.clone(),
            Self::CodeBlock { code, .. } => code.clone(),
            Self::Diagram { source, .. } => source.clone(),
            Self::TableHeader { cells, .. } | Self::TableRow { cells, .. } => cells.join(" | "),
            Self::Image { alt, src, .. } => {
                if alt.is_empty() {
                    src.clone()
                } else {
                    alt.clone()
                }
            }
            Self::ThematicBreak => String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownViewState {
    pub zoom: f64,
    pub fit_read_width: bool,
    pub raw_source_mode: bool,
    pub wrap_lines: bool,
    pub active_heading_idx: usize,
    pub top_block_index: usize,
    pub search_query: String,
    pub case_sensitive: bool,
    pub search_matches: Vec<usize>,
    pub total_occurrences: usize,
    pub active_match_idx: usize,
}

impl Default for MarkdownViewState {
    fn default() -> Self {
        Self {
            zoom: DEFAULT_MD_ZOOM,
            fit_read_width: true,
            raw_source_mode: false,
            wrap_lines: true,
            active_heading_idx: 0,
            top_block_index: 0,
            search_query: String::new(),
            case_sensitive: false,
            search_matches: Vec::new(),
            total_occurrences: 0,
            active_match_idx: 0,
        }
    }
}

impl MarkdownViewState {
    pub fn reset_for_document(&mut self, is_plain_text: bool, resume_block: Option<usize>) {
        self.zoom = DEFAULT_MD_ZOOM;
        self.fit_read_width = true;
        self.raw_source_mode = false;
        self.wrap_lines = is_plain_text || self.wrap_lines;
        self.active_heading_idx = 0;
        self.top_block_index = resume_block.unwrap_or(0);
        self.search_query.clear();
        self.search_matches.clear();
        self.total_occurrences = 0;
        self.active_match_idx = 0;
    }

    pub fn zoom_in(&mut self) {
        self.zoom = ((self.zoom + MD_ZOOM_STEP) * 20.0).round() / 20.0;
        self.zoom = self.zoom.clamp(MIN_MD_ZOOM, MAX_MD_ZOOM);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = ((self.zoom - MD_ZOOM_STEP) * 20.0).round() / 20.0;
        self.zoom = self.zoom.clamp(MIN_MD_ZOOM, MAX_MD_ZOOM);
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = DEFAULT_MD_ZOOM;
    }

    #[must_use]
    pub fn zoom_percent(&self) -> i32 {
        (self.zoom * 100.0).round() as i32
    }

    pub fn toggle_fit_width(&mut self) -> bool {
        self.fit_read_width = !self.fit_read_width;
        self.fit_read_width
    }

    pub fn toggle_raw_source(&mut self) -> bool {
        self.raw_source_mode = !self.raw_source_mode;
        self.raw_source_mode
    }

    pub fn toggle_wrap_lines(&mut self) -> bool {
        self.wrap_lines = !self.wrap_lines;
        self.wrap_lines
    }

    pub fn toggle_case_sensitive(&mut self) -> bool {
        self.case_sensitive = !self.case_sensitive;
        self.case_sensitive
    }

    pub fn update_search_for_mode(
        &mut self,
        query: &str,
        blocks: &[MdBlock],
        raw_lines: &[String],
        use_raw_lines: bool,
    ) {
        self.search_query = query.to_string();
        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.search_matches.clear();
            self.total_occurrences = 0;
            self.active_match_idx = 0;
            return;
        }
        let needle = if self.case_sensitive {
            trimmed.to_string()
        } else {
            trimmed.to_lowercase()
        };

        let mut matches = Vec::new();
        let mut total_occ = 0usize;
        if use_raw_lines {
            for (idx, line) in raw_lines.iter().enumerate() {
                let count = count_text_occurrences(line, &needle, self.case_sensitive);
                if count > 0 {
                    matches.push(idx);
                    total_occ += count;
                }
            }
        } else {
            for (idx, block) in blocks.iter().enumerate() {
                let text = block.primary_text();
                let count = count_text_occurrences(&text, &needle, self.case_sensitive);
                if count > 0 {
                    matches.push(idx);
                    total_occ += count;
                }
            }
        }
        self.search_matches = matches;
        self.total_occurrences = total_occ;
        self.active_match_idx = 0;
    }

    pub fn next_match(&mut self) -> Option<usize> {
        if self.search_matches.is_empty() {
            return None;
        }
        self.active_match_idx = (self.active_match_idx + 1) % self.search_matches.len();
        self.search_matches.get(self.active_match_idx).copied()
    }

    pub fn prev_match(&mut self) -> Option<usize> {
        if self.search_matches.is_empty() {
            return None;
        }
        let len = self.search_matches.len();
        self.active_match_idx = (self.active_match_idx + len - 1) % len;
        self.search_matches.get(self.active_match_idx).copied()
    }

    #[must_use]
    pub fn active_match_block(&self) -> Option<usize> {
        self.search_matches.get(self.active_match_idx).copied()
    }
}

#[must_use]
pub fn count_text_occurrences(haystack: &str, needle: &str, case_sensitive: bool) -> usize {
    if needle.is_empty() {
        return 0;
    }
    if case_sensitive {
        haystack.matches(needle).count()
    } else {
        let lower_hay = haystack.to_lowercase();
        let lower_needle = needle.to_lowercase();
        lower_hay.matches(&lower_needle).count()
    }
}

#[must_use]
pub fn is_remote_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[must_use]
pub fn is_plain_text_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
}

/// Menyelesaikan path relatif gambar/tautan lokal terhadap direktori berkas `.md` induk.
#[must_use]
pub fn resolve_relative_path(base_doc: &Path, raw_target: &str) -> Option<PathBuf> {
    let trimmed = raw_target.trim().trim_matches('<').trim_matches('>');
    if trimmed.is_empty() || trimmed.starts_with('#') || is_remote_url(trimmed) {
        return None;
    }
    let without_fragment = trimmed.split(['#', '?']).next().unwrap_or(trimmed).trim();
    if without_fragment.is_empty() {
        return None;
    }
    let candidate = Path::new(without_fragment);
    if candidate.is_absolute() {
        return Some(candidate.to_path_buf());
    }
    let parent = base_doc.parent()?;
    Some(parent.join(candidate))
}

#[must_use]
pub fn calc_reading_minutes(word_count: usize) -> usize {
    if word_count == 0 {
        0
    } else {
        word_count.div_ceil(200)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_clamps_within_bounds_and_formats_percent() {
        let mut st = MarkdownViewState::default();
        assert_eq!(st.zoom_percent(), 100);
        for _ in 0..30 {
            st.zoom_in();
        }
        assert_eq!(st.zoom_percent(), 250);
        for _ in 0..40 {
            st.zoom_out();
        }
        assert_eq!(st.zoom_percent(), 50);
        st.reset_zoom();
        assert_eq!(st.zoom_percent(), 100);
    }

    #[test]
    fn search_finds_and_cycles_matches_case_insensitively() {
        let blocks = vec![
            MdBlock::Heading {
                level: 1,
                text: "Pendahuluan MPlay".into(),
                anchor: "pendahuluan-mplay".into(),
            },
            MdBlock::Paragraph {
                text: "Paragraf biasa".into(),
                links: Vec::new(),
            },
            MdBlock::CodeBlock {
                lang: "rust".into(),
                code: "println!(\"mplay\");".into(),
            },
        ];
        let mut st = MarkdownViewState::default();
        st.update_search_for_mode("MPLAY", &blocks, &[], false);
        assert_eq!(st.search_matches, vec![0, 2]);
        assert_eq!(st.total_occurrences, 2);
        assert_eq!(st.active_match_block(), Some(0));
        assert_eq!(st.next_match(), Some(2));
        assert_eq!(st.prev_match(), Some(0));

        st.toggle_case_sensitive();
        st.update_search_for_mode("MPlay", &blocks, &["mplay".into(), "MPlay".into()], true);
        assert_eq!(st.search_matches, vec![1]);
        assert_eq!(st.total_occurrences, 1);
    }

    #[test]
    fn resolves_local_paths_and_detects_remote_urls() {
        assert!(is_remote_url("HTTPS://example.com/pic.png"));
        assert!(!is_remote_url("assets/diagram.svg"));

        let base = Path::new("docs/guide/readme.md");
        assert_eq!(
            resolve_relative_path(base, "./img/chart.png#top"),
            Some(PathBuf::from("docs/guide/./img/chart.png"))
        );
        assert_eq!(resolve_relative_path(base, "https://a.com/x.png"), None);
        assert_eq!(resolve_relative_path(base, "#bagian-1"), None);
        assert_eq!(calc_reading_minutes(0), 0);
        assert_eq!(calc_reading_minutes(201), 2);
    }
}
