//! Cache disk & decoder thumbnail video YouTube (JPEG/WebP/PNG -> RGBA8 + cache PNG kecil).

use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{DynamicImage, GenericImageView, ImageFormat, imageops::FilterType};

use crate::infra::{http::HttpClient, logo_cache::is_likely_image_payload};

const MAX_THUMB_BYTES: usize = 3 * 1024 * 1024;
const THUMB_SUBDIR: &str = "youtube_thumbs";
const THUMB_MAX_W: u32 = 336;
const THUMB_MAX_H: u32 = 189;

/// Hasil dekode thumbnail siap pakai untuk `slint::Image::from_rgba8`.
pub struct DecodedThumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Mengembalikan nama berkas cache PNG yang aman berdasarkan `video_id`.
#[must_use]
pub fn thumb_cache_filename(video_id: &str) -> String {
    let safe_id: String = video_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let stem = if safe_id.is_empty() {
        "thumb"
    } else {
        &safe_id
    };
    format!("{stem}.png")
}

/// Mengambil thumbnail dari cache disk atau mengunduhnya (dengan fallback `hqdefault.jpg`/`mqdefault.jpg`),
/// mendekode seluruh format (`JPEG`, `WebP`, `PNG`), lalu menyimpannya ke cache PNG ringkas.
pub fn fetch_or_cached_thumb_rgba(
    client: &HttpClient,
    cache_dir: &Path,
    video_id: &str,
    thumbnail_url: &str,
) -> Option<DecodedThumb> {
    let dir = cache_dir.join(THUMB_SUBDIR);
    let cache_path = dir.join(thumb_cache_filename(video_id));
    if cache_path.is_file()
        && let Ok(img) = image::open(&cache_path)
    {
        return Some(to_decoded_thumb(img));
    }

    for url in build_candidate_urls(video_id, thumbnail_url) {
        let Ok(bytes) = client.fetch_limited(&url, MAX_THUMB_BYTES, None, &[]) else {
            continue;
        };
        if !is_likely_image_payload(&bytes) {
            continue;
        }
        let Ok(img) = image::load_from_memory(&bytes) else {
            continue;
        };
        let resized = resize_thumb_if_needed(img);
        save_png_cache(&dir, &cache_path, &resized);
        return Some(to_decoded_thumb(resized));
    }
    None
}

fn build_candidate_urls(video_id: &str, primary: &str) -> Vec<String> {
    let mut urls = Vec::with_capacity(3);
    if primary.starts_with("http://") || primary.starts_with("https://") {
        urls.push(primary.to_string());
    }
    if !video_id.trim().is_empty() {
        for variant in ["hqdefault.jpg", "mqdefault.jpg"] {
            let fallback = format!("https://i.ytimg.com/vi/{video_id}/{variant}");
            if !urls.contains(&fallback) {
                urls.push(fallback);
            }
        }
    }
    urls
}

fn resize_thumb_if_needed(img: DynamicImage) -> DynamicImage {
    let (w, h) = img.dimensions();
    if w > THUMB_MAX_W || h > THUMB_MAX_H {
        img.resize(THUMB_MAX_W, THUMB_MAX_H, FilterType::Triangle)
    } else {
        img
    }
}

fn to_decoded_thumb(img: DynamicImage) -> DecodedThumb {
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    DecodedThumb {
        width,
        height,
        rgba: rgba.into_raw(),
    }
}

fn save_png_cache(dir: &Path, path: &PathBuf, img: &DynamicImage) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = path.with_extension("part");
    if img.save_with_format(&tmp, ImageFormat::Png).is_ok() {
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    } else {
        let _ = fs::remove_file(&tmp);
    }
}
