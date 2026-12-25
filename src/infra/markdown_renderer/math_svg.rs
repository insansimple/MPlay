//! Perender formula matematika LaTeX pure-Rust menjadi SVG terstruktur untuk `resvg`.

use std::fmt::Write;

use super::math_ast::{MathNode, parse_latex};
use super::math_shapes::{draw_delim, layout_accent, layout_matrix};
use super::svg::xml_escape;

const BASE_FONT_PX: f64 = 10.5;
const MIN_SCRIPT_PX: f64 = 7.5;

#[derive(Clone)]
pub(super) struct MathBox {
    pub svg: String,
    pub width: f64,
    pub ascent: f64,
    pub descent: f64,
}

impl MathBox {
    fn height(&self) -> f64 {
        self.ascent + self.descent
    }
}

pub fn math_to_svg(source: &str, dark: bool) -> Result<String, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("formula kosong".into());
    }
    let ast = parse_latex(trimmed);
    let color = if dark { "#edf1fa" } else { "#25334a" };
    let rendered = layout_node(&ast, BASE_FONT_PX, color);
    if rendered.width <= 0.1 || rendered.height() <= 0.1 {
        return Err("gagal menyusun geometri formula".into());
    }

    let pad_x = 18.0;
    let pad_y = 10.0;
    let w = (rendered.width + pad_x * 2.0).max(40.0);
    let h = (rendered.height() + pad_y * 2.0).max(28.0);
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.1}\" height=\"{h:.1}\" viewBox=\"0 0 {w:.1} {h:.1}\">\
         <g transform=\"translate({pad_x:.1}, {pad_y:.1})\">{}</g></svg>",
        rendered.svg
    ))
}

pub(super) fn layout_node(node: &MathNode, font: f64, color: &str) -> MathBox {
    match node {
        MathNode::Row(items) => layout_row(items, font, color),
        MathNode::Lines(lines) => layout_lines(lines, font, color),
        MathNode::Space(px) => MathBox {
            svg: String::new(),
            width: *px * (font / BASE_FONT_PX),
            ascent: font * 0.75,
            descent: font * 0.2,
        },
        MathNode::Symbol {
            text,
            italic,
            big_op,
        } => layout_symbol(text, *italic, *big_op, font, color),
        MathNode::Frac { num, den } => layout_frac(num, den, font, color),
        MathNode::Sqrt { idx, body } => layout_sqrt(idx.as_deref(), body, font, color),
        MathNode::Script { base, sub, sup } => {
            layout_script(base, sub.as_deref(), sup.as_deref(), font, color)
        }
        MathNode::Paren { left, right, body } => layout_paren(left, right, body, font, color),
        MathNode::Matrix { delim, rows } => layout_matrix(*delim, rows, font, color),
        MathNode::Accent { kind, body } => layout_accent(*kind, body, font, color),
    }
}

fn layout_row(items: &[MathNode], font: f64, color: &str) -> MathBox {
    if items.is_empty() {
        return MathBox {
            svg: String::new(),
            width: 0.0,
            ascent: font * 0.75,
            descent: font * 0.2,
        };
    }
    let boxes: Vec<MathBox> = items.iter().map(|n| layout_node(n, font, color)).collect();
    let max_asc = boxes.iter().map(|b| b.ascent).fold(0.0_f64, f64::max);
    let max_desc = boxes.iter().map(|b| b.descent).fold(0.0_f64, f64::max);
    let mut svg = String::new();
    let mut x = 0.0;
    for b in boxes {
        let dy = max_asc - b.ascent;
        let _ = write!(
            svg,
            "<g transform=\"translate({x:.1}, {dy:.1})\">{}</g>",
            b.svg
        );
        x += b.width;
    }
    MathBox {
        svg,
        width: x,
        ascent: max_asc,
        descent: max_desc,
    }
}

fn layout_lines(lines: &[MathNode], font: f64, color: &str) -> MathBox {
    let boxes: Vec<MathBox> = lines.iter().map(|n| layout_node(n, font, color)).collect();
    let max_w = boxes.iter().map(|b| b.width).fold(0.0_f64, f64::max);
    let gap = font * 0.55;
    let mut total_h = 0.0;
    let mut svg = String::new();
    for (i, b) in boxes.iter().enumerate() {
        if i > 0 {
            total_h += gap;
        }
        let dx = (max_w - b.width) / 2.0;
        let _ = write!(
            svg,
            "<g transform=\"translate({dx:.1}, {total_h:.1})\">{}</g>",
            b.svg
        );
        total_h += b.height();
    }
    let half = total_h / 2.0;
    MathBox {
        svg,
        width: max_w,
        ascent: half + font * 0.25,
        descent: (half - font * 0.25).max(0.0),
    }
}

