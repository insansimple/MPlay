//! Pembantu geometri SVG untuk matriks, cases, kurung besar, dan aksen formula matematika.

use std::fmt::Write;

use super::math_ast::{AccentKind, MathNode, MatrixDelim};
use super::math_svg::{MathBox, layout_node};

pub(super) fn layout_matrix(
    delim: MatrixDelim,
    rows: &[Vec<MathNode>],
    font: f64,
    color: &str,
) -> MathBox {
    let cell_grid: Vec<Vec<MathBox>> = rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| layout_node(c, font * 0.92, color))
                .collect()
        })
        .collect();
    let cols = cell_grid.iter().map(Vec::len).max().unwrap_or(0);
    let mut col_w = vec![0.0_f64; cols];
    for r in &cell_grid {
        for (c, b) in r.iter().enumerate() {
            col_w[c] = col_w[c].max(b.width);
        }
    }
    let col_gap = 12.0;
    let row_gap = 6.0;
    let inner_w: f64 = col_w.iter().sum::<f64>() + col_gap * cols.saturating_sub(1) as f64;
    let mut y = 0.0;
    let mut body_svg = String::new();
    for (ri, r) in cell_grid.iter().enumerate() {
        if ri > 0 {
            y += row_gap;
        }
        let row_asc = r.iter().map(|b| b.ascent).fold(0.0_f64, f64::max);
        let row_desc = r.iter().map(|b| b.descent).fold(0.0_f64, f64::max);
        let mut x = 0.0;
        for (c, b) in r.iter().enumerate() {
            let dx = if delim == MatrixDelim::Cases {
                x
            } else {
                x + (col_w[c] - b.width) / 2.0
            };
            let dy = y + (row_asc - b.ascent);
            let _ = write!(
                body_svg,
                "<g transform=\"translate({dx:.1}, {dy:.1})\">{}</g>",
                b.svg
            );
            x += col_w[c] + col_gap;
        }
        y += row_asc + row_desc;
    }
    let (l_sym, r_sym) = match delim {
        MatrixDelim::Paren => ("(", ")"),
        MatrixDelim::Bracket => ("[", "]"),
        MatrixDelim::Pipe => ("|", "|"),
        MatrixDelim::Cases => ("{", ""),
        MatrixDelim::None => ("", ""),
    };
    let lw = if l_sym.is_empty() { 0.0 } else { 9.0 };
    let rw = if r_sym.is_empty() { 0.0 } else { 9.0 };
    let mut svg = String::new();
    if !l_sym.is_empty() {
        draw_delim(&mut svg, l_sym, 1.0, y, color);
    }
    let _ = write!(svg, "<g transform=\"translate({lw:.1}, 0)\">{body_svg}</g>");
    if !r_sym.is_empty() {
        draw_delim(&mut svg, r_sym, lw + inner_w + 2.0, y, color);
    }
    let half = y / 2.0;
    MathBox {
        svg,
        width: lw + inner_w + rw + 2.0,
        ascent: half + font * 0.25,
        descent: (half - font * 0.25).max(0.0),
    }
}

pub(super) fn draw_delim(svg: &mut String, kind: &str, x: f64, h: f64, color: &str) {
    let mid = h / 2.0;
    match kind {
        "(" => {
            let _ = write!(
                svg,
                "<path d=\"M {:.1} 1 Q {x:.1} {mid:.1} {:.1} {:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 5.0,
                x + 5.0,
                h - 1.0
            );
        }
        ")" => {
            let _ = write!(
                svg,
                "<path d=\"M {x:.1} 1 Q {:.1} {mid:.1} {x:.1} {:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 5.0,
                h - 1.0
            );
        }
        "[" => {
            let _ = write!(
                svg,
                "<path d=\"M {:.1} 1 L {x:.1} 1 L {x:.1} {:.1} L {:.1} {:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 5.0,
                h - 1.0,
                x + 5.0,
                h - 1.0
            );
        }
        "]" => {
            let _ = write!(
                svg,
                "<path d=\"M {x:.1} 1 L {:.1} 1 L {:.1} {:.1} L {x:.1} {:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 5.0,
                x + 5.0,
                h - 1.0,
                h - 1.0
            );
        }
        "|" => {
            let _ = write!(
                svg,
                "<line x1=\"{:.1}\" y1=\"1\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 3.0,
                x + 3.0,
                h - 1.0
            );
        }
        "{" => {
            let _ = write!(
                svg,
                "<path d=\"M {:.1} 1 Q {:.1} 1 {:.1} {:.1} L {:.1} {:.1} L {x:.1} {mid:.1} L {:.1} {:.1} L {:.1} {:.1} Q {:.1} {:.1} {:.1} {:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
                x + 6.0,
                x + 3.0,
                x + 3.0,
                mid * 0.45,
                x + 3.0,
                mid - 2.0,
                x + 3.0,
                mid + 2.0,
                x + 3.0,
                h - mid * 0.45,
                x + 3.0,
                h - 1.0,
                x + 6.0,
                h - 1.0
            );
        }
        _ => {}
    }
}

pub(super) fn layout_accent(kind: AccentKind, body: &MathNode, font: f64, color: &str) -> MathBox {
    let b = layout_node(body, font, color);
    let top_space = 4.0;
    let w = b.width.max(8.0);
    let mut svg = String::new();
    match kind {
        AccentKind::Overline | AccentKind::Bar => {
            let _ = write!(
                svg,
                "<line x1=\"0\" y1=\"2\" x2=\"{w:.1}\" y2=\"2\" stroke=\"{color}\" stroke-width=\"1.1\"/>"
            );
        }
        AccentKind::Hat => {
            let mid = w / 2.0;
            let _ = write!(
                svg,
                "<path d=\"M 1 4 L {mid:.1} 1 L {:.1} 4\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.1\"/>",
                w - 1.0
            );
        }
        AccentKind::VecArrow => {
            let _ = write!(
                svg,
                "<path d=\"M 0 2.5 L {w:.1} 2.5 M {:.1} 0.8 L {w:.1} 2.5 L {:.1} 4.2\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.0\"/>",
                w - 3.0,
                w - 3.0
            );
        }
    }
    let _ = write!(
        svg,
        "<g transform=\"translate(0, {top_space:.1})\">{}</g>",
        b.svg
    );
    MathBox {
        svg,
        width: w,
        ascent: b.ascent + top_space,
        descent: b.descent,
    }
}
