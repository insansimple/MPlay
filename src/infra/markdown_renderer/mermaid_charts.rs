//! Generator SVG untuk chart data Mermaid (`pie` dan `xychart-beta` / `xychart`).

use std::f64::consts::TAU;
use std::fmt::Write;

use super::mermaid::MermaidPalette;
use super::svg::xml_escape;

const CHART_PALETTE: &[&str] = &[
    "#647de8", "#16a899", "#e3b354", "#e36d75", "#5a9bd5", "#8f7ce8", "#48b584", "#d9825b",
];

struct XyChartData {
    title: String,
    y_title: String,
    x_labels: Vec<String>,
    bars: Vec<f64>,
    line_pts: Vec<f64>,
}

pub(super) fn render_pie_svg(lines: &[&str], pal: &MermaidPalette) -> Result<String, String> {
    let (title, slices) = parse_pie_slices(lines);
    if slices.is_empty() {
        return Err("data pie chart kosong".into());
    }
    let total: f64 = slices.iter().map(|(_, v)| *v).sum();
    if total <= 0.0 {
        return Err("total nilai pie chart bernilai nol".into());
    }

    let (w, h) = (680.0, (260.0_f64).max(80.0 + slices.len() as f64 * 26.0));
    let (cx, cy, r) = (
        165.0,
        h / 2.0 + if title.is_empty() { 0.0 } else { 12.0 },
        92.0,
    );
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\
         <rect width=\"{w}\" height=\"{h}\" rx=\"8\" fill=\"{}\" stroke=\"{}\"/>",
        pal.bg, pal.border
    );
    if !title.is_empty() {
        let _ = write!(
            svg,
            "<text x=\"{}\" y=\"30\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"15\" font-weight=\"600\" fill=\"{}\">{}</text>",
            w / 2.0,
            pal.text,
            xml_escape(&title)
        );
    }

    let mut angle = -TAU / 4.0;
    for (idx, (label, val)) in slices.iter().enumerate() {
        let frac = val / total;
        let sweep = frac * TAU;
        let color = CHART_PALETTE[idx % CHART_PALETTE.len()];
        draw_pie_slice(
            &mut svg,
            (cx, cy, r),
            (angle, sweep),
            slices.len() == 1,
            color,
            pal,
        );

        let ly = 64.0 + idx as f64 * 26.0;
        let pct = (frac * 100.0).round() as i32;
        let _ = write!(
            svg,
            "<rect x=\"320\" y=\"{:.1}\" width=\"14\" height=\"14\" rx=\"3\" fill=\"{color}\"/>\
             <text x=\"344\" y=\"{:.1}\" font-family=\"IBM Plex Sans\" font-size=\"13\" fill=\"{}\">{} ({pct}%)</text>",
            ly - 11.0,
            ly,
            pal.text,
            xml_escape(label)
        );
        angle += sweep;
    }
    svg.push_str("</svg>");
    Ok(svg)
}

fn parse_pie_slices(lines: &[&str]) -> (String, Vec<(String, f64)>) {
    let mut title = String::new();
    let mut slices = Vec::new();
    for &raw in lines.iter().skip(1) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("title") {
            title = rest.trim().trim_matches('"').to_string();
        } else if let Some((label, val)) = parse_pie_entry(line)
            && val > 0.0
        {
            slices.push((label, val));
        }
    }
    (title, slices)
}

fn draw_pie_slice(
    svg: &mut String,
    circle: (f64, f64, f64),
    arc: (f64, f64),
    is_single: bool,
    color: &str,
    pal: &MermaidPalette,
) {
    let (cx, cy, r) = circle;
    let (angle, sweep) = arc;
    if is_single {
        let _ = write!(
            svg,
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"{color}\"/>"
        );
        return;
    }
    let x1 = cx + r * angle.cos();
    let y1 = cy + r * angle.sin();
    let end = angle + sweep;
    let x2 = cx + r * end.cos();
    let y2 = cy + r * end.sin();
    let large = i32::from(sweep > std::f64::consts::PI);
    let _ = write!(
        svg,
        "<path d=\"M {cx:.1} {cy:.1} L {x1:.1} {y1:.1} A {r:.1} {r:.1} 0 {large} 1 {x2:.1} {y2:.1} Z\" fill=\"{color}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
        pal.bg
    );
}

pub(super) fn render_xychart_svg(lines: &[&str], pal: &MermaidPalette) -> Result<String, String> {
    let data = parse_xychart_data(lines);
    let n = data
        .x_labels
        .len()
        .max(data.bars.len())
        .max(data.line_pts.len());
    if n == 0 {
        return Err("data xychart kosong".into());
    }
    let max_val = data
        .bars
        .iter()
        .chain(data.line_pts.iter())
        .copied()
        .fold(0.0_f64, f64::max)
        .max(1.0);

    let w = (680.0_f64).max(120.0 + n as f64 * 64.0);
    let h = 320.0;
    let plot = (68.0, 50.0, w - 96.0, h - 104.0);

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\
         <rect width=\"{w}\" height=\"{h}\" rx=\"8\" fill=\"{}\" stroke=\"{}\"/>",
        pal.bg, pal.border
    );
    draw_xychart_header_and_grid(&mut svg, &data, w, plot, max_val, pal);
    draw_xychart_series(&mut svg, &data, n, plot, max_val, pal);
    svg.push_str("</svg>");
    Ok(svg)
}

