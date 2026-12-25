//! Pembantu ekstraksi frontmatter, callout, heading, SVG, dan tag gambar untuk parser Markdown.

use pulldown_cmark::{Alignment, HeadingLevel};

use super::TableAlignment;

pub(super) fn extract_frontmatter(src: &str) -> (Option<String>, &str) {
    let Some(rest) = src
        .strip_prefix("---\n")
        .or_else(|| src.strip_prefix("---\r\n"))
    else {
        return (None, src);
    };
    let mut offset = 0usize;
    let mut title = None;
    for line in rest.lines() {
        let len_with_nl = line.len() + 1;
        if line.trim() == "---" {
            let body_start = offset + line.len();
            let after = rest
                .get(body_start..)
                .unwrap_or("")
                .trim_start_matches(['\r', '\n']);
            return (title, after);
        }
        if let Some(val) = line.trim().strip_prefix("title:") {
            let clean_val = val.trim().trim_matches('"').trim_matches('\'').trim();
            if !clean_val.is_empty() {
                title = Some(clean_val.to_string());
            }
        }
        offset = offset.saturating_add(len_with_nl).min(rest.len());
    }
    (None, src)
}

pub(super) fn parse_callout(raw: &str) -> (Option<String>, String) {
    for tag in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"] {
        let marker = format!("[!{tag}]");
        if let Some(rest) = raw.strip_prefix(&marker) {
            return (Some(tag.to_string()), rest.trim().to_string());
        }
    }
    (None, raw.to_string())
}