fn layout_symbol(text: &str, italic: bool, big_op: bool, font: f64, color: &str) -> MathBox {
    let f = if big_op && text.chars().count() == 1 {
        font * 1.35
    } else {
        font
    };
    let est_w = estimate_text_width(text, f);
    let asc = f * 0.82;
    let desc = f * 0.22;
    let style = if italic { " font-style=\"italic\"" } else { "" };
    let svg = format!(
        "<text x=\"0\" y=\"{asc:.1}\" font-family=\"IBM Plex Sans, Cambria Math, Segoe UI Symbol\" font-size=\"{f:.1}\"{style} fill=\"{color}\">{}</text>",
        xml_escape(text)
    );
    MathBox {
        svg,
        width: est_w,
        ascent: asc,
        descent: desc,
    }
}

fn estimate_text_width(text: &str, font: f64) -> f64 {
    let w: f64 =
        text.chars()
            .map(|ch| match ch {
                ' ' => font * 0.28,
                'i' | 'l' | '!' | '|' | '.' | ',' | ':' => font * 0.34,
                'm' | 'w' | 'M' | 'W' | '∑' | '∏' => font * 0.82,
                '+' | '−' | '=' | '<' | '>' | '≤' | '≥' | '≠' | '≈' | '±' | '×' | '÷' | '→'
                | '⇒' => font * 0.68,
                _ => font * 0.56,
            })
            .sum();
    w + font * 0.08
}

fn layout_frac(num: &MathNode, den: &MathNode, font: f64, color: &str) -> MathBox {
    let child_font = (font * 0.84).max(MIN_SCRIPT_PX);
    let n = layout_node(num, child_font, color);
    let d = layout_node(den, child_font, color);
    let inner_w = n.width.max(d.width) + 10.0;
    let pad = 3.0;
    let bar_gap = 2.5;
    let bar_y = n.height() + bar_gap;
    let den_y = bar_y + bar_gap;
    let axis = font * 0.28;
    let mut svg = String::new();
    let nx = pad + (inner_w - n.width) / 2.0;
    let dx = pad + (inner_w - d.width) / 2.0;
    let _ = write!(svg, "<g transform=\"translate({nx:.1}, 0)\">{}</g>", n.svg);
    let _ = write!(
        svg,
        "<line x1=\"{pad:.1}\" y1=\"{bar_y:.1}\" x2=\"{:.1}\" y2=\"{bar_y:.1}\" stroke=\"{color}\" stroke-width=\"1.2\"/>",
        pad + inner_w
    );
    let _ = write!(
        svg,
        "<g transform=\"translate({dx:.1}, {den_y:.1})\">{}</g>",
        d.svg
    );
    let total_h = den_y + d.height();
    let asc = bar_y + axis;
    MathBox {
        svg,
        width: inner_w + pad * 2.0,
        ascent: asc,
        descent: (total_h - asc).max(2.0),
    }
}

fn layout_sqrt(idx: Option<&MathNode>, body: &MathNode, font: f64, color: &str) -> MathBox {
    let b = layout_node(body, font, color);
    let top_pad = 3.0;
    let h = b.height() + top_pad;
    let hook_w = (font * 0.72).max(10.0);
    let idx_box = idx.map(|n| layout_node(n, (font * 0.62).max(MIN_SCRIPT_PX), color));
    let lead = idx_box
        .as_ref()
        .map_or(0.0, |ib| (ib.width - hook_w * 0.35).max(0.0));
    let total_w = lead + hook_w + b.width + 4.0;
    let hx = lead;
    let mut svg = String::new();
    if let Some(ib) = idx_box {
        let iy = (h * 0.42 - ib.height()).max(0.0);
        let _ = write!(svg, "<g transform=\"translate(0, {iy:.1})\">{}</g>", ib.svg);
    }
    let _ = write!(
        svg,
        "<path d=\"M {hx:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1} L {:.1} 1.5 L {:.1} 1.5\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>",
        h * 0.56,
        hx + hook_w * 0.32,
        h * 0.52,
        hx + hook_w * 0.58,
        h - 1.5,
        hx + hook_w,
        total_w - 1.5
    );
    let _ = write!(
        svg,
        "<g transform=\"translate({:.1}, {top_pad:.1})\">{}</g>",
        hx + hook_w + 2.0,
        b.svg
    );
    MathBox {
        svg,
        width: total_w,
        ascent: b.ascent + top_pad,
        descent: b.descent,
    }
}

