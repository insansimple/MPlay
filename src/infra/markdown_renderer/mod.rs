//! Pemuat & perender latar belakang untuk berkas `.md`, `.markdown`, dan `.txt`:
//! decoding UTF-8 aman, gambar lokal/eksternal, diagram Mermaid, serta blok SVG.

pub mod math_ast;
mod math_shapes;
pub mod math_svg;
mod math_symbols;
pub mod mermaid;
pub mod mermaid_charts;
pub mod mermaid_diagrams;
pub mod svg;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use image::GenericImageView;

use crate::domain::markdown::{
    MarkdownError, MarkdownMetadata, MdBlock, OutlineItem, is_plain_text_path, is_remote_url,
    parser, resolve_relative_path,
};
use crate::infra::{http::HttpClient, image_decoder};

const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_REMOTE_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_RENDER_IMAGE_WIDTH: u32 = 960;

#[derive(Debug, Clone)]
pub struct RenderedAsset {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct LoadedMarkdown {
    pub metadata: MarkdownMetadata,
    pub blocks: Vec<MdBlock>,
    pub outline: Vec<OutlineItem>,
    pub raw_lines: Vec<String>,
    pub assets: HashMap<usize, RenderedAsset>,
    pub asset_errors: HashMap<usize, String>,
    pub remote_image_blocks: HashSet<usize>,
}

pub fn load_markdown_file(
    path: &Path,
    dark: bool,
    load_remote_images: bool,
) -> Result<LoadedMarkdown, MarkdownError> {
    if !path.is_file() {
        return Err(MarkdownError::NotFound(path.display().to_string()));
    }
    let meta = fs::metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            MarkdownError::PermissionDenied(path.display().to_string())
        } else {
            MarkdownError::ReadFailed(err.to_string())
        }
    })?;
    if meta.len() > MAX_TEXT_BYTES {
        return Err(MarkdownError::TooLarge(format!(
            "{} ({} MB)",
            path.display(),
            meta.len() / (1024 * 1024)
        )));
    }

    let bytes = fs::read(path).map_err(|err| MarkdownError::ReadFailed(err.to_string()))?;
    let text = String::from_utf8_lossy(&bytes);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Dokumen")
        .to_string();
    let is_plain = is_plain_text_path(path);
    let parsed = parser::parse_document(&file_name, meta.len(), &text, is_plain);

    let mut assets = HashMap::new();
    let mut asset_errors = HashMap::new();
    let mut remote_image_blocks = HashSet::new();

    for (idx, block) in parsed.blocks.iter().enumerate() {
        match block {
            MdBlock::Diagram { kind, source } => match render_diagram_block(kind, source, dark) {
                Ok(asset) => {
                    assets.insert(idx, asset);
                }
                Err(err) => {
                    asset_errors.insert(idx, err);
                }
            },
            MdBlock::Image { src, .. } => {
                if is_remote_url(src) {
                    remote_image_blocks.insert(idx);
                    if !load_remote_images {
                        asset_errors.insert(
                            idx,
                            "Gambar eksternal ditahan (klik 'Muat gambar eksternal' di toolbar)"
                                .into(),
                        );
                        continue;
                    }
                }
                match load_image_block(path, src, load_remote_images) {
                    Ok(asset) => {
                        assets.insert(idx, asset);
                    }
                    Err(err) => {
                        asset_errors.insert(idx, err);
                    }
                }
            }
            _ => {}
        }
    }

    Ok(LoadedMarkdown {
        metadata: parsed.metadata,
        blocks: parsed.blocks,
        outline: parsed.outline,
        raw_lines: parsed.raw_lines,
        assets,
        asset_errors,
        remote_image_blocks,
    })
}

fn render_diagram_block(kind: &str, source: &str, dark: bool) -> Result<RenderedAsset, String> {
    let svg_src = if kind == "mermaid" {
        mermaid::mermaid_to_svg(source, dark)?
    } else if kind == "math" {
        math_svg::math_to_svg(source, dark)?
    } else {
        source.to_string()
    };
    let raster = svg::rasterize_svg_str(&svg_src, MAX_RENDER_IMAGE_WIDTH)?;
    Ok(RenderedAsset {
        width: raster.width,
        height: raster.height,
        rgba: raster.rgba,
    })
}

