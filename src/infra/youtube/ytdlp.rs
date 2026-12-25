//! Runner sidecar `yt-dlp`: deteksi lokasi biner, pencarian video, metadata URL, dan pembaruan CLI.

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::RwLock,
};

use serde_json::Value;

use crate::domain::youtube::{
    YoutubeChannelSub, YoutubeError, YoutubeVideoItem, channel_rss_url, extract_channel_id,
    format_duration_secs, format_view_count,
};

const YTDLP_BIN_NAME: &str = if cfg!(windows) {
    "yt-dlp.exe"
} else {
    "yt-dlp"
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static MANAGED_YTDLP_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Mendaftarkan direktori managed `yt-dlp` di `AppPaths.bin_dir/yt-dlp`.
pub fn set_managed_ytdlp_dir(dir: PathBuf) {
    if let Ok(mut g) = MANAGED_YTDLP_DIR.write() {
        *g = Some(dir);
    }
}

/// Mengecek keberadaan biner `yt-dlp` di sebelah exe, `bin/yt-dlp`, `vendor/yt-dlp`, atau `PATH`.
#[must_use]
pub fn locate_ytdlp_binary() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for candidate in [
            dir.join(YTDLP_BIN_NAME),
            dir.join("yt-dlp").join(YTDLP_BIN_NAME),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(g) = MANAGED_YTDLP_DIR.read()
        && let Some(dir) = g.as_ref()
    {
        let managed = dir.join(YTDLP_BIN_NAME);
        if managed.is_file() {
            return Some(managed);
        }
    }
    let vendor = PathBuf::from("vendor").join("yt-dlp").join(YTDLP_BIN_NAME);
    if vendor.is_file() {
        return Some(vendor);
    }
    find_in_path(YTDLP_BIN_NAME)
}

/// Mendeteksi runtime JS opsional (`deno` atau `node`) untuk dukungan challenge YouTube `yt-dlp`.
#[must_use]
pub fn locate_js_runtime() -> Option<(&'static str, PathBuf)> {
    let deno = if cfg!(windows) { "deno.exe" } else { "deno" };
    if let Some(p) = find_in_path(deno) {
        return Some(("deno", p));
    }
    let node = if cfg!(windows) { "node.exe" } else { "node" };
    find_in_path(node).map(|p| ("node", p))
}

fn find_in_path(bin_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Mencari video YouTube bertahap (lazy pagination) memakai `ytsearch<end>:<query> --playlist-items <start>:<end>`.
pub fn search_videos_page(
    query: &str,
    start_1based: usize,
    page_size: usize,
) -> Result<(Vec<YoutubeVideoItem>, bool), YoutubeError> {
    let clean = query.trim();
    if clean.is_empty() {
        return Err(YoutubeError::InvalidUrl("kata kunci kosong".into()));
    }
    let start = start_1based.max(1);
    let count = page_size.clamp(1, 30);
    let end = start + count; // Minta +1 item untuk mendeteksi apakah masih ada halaman berikut.
    let target = format!("ytsearch{end}:{clean}");
    let range = format!("{start}:{end}");
    let raw_json = run_ytdlp_json(&[
        &target,
        "--playlist-items",
        &range,
        "--dump-single-json",
        "--flat-playlist",
    ])?;
    let mut items = parse_ytdlp_json_items(&raw_json)?;
    let has_more = items.len() > count;
    if has_more {
        items.truncate(count);
    }
    Ok((items, has_more))
}

/// Mengambil metadata satu video atau playlist YouTube dari URL langsung.
pub fn resolve_url_metadata(url: &str) -> Result<Vec<YoutubeVideoItem>, YoutubeError> {
    let raw_json = run_ytdlp_json(&["-J", "--flat-playlist", url])?;
    parse_ytdlp_json_items(&raw_json)
}

/// Mengambil daftar video milik satu channel secara bertahap (mengatasi batas 15 item pada XML RSS).
pub fn resolve_channel_videos_page(
    channel_id: &str,
    start_1based: usize,
    page_size: usize,
) -> Result<(Vec<YoutubeVideoItem>, bool), YoutubeError> {
    let clean_id = channel_id.trim();
    if clean_id.is_empty() {
        return Err(YoutubeError::InvalidUrl("ID channel kosong".into()));
    }
    let start = start_1based.max(1);
    let count = page_size.clamp(1, 30);
    let end = start + count;
    let url = format!("https://www.youtube.com/channel/{clean_id}/videos");
    let range = format!("{start}:{end}");
    let raw_json = run_ytdlp_json(&[
        "--playlist-items",
        &range,
        "--dump-single-json",
        "--flat-playlist",
        &url,
    ])?;
    let mut items = parse_ytdlp_json_items(&raw_json)?;
    for item in &mut items {
        if item.channel_id.is_empty() {
            item.channel_id = clean_id.to_string();
        }
    }
    let has_more = items.len() > count;
    if has_more {
        items.truncate(count);
    }
    Ok((items, has_more))
}

/// Mengambil informasi channel (`channel_id`, nama, feed RSS) dari URL channel, `@handle`, atau video.
pub fn resolve_channel_metadata(url: &str) -> Result<YoutubeChannelSub, YoutubeError> {
    let raw_json = run_ytdlp_json(&["-J", "--playlist-items", "1", url])?;
    parse_ytdlp_channel_json(&raw_json)
}

/// Menjalankan pembaruan mandiri `yt-dlp -U` pada biner yang terpasang.
pub fn update_ytdlp() -> Result<String, YoutubeError> {
    let bin = locate_ytdlp_binary().ok_or(YoutubeError::EngineMissing)?;
    let mut cmd = build_base_command(&bin);
    cmd.arg("-U");
    let out = cmd
        .output()
        .map_err(|e| YoutubeError::Network(format!("gagal menjalankan yt-dlp -U: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        return Ok(if stdout.is_empty() {
            "yt-dlp sudah versi terbaru".into()
        } else {
            stdout
        });
    }
    let detail = if stderr.is_empty() { stdout } else { stderr };
    Err(YoutubeError::DownloadFailed(detail))
}

pub(super) fn build_base_command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some((kind, rt_path)) = locate_js_runtime() {
        cmd.args(["--js-runtimes", &format!("{kind}:{}", rt_path.display())]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_ytdlp_json(extra_args: &[&str]) -> Result<String, YoutubeError> {
    let bin = locate_ytdlp_binary().ok_or(YoutubeError::EngineMissing)?;
    let mut cmd = build_base_command(&bin);
    cmd.args(["--no-warnings", "--ignore-errors"]);
    cmd.args(extra_args);
    let out = cmd
        .output()
        .map_err(|e| YoutubeError::Network(format!("gagal menjalankan yt-dlp: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !stdout.is_empty() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        return Err(YoutubeError::ParseFailed(
            "yt-dlp tidak mengembalikan data video".into(),
        ));
    }
    Err(YoutubeError::Network(if stderr.is_empty() {
        "yt-dlp keluar dengan status gagal".into()
    } else {
        stderr
    }))
}

/// Mengurai JSON hasil `yt-dlp -J` atau `--dump-single-json` menjadi daftar `YoutubeVideoItem`.
pub fn parse_ytdlp_json_items(raw_json: &str) -> Result<Vec<YoutubeVideoItem>, YoutubeError> {
    let val: Value =
        serde_json::from_str(raw_json).map_err(|e| YoutubeError::ParseFailed(e.to_string()))?;

    if let Some(entries) = val.get("entries").and_then(Value::as_array) {
        let parent_channel_id = json_str(&val, "channel_id").unwrap_or_default();
        let parent_channel_name = json_str(&val, "channel")
            .or_else(|| json_str(&val, "uploader"))
            .unwrap_or_default();

        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            if let Some(item) = entry_to_video_item(entry, &parent_channel_id, &parent_channel_name)
            {
                items.push(item);
            }
        }
        return Ok(items);
    }

    let Some(single) = entry_to_video_item(&val, "", "") else {
        return Err(YoutubeError::ParseFailed(
            "metadata video YouTube tidak lengkap".into(),
        ));
    };
    Ok(vec![single])
}

/// Mengurai informasi channel dari JSON hasil `yt-dlp -J`.
pub fn parse_ytdlp_channel_json(raw_json: &str) -> Result<YoutubeChannelSub, YoutubeError> {
    let val: Value =
        serde_json::from_str(raw_json).map_err(|e| YoutubeError::ParseFailed(e.to_string()))?;

    let first_entry = val
        .get("entries")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first());

    let channel_id = json_str(&val, "channel_id")
        .or_else(|| first_entry.and_then(|e| json_str(e, "channel_id")))
        .or_else(|| json_str(&val, "channel_url").and_then(|u| extract_channel_id(&u)))
        .ok_or_else(|| YoutubeError::ParseFailed("ID channel YouTube tidak ditemukan".into()))?;

    let channel_name = json_str(&val, "channel")
        .or_else(|| json_str(&val, "uploader"))
        .or_else(|| first_entry.and_then(|e| json_str(e, "channel")))
        .or_else(|| first_entry.and_then(|e| json_str(e, "uploader")))
        .unwrap_or_else(|| channel_id.clone());

    let channel_url = json_str(&val, "channel_url")
        .or_else(|| first_entry.and_then(|e| json_str(e, "channel_url")))
        .unwrap_or_else(|| format!("https://www.youtube.com/channel/{channel_id}"));

    let feed_url = channel_rss_url(&channel_id)?;
    Ok(YoutubeChannelSub {
        channel_id,
        channel_name,
        channel_url,
        feed_url,
        added_at: 0,
        last_refreshed_at: 0,
    })
}

fn entry_to_video_item(
    entry: &Value,
    fallback_channel_id: &str,
    fallback_channel_name: &str,
) -> Option<YoutubeVideoItem> {
    let video_id = json_str(entry, "id")?;
    let title = json_str(entry, "title")?;
    if title == "[Private video]" || title == "[Deleted video]" {
        return None;
    }

    let watch_url = json_str(entry, "webpage_url")
        .or_else(|| json_str(entry, "url").filter(|u| u.starts_with("http")))
        .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={video_id}"));

    let channel_id = json_str(entry, "channel_id").unwrap_or_else(|| fallback_channel_id.into());
    let channel_name = json_str(entry, "channel")
        .or_else(|| json_str(entry, "uploader"))
        .unwrap_or_else(|| fallback_channel_name.into());

    let is_live = entry
        .get("is_live")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let duration_secs = entry
        .get("duration")
        .and_then(Value::as_f64)
        .map(|d| d.max(0.0).round() as u64)
        .unwrap_or(0);
    let duration_label = if is_live {
        "LIVE".into()
    } else if duration_secs > 0 {
        format_duration_secs(duration_secs)
    } else {
        json_str(entry, "duration_string").unwrap_or_default()
    };

    let published_label = json_str(entry, "upload_date")
        .map(|d| format_upload_date(&d))
        .unwrap_or_default();
    let view_count_label = entry
        .get("view_count")
        .and_then(Value::as_u64)
        .map(format_view_count)
        .unwrap_or_default();

    let thumbnail_url = pick_thumbnail_url(entry, &video_id);

    Some(YoutubeVideoItem {
        video_id,
        title,
        watch_url,
        channel_id,
        channel_name,
        duration_secs,
        duration_label,
        published_label,
        view_count_label,
        thumbnail_url,
        is_live,
    })
}

fn pick_thumbnail_url(entry: &Value, video_id: &str) -> String {
    if let Some(url) = json_str(entry, "thumbnail")
        && is_jpeg_or_png_url(&url)
    {
        return url;
    }
    if let Some(arr) = entry.get("thumbnails").and_then(Value::as_array)
        && let Some(jpg_url) = arr
            .iter()
            .rev()
            .filter_map(|t| json_str(t, "url"))
            .find(|u| is_jpeg_or_png_url(u))
    {
        return jpg_url;
    }
    format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
}

fn is_jpeg_or_png_url(url: &str) -> bool {
    let base = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    !base.contains("/vi_webp/")
        && (base.ends_with(".jpg") || base.ends_with(".jpeg") || base.ends_with(".png"))
}

fn format_upload_date(raw: &str) -> String {
    if raw.len() == 8 && raw.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &raw[0..4], &raw[4..6], &raw[6..8])
    } else {
        raw.to_string()
    }
}

fn json_str(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
