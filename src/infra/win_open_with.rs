//! Registrasi integrasi menu konteks "Open With" (Buka dengan) Windows per-pengguna (HKCU)
//! agar MPlay muncul pada klik kanan seluruh format media yang didukung tanpa hak Administrator.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::domain::media_kind::all_supported_extensions;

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
        let exe_name = exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media_player.exe");
        let key =
            format!("HKCU\\Software\\Classes\\Applications\\{exe_name}\\shell\\open\\command");
        let mut cmd = Command::new("reg.exe");
        cmd.args(["query", &key, "/ve"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let Ok(out) = cmd.output() else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        stdout.contains(&exe.display().to_string())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Mendaftarkan executable aktif saat ini ke menu klik-kanan `Open With` Windows (`HKCU`).
pub fn register_open_with_current_exe() -> Result<String, String> {
    #[cfg(windows)]
    {
        let exe = env::current_exe()
            .map_err(|e| format!("gagal menentukan lokasi executable MPlay: {e}"))?;
        let exe_str = exe.display().to_string();
        let ico = locate_icon_near_exe(&exe);
        let script = build_open_with_reg_script(&exe, ico.as_deref());

        let tmp = env::temp_dir().join(format!("mplay_open_with_{}.reg", std::process::id()));
        write_utf16le_with_bom(&tmp, &script)?;

        let mut cmd = Command::new("reg.exe");
        cmd.args(["import"])
            .arg(&tmp)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd
            .output()
            .map_err(|e| format!("gagal menjalankan reg.exe: {e}"));
        let _ = fs::remove_file(&tmp);
        let out = out?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "reg.exe gagal mengimpor registrasi Open With".into()
            } else {
                err
            });
        }
        Ok(format!("MPlay terdaftar di Open With ({exe_str})"))
    }
    #[cfg(not(windows))]
    {
        Err("Registrasi menu Open With hanya tersedia di Windows".into())
    }
}

/// Membangun skrip `.reg` `HKCU\Software\Classes` untuk seluruh ekstensi yang didukung MPlay.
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
fn locate_icon_near_exe(exe_path: &Path) -> Option<PathBuf> {
    if let Some(dir) = exe_path.parent() {
        let same_dir = dir.join("mplay.ico");
        if same_dir.is_file() {
            return Some(same_dir);
        }
    }
    let repo_ico = PathBuf::from("ui").join("assets").join("mplay.ico");
    repo_ico.is_file().then_some(repo_ico)
}

#[cfg(windows)]
fn write_utf16le_with_bom(path: &Path, text: &str) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(path, bytes).map_err(|e| format!("gagal menulis berkas reg sementara: {e}"))
}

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
