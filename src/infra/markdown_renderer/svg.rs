//! Rasterizer SVG pure-Rust berbasis `resvg` + font bundled IBM Plex untuk diagram & gambar SVG.

use std::sync::{Arc, OnceLock};

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{self, fontdb},
};

const FONT_SANS_REGULAR: &[u8] = include_bytes!("../../../ui/assets/fonts/IBMPlexSans-Regular.ttf");
const FONT_SANS_MEDIUM: &[u8] = include_bytes!("../../../ui/assets/fonts/IBMPlexSans-Medium.ttf");
const FONT_SANS_SEMIBOLD: &[u8] =
    include_bytes!("../../../ui/assets/fonts/IBMPlexSans-SemiBold.ttf");
const FONT_MONO_REGULAR: &[u8] = include_bytes!("../../../ui/assets/fonts/IBMPlexMono-Regular.ttf");

const MAX_SVG_RENDER_EDGE: u32 = 1600;
const MIN_SVG_RENDER_EDGE: u32 = 32;

#[derive(Debug, Clone)]
pub struct RasterizedSvg {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn shared_fontdb() -> &'static Arc<fontdb::Database> {
    static DB: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        for bytes in [
            FONT_SANS_REGULAR,
            FONT_SANS_MEDIUM,
            FONT_SANS_SEMIBOLD,
            FONT_MONO_REGULAR,
        ] {
            db.load_font_data(bytes.to_vec());
        }
        db.load_system_fonts();
        Arc::new(db)
    })
}

pub fn rasterize_svg_str(svg_src: &str, max_width: u32) -> Result<RasterizedSvg, String> {
    let mut opts = usvg::Options {
        font_family: "IBM Plex Sans".to_string(),
        ..usvg::Options::default()
    };
    opts.fontdb = Arc::clone(shared_fontdb());

    let tree =
        usvg::Tree::from_str(svg_src, &opts).map_err(|err| format!("SVG tidak valid: {err}"))?;
    let size = tree.size();
    let src_w = f64::from(size.width()).max(1.0);
    let src_h = f64::from(size.height()).max(1.0);

    let cap_w = f64::from(max_width.clamp(MIN_SVG_RENDER_EDGE, MAX_SVG_RENDER_EDGE));
    let scale = (cap_w / src_w)
        .min(f64::from(MAX_SVG_RENDER_EDGE) / src_h)
        .clamp(0.25, 2.0);
    let out_w = (src_w * scale)
        .round()
        .clamp(1.0, f64::from(MAX_SVG_RENDER_EDGE)) as u32;
    let out_h = (src_h * scale)
        .round()
        .clamp(1.0, f64::from(MAX_SVG_RENDER_EDGE)) as u32;

    let mut pixmap =
        Pixmap::new(out_w, out_h).ok_or_else(|| "gagal mengalokasikan buffer SVG".to_string())?;
    resvg::render(
        &tree,
        Transform::from_scale(scale as f32, scale as f32),
        &mut pixmap.as_mut(),
    );

    Ok(RasterizedSvg {
        width: out_w,
        height: out_h,
        rgba: demultiply_rgba(pixmap.data()),
    })
}

pub fn rasterize_svg_exact(svg_src: &str, out_w: u32, out_h: u32) -> Result<RasterizedSvg, String> {
    let mut opts = usvg::Options {
        font_family: "IBM Plex Sans".to_string(),
        ..usvg::Options::default()
    };
    opts.fontdb = Arc::clone(shared_fontdb());

    let tree =
        usvg::Tree::from_str(svg_src, &opts).map_err(|err| format!("SVG tidak valid: {err}"))?;
    let size = tree.size();
    let src_w = f64::from(size.width()).max(1.0);
    let src_h = f64::from(size.height()).max(1.0);
    let w = out_w.clamp(16, 3840);
    let h = out_h.clamp(16, 5200);
    let sx = (f64::from(w) / src_w) as f32;
    let sy = (f64::from(h) / src_h) as f32;

    let mut pixmap =
        Pixmap::new(w, h).ok_or_else(|| "gagal mengalokasikan buffer SVG".to_string())?;
    resvg::render(&tree, Transform::from_scale(sx, sy), &mut pixmap.as_mut());

    Ok(RasterizedSvg {
        width: w,
        height: h,
        rgba: demultiply_rgba(pixmap.data()),
    })
}

pub(crate) fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn demultiply_rgba(premul: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(premul.len());
    for px in premul.as_chunks::<4>().0 {
        let a = px[3];
        if a == 0 || a == 255 {
            out.extend_from_slice(px);
        } else {
            let af = u16::from(a);
            out.push(((u16::from(px[0]) * 255) / af).min(255) as u8);
            out.push(((u16::from(px[1]) * 255) / af).min(255) as u8);
            out.push(((u16::from(px[2]) * 255) / af).min(255) as u8);
            out.push(a);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_valid_svg_and_rejects_broken_xml() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60">
            <rect x="4" y="4" width="112" height="52" fill="#647de8"/>
            <text x="60" y="34" text-anchor="middle" fill="#ffffff" font-size="14">MPlay</text>
        </svg>"##;
        let out = rasterize_svg_str(svg, 480).unwrap();
        assert!(out.width >= 120 && out.height >= 60);
        assert_eq!(out.rgba.len(), (out.width * out.height * 4) as usize);
        assert!(rasterize_svg_str("<svg><broken", 480).is_err());
    }
}