fn layout_script(
    base: &MathNode,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    font: f64,
    color: &str,
) -> MathBox {
    let b = layout_node(base, font, color);
    let sf = (font * 0.68).max(MIN_SCRIPT_PX);
    let sub_b = sub.map(|n| layout_node(n, sf, color));
    let sup_b = sup.map(|n| layout_node(n, sf, color));
    let is_stacked = matches!(base, MathNode::Symbol { big_op: true, text, .. } if text != "∫");
    if is_stacked {
        return layout_stacked_limits(b, sub_b, sup_b);
    }
    let mut svg = format!("<g>{}</g>", b.svg);
    let sup_shift = font * 0.38;
    let sub_shift = font * 0.24;
    let mut extra_w = 0.0_f64;
    let mut max_asc = b.ascent;
    let mut max_desc = b.descent;
    if let Some(sp) = sup_b {
        let sp_asc = b.ascent + sup_shift + sp.ascent - font * 0.55;
        let dy = (b.ascent - sup_shift - sp.ascent).min(0.0);
        if dy < 0.0 {
            max_asc = max_asc.max(b.ascent - dy);
            let _ = sp_asc;
        }
        let target_y = max_asc - b.ascent - sup_shift + b.ascent - sp.ascent;
        let _ = write!(
            svg,
            "<g transform=\"translate({:.1}, {:.1})\">{}</g>",
            b.width,
            target_y.max(-sup_shift),
            sp.svg
        );
        extra_w = extra_w.max(sp.width);
    }
    if let Some(sb) = sub_b {
        let y = b.ascent + sub_shift - sb.ascent * 0.65;
        max_desc = max_desc.max(y + sb.height() - max_asc);
        let _ = write!(
            svg,
            "<g transform=\"translate({:.1}, {:.1})\">{}</g>",
            b.width, y, sb.svg
        );
        extra_w = extra_w.max(sb.width);
    }
    MathBox {
        svg,
        width: b.width + extra_w + 1.5,
        ascent: max_asc,
        descent: max_desc,
    }
}

fn layout_stacked_limits(b: MathBox, sub_b: Option<MathBox>, sup_b: Option<MathBox>) -> MathBox {
    let w = b
        .width
        .max(sub_b.as_ref().map_or(0.0, |s| s.width))
        .max(sup_b.as_ref().map_or(0.0, |s| s.width));
    let mut y = 0.0;
    let mut svg = String::new();
    let sup_h = sup_b.as_ref().map_or(0.0, |s| s.height() + 2.0);
    if let Some(sp) = sup_b {
        let dx = (w - sp.width) / 2.0;
        let _ = write!(svg, "<g transform=\"translate({dx:.1}, 0)\">{}</g>", sp.svg);
        y += sup_h;
    }
    let _ = write!(
        svg,
        "<g transform=\"translate({:.1}, {y:.1})\">{}</g>",
        (w - b.width) / 2.0,
        b.svg
    );
    let asc = y + b.ascent;
    y += b.height();
    let mut desc = b.descent;
    if let Some(sb) = sub_b {
        let dx = (w - sb.width) / 2.0;
        let _ = write!(
            svg,
            "<g transform=\"translate({dx:.1}, {:.1})\">{}</g>",
            y + 2.0,
            sb.svg
        );
        desc += sb.height() + 2.0;
    }
    MathBox {
        svg,
        width: w,
        ascent: asc,
        descent: desc,
    }
}

fn layout_paren(left: &str, right: &str, body: &MathNode, font: f64, color: &str) -> MathBox {
    let b = layout_node(body, font, color);
    let h = b.height().max(font);
    let lw = if left.is_empty() { 0.0 } else { 7.0 };
    let rw = if right.is_empty() { 0.0 } else { 7.0 };
    let mut svg = String::new();
    if !left.is_empty() {
        draw_delim(&mut svg, left, 0.0, h, color);
    }
    let _ = write!(svg, "<g transform=\"translate({lw:.1}, 0)\">{}</g>", b.svg);
    if !right.is_empty() {
        draw_delim(&mut svg, right, lw + b.width, h, color);
    }
    MathBox {
        svg,
        width: lw + b.width + rw,
        ascent: b.ascent,
        descent: b.descent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_quadratic_fraction_sqrt_and_matrix_to_svg() {
        let svg1 = math_to_svg(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", false)
            .expect("kuadrat harus sukses");
        assert!(svg1.contains("<svg") && svg1.contains("<line") && svg1.contains("<path"));

        let svg2 = math_to_svg(r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}", true)
            .expect("matriks harus sukses");
        assert!(svg2.contains("<svg") && svg2.contains("#edf1fa"));
    }
}