fn parse_xychart_data(lines: &[&str]) -> XyChartData {
    let mut data = XyChartData {
        title: String::new(),
        y_title: String::new(),
        x_labels: Vec::new(),
        bars: Vec::new(),
        line_pts: Vec::new(),
    };
    for &raw in lines.iter().skip(1) {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        if let Some(t) = trimmed.strip_prefix("title") {
            data.title = t.trim().trim_matches('"').to_string();
        } else if let Some(rest) = trimmed.strip_prefix("x-axis")
            && let Some(items) = extract_bracket_list(rest)
        {
            data.x_labels = items
                .into_iter()
                .map(|s| s.trim_matches('"').trim_matches('\'').to_string())
                .collect();
        } else if let Some(rest) = trimmed.strip_prefix("y-axis") {
            data.y_title = rest
                .split(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-'])
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .to_string();
        } else if let Some(rest) = trimmed.strip_prefix("bar")
            && let Some(items) = extract_bracket_list(rest)
        {
            data.bars = items
                .into_iter()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
        } else if let Some(rest) = trimmed.strip_prefix("line")
            && let Some(items) = extract_bracket_list(rest)
        {
            data.line_pts = items
                .into_iter()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
        }
    }
    data
}

fn draw_xychart_header_and_grid(
    svg: &mut String,
    data: &XyChartData,
    w: f64,
    plot: (f64, f64, f64, f64),
    max_val: f64,
    pal: &MermaidPalette,
) {
    let (plot_x, plot_y, plot_w, plot_h) = plot;
    if !data.title.is_empty() {
        let _ = write!(
            svg,
            "<text x=\"{}\" y=\"28\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"15\" font-weight=\"600\" fill=\"{}\">{}</text>",
            w / 2.0,
            pal.text,
            xml_escape(&data.title)
        );
    }
    if !data.y_title.is_empty() {
        let _ = write!(
            svg,
            "<text x=\"16\" y=\"36\" font-family=\"IBM Plex Sans\" font-size=\"11\" fill=\"{}\">{}</text>",
            pal.muted,
            xml_escape(&data.y_title)
        );
    }
    for step in 0..=4 {
        let ratio = step as f64 / 4.0;
        let gy = plot_y + plot_h * (1.0 - ratio);
        let tick = (max_val * ratio).round() as i64;
        let _ = write!(
            svg,
            "<line x1=\"{plot_x}\" y1=\"{gy:.1}\" x2=\"{}\" y2=\"{gy:.1}\" stroke=\"{}\" stroke-dasharray=\"3 3\"/>\
             <text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\" font-family=\"IBM Plex Mono\" font-size=\"11\" fill=\"{}\">{tick}</text>",
            plot_x + plot_w,
            pal.border,
            plot_x - 8.0,
            gy + 4.0,
            pal.muted
        );
    }
}

fn draw_xychart_series(
    svg: &mut String,
    data: &XyChartData,
    n: usize,
    plot: (f64, f64, f64, f64),
    max_val: f64,
    pal: &MermaidPalette,
) {
    let (plot_x, plot_y, plot_w, plot_h) = plot;
    let slot_w = plot_w / n as f64;
    let bar_w = (slot_w * 0.48).clamp(14.0, 44.0);
    for i in 0..n {
        let cx = plot_x + slot_w * (i as f64 + 0.5);
        if let Some(&v) = data.bars.get(i) {
            let bh = (v.max(0.0) / max_val) * plot_h;
            let by = plot_y + plot_h - bh;
            let _ = write!(
                svg,
                "<rect x=\"{:.1}\" y=\"{by:.1}\" width=\"{bar_w:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"{}\"/>",
                cx - bar_w / 2.0,
                pal.accent
            );
        }
        let lbl = data
            .x_labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("{}", i + 1));
        let _ = write!(
            svg,
            "<text x=\"{cx:.1}\" y=\"{}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"11\" fill=\"{}\">{}</text>",
            plot_y + plot_h + 20.0,
            pal.text,
            xml_escape(&lbl)
        );
    }

    if !data.line_pts.is_empty() {
        let mut pts_attr = String::new();
        for (i, &v) in data.line_pts.iter().enumerate() {
            let cx = plot_x + slot_w * (i as f64 + 0.5);
            let py = plot_y + plot_h * (1.0 - (v.max(0.0) / max_val));
            let _ = write!(pts_attr, "{cx:.1},{py:.1} ");
        }
        let _ = write!(
            svg,
            "<polyline fill=\"none\" stroke=\"{}\" stroke-width=\"2.5\" points=\"{pts_attr}\"/>",
            pal.secondary
        );
        for (i, &v) in data.line_pts.iter().enumerate() {
            let cx = plot_x + slot_w * (i as f64 + 0.5);
            let py = plot_y + plot_h * (1.0 - (v.max(0.0) / max_val));
            let _ = write!(
                svg,
                "<circle cx=\"{cx:.1}\" cy=\"{py:.1}\" r=\"4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
                pal.secondary, pal.bg
            );
        }
    }
}

fn parse_pie_entry(line: &str) -> Option<(String, f64)> {
    let colon = line.rfind(':')?;
    let left = line[..colon].trim().trim_matches('"').trim_matches('\'');
    let val = line[colon + 1..].trim().parse::<f64>().ok()?;
    Some((left.to_string(), val))
}

fn extract_bracket_list(raw: &str) -> Option<Vec<String>> {
    let start = raw.find('[')?;
    let end = raw[start..].find(']')?;
    let inner = &raw[start + 1..start + end];
    Some(
        inner
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}
