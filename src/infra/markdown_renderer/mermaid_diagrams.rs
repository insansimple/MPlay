//! Generator SVG untuk diagram Mermaid (`flowchart`/`graph`, `sequenceDiagram`, `stateDiagram`, `erDiagram`).

use std::collections::HashMap;
use std::fmt::Write;

use super::mermaid::MermaidPalette;
use super::svg::xml_escape;

#[derive(Clone)]
struct NodeInfo {
    id: String,
    label: String,
    layer: usize,
}

pub(super) fn render_flowchart_svg(lines: &[&str], pal: &MermaidPalette) -> Result<String, String> {
    let header = lines.first().copied().unwrap_or("").to_ascii_uppercase();
    let horizontal = header.contains("LR") || header.contains("RL");
    let (mut nodes, edges) = parse_flowchart(lines);
    if nodes.is_empty() {
        return Err("node diagram kosong".into());
    }

    for _ in 0..nodes.len() {
        for &(u, v, _) in &edges {
            if u != v && nodes[v].layer <= nodes[u].layer {
                nodes[v].layer = nodes[u].layer + 1;
            }
        }
    }

    let (box_w, box_h) = (148.0, 44.0);
    let (w, h, coords) = layout_flowchart_coords(&nodes, horizontal, box_w, box_h);
    let mut svg = svg_header_with_arrow(w, h, pal);
    draw_flowchart_edges(&mut svg, &coords, &edges, horizontal, (box_w, box_h), pal);

    for (idx, node) in nodes.iter().enumerate() {
        let (x, y) = coords[idx];
        let _ = write!(
            svg,
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{box_w}\" height=\"{box_h}\" rx=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"12\" font-weight=\"500\" fill=\"{}\">{}</text>",
            pal.surface,
            pal.accent,
            x + box_w / 2.0,
            y + box_h / 2.0 + 4.0,
            pal.text,
            xml_escape(&truncate_label(&node.label, 20))
        );
    }
    svg.push_str("</svg>");
    Ok(svg)
}

fn parse_flowchart(lines: &[&str]) -> (Vec<NodeInfo>, Vec<(usize, usize, String)>) {
    let mut nodes: Vec<NodeInfo> = Vec::new();
    let mut index_of: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<(usize, usize, String)> = Vec::new();

    for &raw in lines.iter().skip(1) {
        let line = raw.trim().trim_end_matches(';');
        if line.is_empty()
            || line.starts_with("%%")
            || line.starts_with("subgraph")
            || line == "end"
            || line.starts_with("style ")
            || line.starts_with("classDef ")
        {
            continue;
        }
        if let Some((lhs, rhs, lbl)) = split_flow_edge(line) {
            let u = upsert_node(&mut nodes, &mut index_of, lhs);
            let v = upsert_node(&mut nodes, &mut index_of, rhs);
            edges.push((u, v, lbl));
        } else {
            let _ = upsert_node(&mut nodes, &mut index_of, line);
        }
    }
    (nodes, edges)
}

fn layout_flowchart_coords(
    nodes: &[NodeInfo],
    horizontal: bool,
    box_w: f64,
    box_h: f64,
) -> (f64, f64, Vec<(f64, f64)>) {
    let max_layer = nodes.iter().map(|n| n.layer).max().unwrap_or(0);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (idx, node) in nodes.iter().enumerate() {
        buckets[node.layer].push(idx);
    }
    let (gap_main, gap_cross, pad) = (56.0, 24.0, 28.0);
    let max_col = buckets.iter().map(Vec::len).max().unwrap_or(1);
    let (w, h) = if horizontal {
        (
            pad * 2.0 + (max_layer + 1) as f64 * box_w + max_layer as f64 * gap_main,
            pad * 2.0 + max_col as f64 * box_h + max_col.saturating_sub(1) as f64 * gap_cross,
        )
    } else {
        (
            pad * 2.0 + max_col as f64 * box_w + max_col.saturating_sub(1) as f64 * gap_cross,
            pad * 2.0 + (max_layer + 1) as f64 * box_h + max_layer as f64 * gap_main,
        )
    };
    let mut coords = vec![(0.0_f64, 0.0_f64); nodes.len()];
    for (layer, items) in buckets.iter().enumerate() {
        let span = items.len() as f64 * (if horizontal { box_h } else { box_w })
            + items.len().saturating_sub(1) as f64 * gap_cross;
        for (pos, &node_idx) in items.iter().enumerate() {
            coords[node_idx] = if horizontal {
                (
                    pad + layer as f64 * (box_w + gap_main),
                    (h - span) / 2.0 + pos as f64 * (box_h + gap_cross),
                )
            } else {
                (
                    (w - span) / 2.0 + pos as f64 * (box_w + gap_cross),
                    pad + layer as f64 * (box_h + gap_main),
                )
            };
        }
    }
    (w, h, coords)
}