pub(super) fn heading_num(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

pub(super) fn map_align(a: Alignment) -> TableAlignment {
    match a {
        Alignment::Center => TableAlignment::Center,
        Alignment::Right => TableAlignment::Right,
        Alignment::None | Alignment::Left => TableAlignment::Left,
    }
}

pub(super) fn slugify(text: &str) -> String {
    let mut slug = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '-') && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

pub(super) fn extract_svg_fragment(raw: &str) -> Option<String> {
    let start = raw.find("<svg")?;
    let end = raw[start..].find("</svg>")?;
    Some(raw[start..start + end + "</svg>".len()].to_string())
}

pub(super) fn extract_html_img(raw: &str) -> Option<(String, String)> {
    let lower = raw.to_ascii_lowercase();
    let img_idx = lower.find("<img")?;
    let slice = &raw[img_idx..];
    let src = extract_attr(slice, "src")?;
    let alt = extract_attr(slice, "alt").unwrap_or_default();
    Some((src, alt))
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let pattern = format!("{name}=\"");
    let idx = tag.to_ascii_lowercase().find(&pattern)?;
    let rest = &tag[idx + pattern.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Mengubah delimiter LaTeX `\[ ... \]` dan `\( ... \)` di luar blok kode menjadi `$$...$$` / `$...$`
/// agar `pulldown-cmark` (`ENABLE_MATH`) dapat menguraikannya secara seragam.
pub(super) fn preprocess_latex_delimiters(src: &str) -> String {
    if !src.contains(r"\[") && !src.contains(r"\(") {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + 16);
    let mut in_fence = false;
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
        } else {
            let replaced = line
                .replace(r"\[", "\n$$\n")
                .replace(r"\]", "\n$$\n")
                .replace(r"\(", "$")
                .replace(r"\)", "$");
            out.push_str(&replaced);
        }
    }
    out
}

/// Mengubah rumus inline LaTeX sederhana ke notasi Unicode yang rapi di dalam paragraf & sel tabel.
pub(super) fn latex_to_unicode(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for (pat, rep) in LATEX_INLINE_SYMBOLS {
        s = s.replace(pat, rep);
    }
    s = replace_simple_cmd(&s, r"\text{", "", "");
    s = replace_simple_cmd(&s, r"\mathrm{", "", "");
    s = replace_simple_cmd(&s, r"\mathbf{", "", "");
    s = replace_simple_cmd(&s, r"\sqrt{", "√(", ")");
    s = replace_inline_frac(&s);
    s = replace_scripts(&s);
    s.replace(['{', '}'], "")
}

fn replace_simple_cmd(src: &str, prefix: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        if let Some(end) = find_matching_brace(after) {
            out.push_str(open);
            out.push_str(&after[..end]);
            out.push_str(close);
            rest = &after[end + 1..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn replace_inline_frac(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(idx) = rest.find(r"\frac{").or_else(|| rest.find(r"\dfrac{")) {
        let cmd_len = if rest[idx..].starts_with(r"\dfrac{") {
            7
        } else {
            6
        };
        out.push_str(&rest[..idx]);
        let after_num = &rest[idx + cmd_len..];
        if let Some(num_end) = find_matching_brace(after_num)
            && after_num[num_end + 1..].starts_with('{')
            && let Some(den_end) = find_matching_brace(&after_num[num_end + 2..])
        {
            let num = after_num[..num_end].trim();
            let den = after_num[num_end + 2..num_end + 2 + den_end].trim();
            out.push_str(&format!("({num})/({den})"));
            rest = &after_num[num_end + 2 + den_end + 1..];
            continue;
        }
        out.push_str(&rest[idx..idx + cmd_len]);
        rest = after_num;
    }
    out.push_str(rest);
    out
}

fn find_matching_brace(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn replace_scripts(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if (ch == '^' || ch == '_') && i + 1 < chars.len() {
            let is_sup = ch == '^';
            if chars[i + 1] == '{' {
                let tail: String = chars[i + 2..].iter().collect();
                if let Some(end) = find_matching_brace(&tail)
                    && let Some(mapped) = map_script_str(&tail[..end], is_sup)
                {
                    out.push_str(&mapped);
                    i += 2 + tail[..end].chars().count() + 1;
                    continue;
                }
            } else if let Some(mapped) = map_script_char(chars[i + 1], is_sup) {
                out.push(mapped);
                i += 2;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn map_script_str(s: &str, sup: bool) -> Option<String> {
    s.chars().map(|c| map_script_char(c, sup)).collect()
}

fn map_script_char(ch: char, sup: bool) -> Option<char> {
    if sup {
        match ch {
            '0' => Some('⁰'),
            '1' => Some('¹'),
            '2' => Some('²'),
            '3' => Some('³'),
            '4' => Some('⁴'),
            '5' => Some('⁵'),
            '6' => Some('⁶'),
            '7' => Some('⁷'),
            '8' => Some('⁸'),
            '9' => Some('⁹'),
            '+' => Some('⁺'),
            '-' => Some('⁻'),
            '=' => Some('⁼'),
            '(' => Some('⁽'),
            ')' => Some('⁾'),
            'n' => Some('ⁿ'),
            'i' => Some('ⁱ'),
            _ => None,
        }
    } else {
        match ch {
            '0' => Some('₀'),
            '1' => Some('₁'),
            '2' => Some('₂'),
            '3' => Some('₃'),
            '4' => Some('₄'),
            '5' => Some('₅'),
            '6' => Some('₆'),
            '7' => Some('₇'),
            '8' => Some('₈'),
            '9' => Some('₉'),
            '+' => Some('₊'),
            '-' => Some('₋'),
            '=' => Some('₌'),
            '(' => Some('₍'),
            ')' => Some('₎'),
            'a' => Some('ₐ'),
            'e' => Some('ₑ'),
            'i' => Some('ᵢ'),
            'j' => Some('ⱼ'),
            'k' => Some('ₖ'),
            'n' => Some('ₙ'),
            'o' => Some('ₒ'),
            'p' => Some('ₚ'),
            'r' => Some('ᵣ'),
            's' => Some('ₛ'),
            't' => Some('ₜ'),
            'u' => Some('ᵤ'),
            'v' => Some('ᵥ'),
            'x' => Some('ₓ'),
            _ => None,
        }
    }
}

const LATEX_INLINE_SYMBOLS: &[(&str, &str)] = &[
    (r"\alpha", "α"),
    (r"\beta", "β"),
    (r"\gamma", "γ"),
    (r"\delta", "δ"),
    (r"\epsilon", "ε"),
    (r"\varepsilon", "ε"),
    (r"\zeta", "ζ"),
    (r"\eta", "η"),
    (r"\theta", "θ"),
    (r"\iota", "ι"),
    (r"\kappa", "κ"),
    (r"\lambda", "λ"),
    (r"\mu", "μ"),
    (r"\nu", "ν"),
    (r"\xi", "ξ"),
    (r"\pi", "π"),
    (r"\rho", "ρ"),
    (r"\sigma", "σ"),
    (r"\tau", "τ"),
    (r"\upsilon", "υ"),
    (r"\phi", "φ"),
    (r"\varphi", "φ"),
    (r"\chi", "χ"),
    (r"\psi", "ψ"),
    (r"\omega", "ω"),
    (r"\Gamma", "Γ"),
    (r"\Delta", "Δ"),
    (r"\Theta", "Θ"),
    (r"\Lambda", "Λ"),
    (r"\Sigma", "Σ"),
    (r"\Phi", "Φ"),
    (r"\Psi", "Ψ"),
    (r"\Omega", "Ω"),
    (r"\pm", "±"),
    (r"\mp", "∓"),
    (r"\times", "×"),
    (r"\div", "÷"),
    (r"\cdot", "·"),
    (r"\leq", "≤"),
    (r"\le", "≤"),
    (r"\geq", "≥"),
    (r"\ge", "≥"),
    (r"\neq", "≠"),
    (r"\ne", "≠"),
    (r"\approx", "≈"),
    (r"\equiv", "≡"),
    (r"\infty", "∞"),
    (r"\partial", "∂"),
    (r"\nabla", "∇"),
    (r"\forall", "∀"),
    (r"\exists", "∃"),
    (r"\notin", "∉"),
    (r"\in", "∈"),
    (r"\subset", "⊂"),
    (r"\cup", "∪"),
    (r"\cap", "∩"),
    (r"\sum", "∑"),
    (r"\prod", "∏"),
    (r"\int", "∫"),
    (r"\Rightarrow", "⇒"),
    (r"\Leftrightarrow", "⇔"),
    (r"\rightarrow", "→"),
    (r"\to", "→"),
    (r"\leftarrow", "←"),
    (r"\leftrightarrow", "↔"),
    (r"\left", ""),
    (r"\right", ""),
    (r"\%", "%"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_inline_latex_and_normalizes_delimiters() {
        assert_eq!(latex_to_unicode(r"E = mc^2"), "E = mc²");
        assert_eq!(latex_to_unicode(r"\alpha + \beta \leq \gamma"), "α + β ≤ γ");
        assert_eq!(latex_to_unicode(r"\frac{a}{b} + x_{i}"), "(a)/(b) + xᵢ");
        let norm = preprocess_latex_delimiters("Nilai \\(x^2\\) dan:\n\\[y = \\frac{1}{2}\\]");
        assert!(norm.contains("$x^2$") && norm.contains("$$"));
    }
}