fn load_image_block(
    base_doc: &Path,
    src: &str,
    allow_remote: bool,
) -> Result<RenderedAsset, String> {
    if is_remote_url(src) {
        if !allow_remote {
            return Err("Gambar eksternal belum dimuat".into());
        }
        return load_remote_image(src);
    }
    let Some(target) = resolve_relative_path(base_doc, src) else {
        return Err(format!("path gambar tidak valid: {src}"));
    };
    if target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        let svg_text =
            fs::read_to_string(&target).map_err(|err| format!("gagal baca SVG: {err}"))?;
        let r = svg::rasterize_svg_str(&svg_text, MAX_RENDER_IMAGE_WIDTH)?;
        return Ok(RenderedAsset {
            width: r.width,
            height: r.height,
            rgba: r.rgba,
        });
    }
    let decoded = image_decoder::decode_image_file(&target).map_err(|err| err.to_string())?;
    Ok(RenderedAsset {
        width: decoded.width,
        height: decoded.height,
        rgba: decoded.rgba_bytes,
    })
}

fn load_remote_image(url: &str) -> Result<RenderedAsset, String> {
    let client = HttpClient::new().map_err(|e| e.to_string())?;
    let bytes = client
        .fetch_limited(url, MAX_REMOTE_IMAGE_BYTES, None, &[])
        .map_err(|e| e.to_string())?;
    if bytes.starts_with(b"<svg") || url.to_ascii_lowercase().ends_with(".svg") {
        let text = String::from_utf8_lossy(&bytes);
        let r = svg::rasterize_svg_str(&text, MAX_RENDER_IMAGE_WIDTH)?;
        return Ok(RenderedAsset {
            width: r.width,
            height: r.height,
            rgba: r.rgba,
        });
    }
    let img = image::load_from_memory(&bytes).map_err(|e| format!("decode gambar URL: {e}"))?;
    let (orig_w, _orig_h) = img.dimensions();
    let scaled = if orig_w > MAX_RENDER_IMAGE_WIDTH {
        img.thumbnail(MAX_RENDER_IMAGE_WIDTH, MAX_RENDER_IMAGE_WIDTH * 2)
    } else {
        img
    };
    let rgba = scaled.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(RenderedAsset {
        width: w,
        height: h,
        rgba: rgba.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_markdown_with_local_image_svg_and_mermaid() {
        let dir = std::env::temp_dir().join(format!("mplay_md_load_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let img_path = dir.join("sample.png");
        let img = image::RgbaImage::from_pixel(24, 16, image::Rgba([22, 168, 153, 255]));
        image::DynamicImage::ImageRgba8(img)
            .save_with_format(&img_path, image::ImageFormat::Png)
            .unwrap();

        let md_path = dir.join("demo.md");
        let md = "\
# Demo

![Contoh](sample.png)

```mermaid
pie title Rasio
  \"A\" : 50
  \"B\" : 50
```

![Remote](https://example.com/blocked.png)
";
        fs::write(&md_path, md).unwrap();

        let loaded = load_markdown_file(&md_path, false, false).unwrap();
        assert_eq!(loaded.outline.len(), 1);
        assert_eq!(loaded.assets.len(), 2); // sample.png + pie chart
        assert_eq!(loaded.remote_image_blocks.len(), 1);
        assert!(loaded.asset_errors.contains_key(&3));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn handles_non_utf8_text_and_missing_file_cleanly() {
        assert!(matches!(
            load_markdown_file(Path::new("tidak_ada_sama_sekali.md"), false, false),
            Err(MarkdownError::NotFound(_))
        ));
        let dir = std::env::temp_dir().join(format!("mplay_txt_lossy_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let txt_path = dir.join("raw.txt");
        fs::write(&txt_path, b"Halo \xFF\xFE dunia\nBaris 2").unwrap();
        let loaded = load_markdown_file(&txt_path, true, false).unwrap();
        assert!(loaded.metadata.is_plain_text);
        assert_eq!(loaded.metadata.line_count, 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