fn draw_flowchart_edges(
    svg: &mut String,
    coords: &[(f64, f64)],
    edges: &[(usize, usize, String)],
    horizontal: bool,
    box_size: (f64, f64),
    pal: &MermaidPalette,
) {
    let (box_w, box_h) = box_size;
    for (u, v, lbl) in edges {
        let (ux, uy) = coords[*u];
        let (vx, vy) = coords[*v];
        let (x1, y1, x2, y2) = if horizontal {
            (ux + box_w, uy + box_h / 2.0, vx, vy + box_h / 2.0)
        } else {
            (ux + box_w / 2.0, uy + box_h, vx + box_w / 2.0, vy)
        };
        let _ = write!(
            svg,
            "<line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"{}\" stroke-width=\"1.8\" marker-end=\"url(#arrow)\"/>",
            pal.muted
        );
        if !lbl.is_empty() {
            let _ = write!(
                svg,
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"11\" fill=\"{}\">{}</text>",
                (x1 + x2) / 2.0,
                (y1 + y2) / 2.0 - 4.0,
                pal.muted,
                xml_escape(lbl)
            );
        }
    }
}

pub(super) fn render_sequence_svg(lines: &[&str], pal: &MermaidPalette) -> Result<String, String> {
    let mut actors: Vec<String> = Vec::new();
    let mut messages: Vec<(usize, usize, String)> = Vec::new();

    for &raw in lines.iter().skip(1) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("participant ")
            .or_else(|| line.strip_prefix("actor "))
        {
            let name = rest.split(" as ").next().unwrap_or(rest).trim();
            if !name.is_empty() && !actors.iter().any(|a| a == name) {
                actors.push(name.to_string());
            }
            continue;
        }
        if let Some((from, to, text)) = parse_seq_message(line) {
            let i_from = ensure_actor(&mut actors, from);
            let i_to = ensure_actor(&mut actors, to);
            messages.push((i_from, i_to, text));
        }
    }

    if actors.is_empty() || messages.is_empty() {
        return Err("sequence diagram tidak memiliki aktor/pesan".into());
    }

    let col_w = 156.0;
    let w = 48.0 + actors.len() as f64 * col_w;
    let h = 110.0 + messages.len() as f64 * 46.0;
    let mut svg = svg_header_with_arrow(w, h, pal);

    for (idx, actor) in actors.iter().enumerate() {
        let cx = 24.0 + col_w * (idx as f64 + 0.5);
        let _ = write!(
            svg,
            "<line x1=\"{cx:.1}\" y1=\"60\" x2=\"{cx:.1}\" y2=\"{}\" stroke=\"{}\" stroke-dasharray=\"4 4\"/>\
             <rect x=\"{:.1}\" y=\"22\" width=\"124\" height=\"36\" rx=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>\
             <text x=\"{cx:.1}\" y=\"44\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"12\" font-weight=\"600\" fill=\"{}\">{}</text>",
            h - 20.0,
            pal.border,
            cx - 62.0,
            pal.surface,
            pal.accent,
            pal.text,
            xml_escape(&truncate_label(actor, 16))
        );
    }

    for (step, (from, to, text)) in messages.iter().enumerate() {
        let y = 94.0 + step as f64 * 46.0;
        let x1 = 24.0 + col_w * (*from as f64 + 0.5);
        let x2 = 24.0 + col_w * (*to as f64 + 0.5);
        let _ = write!(
            svg,
            "<line x1=\"{x1:.1}\" y1=\"{y:.1}\" x2=\"{x2:.1}\" y2=\"{y:.1}\" stroke=\"{}\" stroke-width=\"1.8\" marker-end=\"url(#arrow)\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans\" font-size=\"11\" fill=\"{}\">{}</text>",
            pal.secondary,
            (x1 + x2) / 2.0,
            y - 8.0,
            pal.text,
            xml_escape(&truncate_label(text, 28))
        );
    }

    svg.push_str("</svg>");
    Ok(svg)
}

