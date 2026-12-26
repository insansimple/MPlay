//! Domain pembaruan aplikasi MPlay: parsing semver & rilis terbaru GitHub.

use serde::Deserialize;

pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/insansimple/MPlay/releases/latest";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Semver {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub notes: String,
    pub installer_asset: Option<ReleaseAssetInfo>,
}

/// Mengurai tag semver (`"v1.2.1"` atau `"1.2.1"`); mengabaikan suffix setelah `-`.
#[must_use]
pub fn parse_semver(raw: &str) -> Option<Semver> {
    let clean = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let core = clean.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Semver {
        major,
        minor,
        patch,
    })
}

/// Mengembalikan `true` jika `candidate` lebih baru daripada `current`.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

#[derive(Deserialize)]
struct GhReleasePayload {
    tag_name: String,
    html_url: Option<String>,
    body: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GhAssetPayload>,
}

#[derive(Deserialize)]
struct GhAssetPayload {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    digest: Option<String>,
}

/// Mengurai JSON respons `/releases/latest` GitHub menjadi metadata rilis MPlay.
pub fn parse_github_latest_release(json_str: &str) -> Result<AppReleaseInfo, String> {
    let payload: GhReleasePayload = serde_json::from_str(json_str)
        .map_err(|e| format!("format JSON rilis tidak valid: {e}"))?;
    if payload.draft || payload.prerelease {
        return Err("rilis terbaru berstatus draft/prerelease".into());
    }
    let semver = parse_semver(&payload.tag_name)
        .ok_or_else(|| format!("tag rilis bukan versi aplikasi valid: {}", payload.tag_name))?;
    let installer_asset = pick_windows_installer(&payload.assets);
    Ok(AppReleaseInfo {
        tag_name: payload.tag_name,
        version: format!("{}.{}.{}", semver.major, semver.minor, semver.patch),
        html_url: payload.html_url.unwrap_or_default(),
        notes: payload.body.unwrap_or_default(),
        installer_asset,
    })
}

fn pick_windows_installer(assets: &[GhAssetPayload]) -> Option<ReleaseAssetInfo> {
    let best = assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with("-win64-setup.exe") && lower.starts_with("mplay")
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
        })?;
    let sha256 = best
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::trim)
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);

    Some(ReleaseAssetInfo {
        name: best.name.clone(),
        download_url: best.browser_download_url.clone(),
        size_bytes: best.size,
        sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver_safely() {
        assert_eq!(
            parse_semver("v1.2.1"),
            Some(Semver {
                major: 1,
                minor: 2,
                patch: 1
            })
        );
        assert!(is_newer_version("1.2.1", "v1.2.2"));
        assert!(is_newer_version("v1.2.1", "v1.3.0"));
        assert!(!is_newer_version("1.2.1", "v1.2.1"));
        assert!(!is_newer_version("1.2.2", "v1.2.1"));
        assert_eq!(parse_semver("whisper-vulkan-b5907"), None);
    }

    #[test]
    fn parses_github_release_and_picks_setup_installer() {
        let json = r#"{
            "tag_name": "v1.2.2",
            "html_url": "https://github.com/insansimple/MPlay/releases/tag/v1.2.2",
            "body": "Perbaikan GPU Vulkan",
            "prerelease": false,
            "draft": false,
            "assets": [
                {
                    "name": "MPlay-v1.2.2-win64-portable.zip",
                    "browser_download_url": "https://example.com/portable.zip",
                    "size": 100
                },
                {
                    "name": "MPlay-v1.2.2-win64-setup.exe",
                    "browser_download_url": "https://example.com/setup.exe",
                    "size": 200,
                    "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            ]
        }"#;
        let info = parse_github_latest_release(json).unwrap();
        assert_eq!(info.version, "1.2.2");
        let asset = info.installer_asset.unwrap();
        assert_eq!(asset.name, "MPlay-v1.2.2-win64-setup.exe");
        assert_eq!(asset.size_bytes, 200);
        assert!(asset.sha256.is_some());
    }
}
