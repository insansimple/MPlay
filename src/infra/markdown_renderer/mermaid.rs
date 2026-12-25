//! Dispatcher SVG pure-Rust untuk blok `mermaid` (chart & diagram).

use super::{mermaid_charts, mermaid_diagrams};

pub(super) struct MermaidPalette {
    pub bg: &'static str,
    pub surface: &'static str,
    pub border: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub secondary: &'static str,
}

impl MermaidPalette {
    const fn for_theme(dark: bool) -> Self {
        if dark {
            Self {
                bg: "#192030",
                surface: "#253047",
                border: "#2d3850",
                text: "#edf1fa",
                muted: "#9aa7bd",
                accent: "#788ff0",
                secondary: "#22bfb0",
            }
        } else {
            Self {
                bg: "#f5f7fc",
                surface: "#ffffff",
                border: "#e3e8f0",
                text: "#25334a",
                muted: "#718096",
                accent: "#647de8",
                secondary: "#16a899",
            }
        }
    }
}

pub fn mermaid_to_svg(source: &str, dark: bool) -> Result<String, String> {
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let Some(first) = lines.first() else {
        return Err("blok diagram mermaid kosong".into());
    };
    let head = first.to_ascii_lowercase();
    let pal = MermaidPalette::for_theme(dark);

    if head.starts_with("pie") {
        mermaid_charts::render_pie_svg(&lines, &pal)
    } else if head.starts_with("xychart") {
        mermaid_charts::render_xychart_svg(&lines, &pal)
    } else if head.starts_with("flowchart")
        || head.starts_with("graph")
        || head.starts_with("statediagram")
    {
        mermaid_diagrams::render_flowchart_svg(&lines, &pal)
    } else if head.starts_with("sequencediagram") {
        mermaid_diagrams::render_sequence_svg(&lines, &pal)
    } else {
        Err(format!(
            "tipe diagram '{first}' memakai fallback kode sumber"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::markdown_renderer::svg::rasterize_svg_str;

    #[test]
    fn renders_pie_xychart_flowchart_and_sequence_into_valid_svg() {
        let samples = [
            "pie title Media\n\"Video\" : 70\n\"PDF\" : 30",
            "xychart-beta\ntitle \"Bulan\"\nx-axis [Jan, Feb, Mar]\nbar [10, 25, 18]\nline [12, 20, 22]",
            "flowchart LR\nA[Input] --> B[Parser]\nB -->|ok| C[Viewer]",
            "sequenceDiagram\nUser->>App: Buka MD\nApp-->>User: Tampil",
        ];
        for src in samples {
            let svg = mermaid_to_svg(src, false).unwrap();
            let raster = rasterize_svg_str(&svg, 680).unwrap();
            assert!(raster.width > 100 && raster.height > 80);
        }
    }

    #[test]
    fn returns_clear_fallback_error_for_empty_or_unsupported_mermaid() {
        assert!(mermaid_to_svg("", true).is_err());
        assert!(mermaid_to_svg("gitGraph\ncommit", false).is_err());
    }
}