fn svg_header_with_arrow(w: f64, h: f64, pal: &MermaidPalette) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\
         <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"7\" markerHeight=\"7\" orient=\"auto-start-reverse\">\
         <path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"{}\"/></marker></defs>\
         <rect width=\"{w}\" height=\"{h}\" rx=\"8\" fill=\"{}\" stroke=\"{}\"/>",
        pal.muted, pal.bg, pal.border
    )
}

fn split_flow_edge(line: &str) -> Option<(&str, &str, String)> {
    for arrow in ["-.->", "==>", "-->", "---"] {
        if let Some(idx) = line.find(arrow) {
            let lhs = line[..idx].trim();
            let mut rhs = line[idx + arrow.len()..].trim();
            let mut lbl = String::new();
            if let Some(after_bar) = rhs.strip_prefix('|')
                && let Some(end_bar) = after_bar.find('|')
            {
                lbl = after_bar[..end_bar].trim().to_string();
                rhs = after_bar[end_bar + 1..].trim();
            }
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, rhs, lbl));
            }
        }
    }
    None
}

fn upsert_node(nodes: &mut Vec<NodeInfo>, map: &mut HashMap<String, usize>, token: &str) -> usize {
    let (id, label) = parse_node_token(token);
    if let Some(&idx) = map.get(&id) {
        if nodes[idx].label == nodes[idx].id && label != id {
            nodes[idx].label = label;
        }
        return idx;
    }
    let idx = nodes.len();
    map.insert(id.clone(), idx);
    nodes.push(NodeInfo {
        id,
        label,
        layer: 0,
    });
    idx
}

fn parse_node_token(raw: &str) -> (String, String) {
    let t = raw.trim();
    for (open, close) in [
        ("[\"", "\"]"),
        ("((", "))"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
    ] {
        if let Some(start) = t.find(open)
            && let Some(end) = t[start + open.len()..].rfind(close)
        {
            let id = t[..start].trim();
            let lbl = t[start + open.len()..start + open.len() + end]
                .trim()
                .trim_matches('"');
            let clean_id = if id.is_empty() { lbl } else { id };
            return (clean_id.to_string(), lbl.to_string());
        }
    }
    (t.to_string(), t.to_string())
}

fn parse_seq_message(line: &str) -> Option<(&str, &str, String)> {
    let colon = line.find(':')?;
    let msg = line[colon + 1..].trim().to_string();
    let head = line[..colon].trim();
    for arrow in ["-->>", "->>", "-->", "->"] {
        if let Some(idx) = head.find(arrow) {
            let from = head[..idx].trim();
            let to = head[idx + arrow.len()..].trim();
            if !from.is_empty() && !to.is_empty() {
                return Some((from, to, msg));
            }
        }
    }
    None
}

fn ensure_actor(actors: &mut Vec<String>, name: &str) -> usize {
    if let Some(pos) = actors.iter().position(|a| a == name) {
        pos
    } else {
        actors.push(name.to_string());
        actors.len() - 1
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
