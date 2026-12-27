//! Penyiapan folder ekstensi Chrome `MPlay Web Grabber` & registrasi Chrome Native Messaging Host.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Serialize;

use crate::domain::downloader::{DEFAULT_EXTENSION_ID, DownloadError, NATIVE_HOST_NAME};

const MANIFEST_JSON: &str = include_str!("../../extensions/mplay-chrome-extension/manifest.json");
const CONTENT_JS: &str = include_str!("../../extensions/mplay-chrome-extension/content.js");
const BACKGROUND_JS: &str = include_str!("../../extensions/mplay-chrome-extension/background.js");
const POPUP_HTML: &str = include_str!("../../extensions/mplay-chrome-extension/popup.html");
const POPUP_CSS: &str = include_str!("../../extensions/mplay-chrome-extension/popup.css");
const POPUP_JS: &str = include_str!("../../extensions/mplay-chrome-extension/popup.js");
const OPTIONS_HTML: &str = include_str!("../../extensions/mplay-chrome-extension/options.html");
const OPTIONS_JS: &str = include_str!("../../extensions/mplay-chrome-extension/options.js");
const README_MD: &str = include_str!("../../extensions/mplay-chrome-extension/README.md");
const ICON_16: &[u8] = include_bytes!("../../extensions/mplay-chrome-extension/icons/icon16.png");
const ICON_32: &[u8] = include_bytes!("../../extensions/mplay-chrome-extension/icons/icon32.png");
const ICON_48: &[u8] = include_bytes!("../../extensions/mplay-chrome-extension/icons/icon48.png");
const ICON_128: &[u8] = include_bytes!("../../extensions/mplay-chrome-extension/icons/icon128.png");

#[derive(Debug, Clone)]
pub struct ChromeExtensionStatus {
    pub extension_dir: PathBuf,
    pub native_host_registered: bool,
    pub connected_recently: bool,
    pub installed_or_ready: bool,
}

#[derive(Serialize)]
struct NativeHostManifest {
    name: &'static str,
    description: &'static str,
    path: String,
    #[serde(rename = "type")]
    host_type: &'static str,
    allowed_origins: Vec<String>,
}

/// Menjamin berkas ekstensi Chrome MV3 tersedia di `data_dir/chrome-extension` dan mengembalikan path-nya.
pub fn ensure_extension_folder_ready(data_dir: &Path) -> Result<PathBuf, DownloadError> {
    let ext_dir = data_dir.join("chrome-extension");
    let icons_dir = ext_dir.join("icons");
    fs::create_dir_all(&icons_dir)
        .map_err(|e| DownloadError::Io(format!("gagal membuat folder ekstensi Chrome: {e}")))?;

    let text_files = [
        ("manifest.json", MANIFEST_JSON),
        ("content.js", CONTENT_JS),
        ("background.js", BACKGROUND_JS),
        ("popup.html", POPUP_HTML),
        ("popup.css", POPUP_CSS),
        ("popup.js", POPUP_JS),
        ("options.html", OPTIONS_HTML),
        ("options.js", OPTIONS_JS),
        ("README.md", README_MD),
    ];
    for (name, content) in text_files {
        fs::write(ext_dir.join(name), content.as_bytes())
            .map_err(|e| DownloadError::Io(format!("gagal menulis {name}: {e}")))?;
    }

    let icons = [
        ("icon16.png", ICON_16),
        ("icon32.png", ICON_32),
        ("icon48.png", ICON_48),
        ("icon128.png", ICON_128),
    ];
    for (name, bytes) in icons {
        fs::write(icons_dir.join(name), bytes)
            .map_err(|e| DownloadError::Io(format!("gagal menulis icons/{name}: {e}")))?;
    }

    if let Some(bundled) = bundled_exe_extension_dir() {
        return Ok(bundled);
    }
    Ok(ext_dir)
}

#[must_use]
pub fn bundled_exe_extension_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?.join("chrome-extension");
    dir.join("manifest.json").is_file().then_some(dir)
}

#[must_use]
pub fn extension_install_dir(data_dir: &Path) -> PathBuf {
    bundled_exe_extension_dir().unwrap_or_else(|| data_dir.join("chrome-extension"))
}

/// Memeriksa status keterpasangan folder ekstensi, Native Messaging Host registry, dan koneksi aktif.
#[must_use]
pub fn probe_chrome_extension_status(
    data_dir: &Path,
    last_bridge_seen_unix: i64,
) -> ChromeExtensionStatus {
    let ext_dir = extension_install_dir(data_dir);
    let native_host_registered = is_native_host_registered();
    let connected_recently = last_bridge_seen_unix > 0;
    ChromeExtensionStatus {
        extension_dir: ext_dir,
        native_host_registered,
        connected_recently,
        installed_or_ready: native_host_registered || connected_recently,
    }
}

