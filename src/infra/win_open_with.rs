//! Registrasi integrasi Windows Explorer ("Open With", menu konteks, & AppUserModelID)
//! per-pengguna (HKCU) agar MPlay muncul di Windows tanpa hak Administrator.

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::domain::media_kind::all_supported_extensions;

pub const MPLAY_AUMID: &str = "MPlay.Desktop";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Mengecek apakah binary aplikasi saat ini sudah terdaftar di menu `Open With` Windows (`HKCU`).
#[must_use]
pub fn is_open_with_registered() -> bool {
    #[cfg(windows)]
    {
        let Ok(exe) = env::current_exe() else {
            return false;
        };
        let exe_name = exe_file_name(&exe);
        let key_path = format!("Software\\Classes\\Applications\\{exe_name}\\shell\\open\\command");
        let Ok(key) = windows_registry::CURRENT_USER.open(&key_path) else {
            return false;
        };
        key.get_string("")
            .map(|v| v.contains(&exe.display().to_string()))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Mengecek apakah menu konteks Explorer (`Putar dengan MPlay`) aktif di `HKCU`.
#[must_use]
pub fn is_context_menu_registered() -> bool {
    #[cfg(windows)]
    {
        let Ok(exe) = env::current_exe() else {
            return false;
        };
        let Ok(key) =
            windows_registry::CURRENT_USER.open("Software\\Classes\\*\\shell\\MPlay.Play\\command")
        else {
            return false;
        };
        key.get_string("")
            .map(|v| v.contains(&exe.display().to_string()))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Memastikan AppUserModelID untuk Toast Notification terdaftar di `HKCU`.
pub fn ensure_aumid_registered() {
    #[cfg(windows)]
    {
        let Ok(exe) = env::current_exe() else {
            return;
        };
        let ico = locate_icon_near_exe(&exe);
        let aumid_key = format!("Software\\Classes\\AppUserModelId\\{MPLAY_AUMID}");
        if let Ok(k) = windows_registry::CURRENT_USER.create(&aumid_key) {
            let _ = k.set_string("DisplayName", "MPlay");
            if let Some(ico_path) = ico {
                let _ = k.set_string("IconUri", ico_path.display().to_string());
            }
        }
    }
}

/// Mendaftarkan MPlay ke `Open With` (`HKCU`) dan opsional menu konteks klik kanan Explorer.
pub fn register_open_with_current_exe(include_context_menu: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        let exe = env::current_exe()
            .map_err(|e| format!("gagal menentukan lokasi executable MPlay: {e}"))?;
        let exe_name = exe_file_name(&exe);
        let exe_str = exe.display().to_string();
        let open_cmd = format!("\"{exe_str}\" \"%1\"");
        let enqueue_cmd = format!("\"{exe_str}\" --enqueue \"%1\"");
        let icon_val = locate_icon_near_exe(&exe)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| format!("{exe_str},0"));

        let exts = all_supported_extensions();
        let app_base = format!("Software\\Classes\\Applications\\{exe_name}");
        register_app_entry(&app_base, &open_cmd, &icon_val, &exts)?;
        register_prog_id_and_capabilities(&open_cmd, &icon_val, &exts)?;

        ensure_aumid_registered();
        apply_context_menu(&open_cmd, &enqueue_cmd, &icon_val, include_context_menu)?;
        refresh_windows_shell_cache();

        Ok(format!("MPlay terdaftar di Windows Explorer ({exe_str})"))
    }
    #[cfg(not(windows))]
    {
        let _ = include_context_menu;
        Err("Registrasi menu Open With hanya tersedia di Windows".into())
    }
}

#[cfg(windows)]
fn register_app_entry(
    app_base: &str,
    open_cmd: &str,
    icon_val: &str,
    exts: &[&str],
) -> Result<(), String> {
    write_default_val(app_base, "FriendlyAppName", "MPlay")?;
    write_default_val(&format!("{app_base}\\DefaultIcon"), "", icon_val)?;
    write_default_val(&format!("{app_base}\\shell\\open\\command"), "", open_cmd)?;

    let sup = windows_registry::CURRENT_USER
        .create(format!("{app_base}\\SupportedTypes"))
        .map_err(|e| e.to_string())?;
    for ext in exts {
        sup.set_string(format!(".{ext}"), "")
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(windows)]
fn register_prog_id_and_capabilities(
    open_cmd: &str,
    icon_val: &str,
    exts: &[&str],
) -> Result<(), String> {
    let cu = windows_registry::CURRENT_USER;
    write_default_val("Software\\Classes\\MPlay.Media", "", "Berkas Media MPlay")?;
    write_default_val(
        "Software\\Classes\\MPlay.Media",
        "FriendlyTypeName",
        "Berkas Media MPlay",
    )?;
    write_default_val("Software\\Classes\\MPlay.Media\\DefaultIcon", "", icon_val)?;
    write_default_val(
        "Software\\Classes\\MPlay.Media\\shell\\open\\command",
        "",
        open_cmd,
    )?;

    for ext in exts {
        let prog_key = format!("Software\\Classes\\.{ext}\\OpenWithProgids");
        if let Ok(k) = cu.create(&prog_key) {
            let _ = k.set_string("MPlay.Media", "");
        }
    }

    write_default_val("Software\\MPlay\\Capabilities", "ApplicationName", "MPlay")?;
    write_default_val(
        "Software\\MPlay\\Capabilities",
        "ApplicationDescription",
        "All-in-one desktop media suite",
    )?;
    let assoc = cu
        .create("Software\\MPlay\\Capabilities\\FileAssociations")
        .map_err(|e| e.to_string())?;
    for ext in exts {
        assoc
            .set_string(format!(".{ext}"), "MPlay.Media")
            .map_err(|e| e.to_string())?;
    }
    write_default_val(
        "Software\\RegisteredApplications",
        "MPlay",
        "Software\\MPlay\\Capabilities",
    )
}

/// Menghapus registrasi Open With,Capabilities, dan menu konteks MPlay dari `HKCU`.
pub fn unregister_open_with_current_exe() -> Result<String, String> {
    #[cfg(windows)]
    {
        let exe = env::current_exe()
            .map_err(|e| format!("gagal menentukan lokasi executable MPlay: {e}"))?;
        let exe_name = exe_file_name(&exe);
        let cu = windows_registry::CURRENT_USER;

        let _ = cu.remove_tree(format!("Software\\Classes\\Applications\\{exe_name}"));
        let _ = cu.remove_tree("Software\\Classes\\MPlay.Media");
        let _ = cu.remove_tree("Software\\MPlay");
        if let Ok(reg_apps) = cu
            .options()
            .write()
            .open("Software\\RegisteredApplications")
        {
            let _ = reg_apps.remove_value("MPlay");
        }
        for ext in all_supported_extensions() {
            let prog_key = format!("Software\\Classes\\.{ext}\\OpenWithProgids");
            if let Ok(k) = cu.options().write().open(&prog_key) {
                let _ = k.remove_value("MPlay.Media");
            }
        }
        remove_context_menu_keys();
        refresh_windows_shell_cache();
        Ok("Asosiasi Open With & menu konteks MPlay dicabut dari HKCU".into())
    }
    #[cfg(not(windows))]
    {
        Err("Pencabutan asosiasi hanya tersedia di Windows".into())
    }
}

/// Mengaktifkan atau menghapus menu konteks klik kanan Windows Explorer secara mandiri.
pub fn set_context_menu_enabled(enabled: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        if enabled {
            let exe = env::current_exe()
                .map_err(|e| format!("gagal menentukan lokasi executable MPlay: {e}"))?;
            let exe_str = exe.display().to_string();
            let open_cmd = format!("\"{exe_str}\" \"%1\"");
            let enqueue_cmd = format!("\"{exe_str}\" --enqueue \"%1\"");
            let icon_val = locate_icon_near_exe(&exe)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| format!("{exe_str},0"));
            apply_context_menu(&open_cmd, &enqueue_cmd, &icon_val, true)?;
            refresh_windows_shell_cache();
            Ok("Menu konteks Explorer 'Putar dengan MPlay' diaktifkan".into())
        } else {
            remove_context_menu_keys();
            refresh_windows_shell_cache();
            Ok("Menu konteks Explorer MPlay dihapus".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Menu konteks Explorer hanya tersedia di Windows".into())
    }
}

/// Membuka halaman pengaturan Aplikasi Bawaan Windows (`ms-settings:defaultapps`).
pub fn open_windows_default_apps() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg("ms-settings:defaultapps")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("gagal membuka Pengaturan Aplikasi Bawaan Windows: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("Hanya tersedia di Windows".into())
    }
}

#[cfg(windows)]
fn apply_context_menu(
    open_cmd: &str,
    enqueue_cmd: &str,
    icon_val: &str,
    enable: bool,
) -> Result<(), String> {
    if !enable {
        remove_context_menu_keys();
        return Ok(());
    }
    write_default_val(
        "Software\\Classes\\*\\shell\\MPlay.Play",
        "",
        "Putar dengan MPlay",
    )?;
    write_default_val("Software\\Classes\\*\\shell\\MPlay.Play", "Icon", icon_val)?;
    write_default_val(
        "Software\\Classes\\*\\shell\\MPlay.Play\\command",
        "",
        open_cmd,
    )?;

    write_default_val(
        "Software\\Classes\\*\\shell\\MPlay.Enqueue",
        "",
        "Tambahkan ke Antrean MPlay",
    )?;
    write_default_val(
        "Software\\Classes\\*\\shell\\MPlay.Enqueue",
        "Icon",
        icon_val,
    )?;
    write_default_val(
        "Software\\Classes\\*\\shell\\MPlay.Enqueue\\command",
        "",
        enqueue_cmd,
    )?;

    write_default_val(
        "Software\\Classes\\Directory\\shell\\MPlay.Play",
        "",
        "Putar Folder dengan MPlay",
    )?;
    write_default_val(
        "Software\\Classes\\Directory\\shell\\MPlay.Play",
        "Icon",
        icon_val,
    )?;
    write_default_val(
        "Software\\Classes\\Directory\\shell\\MPlay.Play\\command",
        "",
        enqueue_cmd,
    )?;
    Ok(())
}

#[cfg(windows)]
fn remove_context_menu_keys() {
    let cu = windows_registry::CURRENT_USER;
    let _ = cu.remove_tree("Software\\Classes\\*\\shell\\MPlay.Play");
    let _ = cu.remove_tree("Software\\Classes\\*\\shell\\MPlay.Enqueue");
    let _ = cu.remove_tree("Software\\Classes\\Directory\\shell\\MPlay.Play");
}

#[cfg(windows)]
fn write_default_val(key_path: &str, name: &str, val: &str) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER
        .create(key_path)
        .map_err(|e| format!("gagal menulis registry {key_path}: {e}"))?;
    key.set_string(name, val)
        .map_err(|e| format!("gagal mengisi nilai {key_path}: {e}"))
}

#[cfg(windows)]
fn refresh_windows_shell_cache() {
    let mut cmd = Command::new("ie4uinit.exe");
    cmd.arg("-show").stdout(Stdio::null()).stderr(Stdio::null());
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd.spawn();
}

#[cfg(windows)]
fn exe_file_name(exe: &Path) -> &str {
    exe.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("media_player.exe")
}

/// Membangun skrip `.reg` `HKCU\Software\Classes` untuk seluruh ekstensi yang didukung MPlay.
#[cfg(test)]
#[must_use]
pub fn build_open_with_reg_script(exe_path: &Path, ico_path: Option<&Path>) -> String {
    let exe_name = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("media_player.exe");
    let exe_esc = escape_reg_value(&exe_path.display().to_string());
    let icon_esc = ico_path
        .map(|p| escape_reg_value(&p.display().to_string()))
        .unwrap_or_else(|| format!("{exe_esc},0"));

    let mut s = String::from("Windows Registry Editor Version 5.00\r\n\r\n");
    s.push_str(&format!(
        "[HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{exe_name}]\r\n\
         \"FriendlyAppName\"=\"MPlay\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{exe_name}\\DefaultIcon]\r\n\
         @=\"{icon_esc}\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{exe_name}\\shell\\open\\command]\r\n\
         @=\"\\\"{exe_esc}\\\" \\\"%1\\\"\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\Applications\\{exe_name}\\SupportedTypes]\r\n"
    ));

    let exts = all_supported_extensions();
    for ext in &exts {
        s.push_str(&format!("\".{ext}\"=\"\"\r\n"));
    }
    s.push_str("\r\n");

    s.push_str(&format!(
        "[HKEY_CURRENT_USER\\Software\\Classes\\MPlay.Media]\r\n\
         @=\"Berkas Media MPlay\"\r\n\
         \"FriendlyTypeName\"=\"Berkas Media MPlay\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\MPlay.Media\\DefaultIcon]\r\n\
         @=\"{icon_esc}\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\Classes\\MPlay.Media\\shell\\open\\command]\r\n\
         @=\"\\\"{exe_esc}\\\" \\\"%1\\\"\"\r\n\r\n"
    ));

    for ext in &exts {
        s.push_str(&format!(
            "[HKEY_CURRENT_USER\\Software\\Classes\\.{ext}\\OpenWithProgids]\r\n\
             \"MPlay.Media\"=\"\"\r\n\r\n"
        ));
    }

    s.push_str(
        "[HKEY_CURRENT_USER\\Software\\MPlay\\Capabilities]\r\n\
         \"ApplicationName\"=\"MPlay\"\r\n\
         \"ApplicationDescription\"=\"All-in-one desktop media suite\"\r\n\r\n\
         [HKEY_CURRENT_USER\\Software\\MPlay\\Capabilities\\FileAssociations]\r\n",
    );
    for ext in &exts {
        s.push_str(&format!("\".{ext}\"=\"MPlay.Media\"\r\n"));
    }
    s.push_str(
        "\r\n[HKEY_CURRENT_USER\\Software\\RegisteredApplications]\r\n\
         \"MPlay\"=\"Software\\\\MPlay\\\\Capabilities\"\r\n",
    );
    s
}

#[cfg(windows)]
pub(crate) fn locate_icon_near_exe(exe_path: &Path) -> Option<PathBuf> {
    if let Some(dir) = exe_path.parent() {
        let same_dir = dir.join("mplay.ico");
        if same_dir.is_file() {
            return Some(same_dir);
        }
    }
    let repo_ico = PathBuf::from("ui").join("assets").join("mplay.ico");
    repo_ico.is_file().then_some(repo_ico)
}

#[cfg(test)]
fn escape_reg_value(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_reg_entries_for_all_supported_extensions() {
        let exe = PathBuf::from(r"C:\Program Files\MPlay\media_player.exe");
        let ico = PathBuf::from(r"C:\Program Files\MPlay\mplay.ico");
        let script = build_open_with_reg_script(&exe, Some(&ico));

        assert!(script.starts_with("Windows Registry Editor Version 5.00"));
        assert!(script.contains(r"Applications\media_player.exe\SupportedTypes"));
        assert!(script.contains(r#"@="\"C:\\Program Files\\MPlay\\media_player.exe\" \"%1\"""#));
        for ext in [".mp4", ".mp3", ".psd", ".heic", ".pdf", ".md", ".m3u8"] {
            assert!(script.contains(&format!("\"{ext}\"=\"\"")), "{ext}");
            assert!(
                script.contains(&format!("Software\\Classes\\{ext}\\OpenWithProgids")),
                "{ext}"
            );
        }
    }
}