/// Memvalidasi ID ekstensi Chrome (32 huruf `a-p` atau huruf/angka non-kosong aman).
#[must_use]
pub fn normalize_extension_id(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches("chrome-extension://")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let is_valid = (cleaned.len() == 32
        && cleaned.chars().all(|c| c.is_ascii_lowercase() && c <= 'p'))
        || (cleaned.len() >= 16 && cleaned.chars().all(|c| c.is_ascii_alphanumeric()));
    is_valid.then_some(cleaned)
}

/// Mendaftarkan manifest Chrome Native Messaging Host di `HKCU` untuk Chrome, Edge, dan Brave.
/// Selalu menyertakan `DEFAULT_EXTENSION_ID` tetap dan menerima ID tambahan opsional (mis. Web Store).
pub fn register_native_messaging_host(
    data_dir: &Path,
    extra_extension_id: &str,
) -> Result<PathBuf, DownloadError> {
    let trimmed = extra_extension_id.trim();
    let mut allowed_origins = vec![format!("chrome-extension://{DEFAULT_EXTENSION_ID}/")];
    if !trimmed.is_empty() {
        let clean_id = normalize_extension_id(trimmed).ok_or_else(|| {
            DownloadError::Bridge(
                "Extension ID Chrome tidak valid (salin 32 karakter ID dari chrome://extensions)"
                    .into(),
            )
        })?;
        let origin = format!("chrome-extension://{clean_id}/");
        if !allowed_origins.contains(&origin) {
            allowed_origins.push(origin);
        }
    }

    let exe = env::current_exe()
        .map_err(|e| DownloadError::Io(format!("gagal membaca lokasi media_player.exe: {e}")))?;

    let host_json_path = data_dir.join(format!("{NATIVE_HOST_NAME}.json"));
    let manifest = NativeHostManifest {
        name: NATIVE_HOST_NAME,
        description: "MPlay Web Grabber Native Messaging Host",
        path: exe.to_string_lossy().into_owned(),
        host_type: "stdio",
        allowed_origins,
    };
    let serialized = serde_json::to_string_pretty(&manifest)
        .map_err(|e| DownloadError::Bridge(e.to_string()))?;
    fs::write(&host_json_path, serialized)
        .map_err(|e| DownloadError::Io(format!("gagal menulis manifest native host: {e}")))?;

    #[cfg(windows)]
    {
        let json_str = host_json_path.to_string_lossy().into_owned();
        for base in native_host_reg_keys() {
            let reg_key = format!("{base}\\{NATIVE_HOST_NAME}");
            let key = windows_registry::CURRENT_USER
                .create(&reg_key)
                .map_err(|e| {
                    DownloadError::Io(format!("gagal membuat key registry {reg_key}: {e}"))
                })?;
            key.set_string("", &json_str)
                .map_err(|e| DownloadError::Io(format!("gagal menulis registry {reg_key}: {e}")))?;
        }
    }

    Ok(host_json_path)
}

/// Menyelaraskan manifest Native Host yang sudah terdaftar agar mengarah ke executable aktif & ID tetap.
pub fn sync_registered_native_host_if_present(data_dir: &Path, extra_extension_id: &str) {
    if is_native_host_registered() {
        let _ = register_native_messaging_host(data_dir, extra_extension_id);
    }
}

/// Menghapus registrasi Chrome Native Messaging Host dari `HKCU`.
pub fn unregister_native_messaging_host(data_dir: &Path) -> Result<(), DownloadError> {
    #[cfg(windows)]
    {
        for base in native_host_reg_keys() {
            let reg_key = format!("{base}\\{NATIVE_HOST_NAME}");
            let _ = windows_registry::CURRENT_USER.remove_tree(&reg_key);
        }
    }
    let host_json_path = data_dir.join(format!("{NATIVE_HOST_NAME}.json"));
    if host_json_path.exists() {
        let _ = fs::remove_file(host_json_path);
    }
    Ok(())
}

/// Membuka halaman `chrome://extensions` (atau fallback browser default) serta folder ekstensi.
pub fn open_chrome_extensions_and_folder(ext_dir: &Path) {
    let _ = open_path_in_shell(ext_dir);
    #[cfg(windows)]
    {
        // Coba luncurkan chrome langsung ke chrome://extensions agar user tinggal Load unpacked.
        for candidate in [
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ] {
            if Path::new(candidate).is_file() {
                let _ = Command::new(candidate)
                    .arg("chrome://extensions")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                return;
            }
        }
        let _ = Command::new("cmd")
            .args(["/C", "start", "", "chrome://extensions"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn open_path_in_shell(path: &Path) -> Result<(), std::io::Error> {
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

#[must_use]
fn is_native_host_registered() -> bool {
    #[cfg(windows)]
    {
        for base in native_host_reg_keys() {
            let reg_key = format!("{base}\\{NATIVE_HOST_NAME}");
            if let Ok(key) = windows_registry::CURRENT_USER.open(&reg_key)
                && let Ok(val) = key.get_string("")
                && Path::new(val.trim()).is_file()
            {
                return true;
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn native_host_reg_keys() -> [&'static str; 3] {
    [
        r"Software\Google\Chrome\NativeMessagingHosts",
        r"Software\Microsoft\Edge\NativeMessagingHosts",
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
    ]
}
