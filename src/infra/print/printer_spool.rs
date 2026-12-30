//! Spooler printer OS lintas-platform: enumerasi printer & cetak multi-halaman satu job
//! di Windows tanpa memunculkan jendela CMD (`CREATE_NO_WINDOW`).

use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use image::RgbaImage;

use crate::domain::print::{PrintError, PrintJobConfig, PrinterDeviceInfo};

use super::RenderedPrintPage;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Mengambil daftar printer yang terpasang pada OS secara aman.
#[must_use]
pub fn list_printers() -> Vec<PrinterDeviceInfo> {
    #[cfg(windows)]
    {
        if let Some(list) = list_windows_printers() {
            return list;
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(list) = list_cups_printers() {
            return list;
        }
    }
    Vec::new()
}

/// Mengirim seluruh halaman cetak sebagai satu pekerjaan printer.
pub fn print_pages_to_printer(
    config: &PrintJobConfig,
    pages: &[RenderedPrintPage],
) -> Result<(), PrintError> {
    if pages.is_empty() {
        return Err(PrintError::RenderFailed(
            "tidak ada halaman untuk dicetak".into(),
        ));
    }
    if config.printer_name.trim().is_empty() {
        return Err(PrintError::NoPrintersAvailable);
    }

    let tmp_dir = TempPrintJobDir::new()?;
    let mut page_files = Vec::with_capacity(pages.len());
    for (idx, page) in pages.iter().enumerate() {
        let img = RgbaImage::from_raw(page.width, page.height, page.rgba.clone())
            .ok_or_else(|| PrintError::RenderFailed("buffer gambar halaman tidak valid".into()))?;
        let path = tmp_dir.dir.join(format!("page_{idx:04}.png"));
        img.save(&path).map_err(|err| {
            PrintError::SpoolFailed(format!("gagal menyiapkan halaman sementara: {err}"))
        })?;
        page_files.push(path);
    }

    #[cfg(windows)]
    {
        spool_windows_print_document(config, &page_files)
    }
    #[cfg(not(windows))]
    {
        spool_cups_print(config, &page_files)
    }
}

struct TempPrintJobDir {
    dir: PathBuf,
}

impl TempPrintJobDir {
    fn new() -> Result<Self, PrintError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("mplay_print_{}_{}", std::process::id(), nanos));
        fs::create_dir_all(&dir).map_err(|err| {
            PrintError::SpoolFailed(format!("gagal membuat direktori spool sementara: {err}"))
        })?;
        Ok(Self { dir })
    }
}

impl Drop for TempPrintJobDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(windows)]
fn list_windows_printers() -> Option<Vec<PrinterDeviceInfo>> {
    let script = concat!(
        "Add-Type -AssemblyName System.Drawing; ",
        "$def = (New-Object System.Drawing.Printing.PrinterSettings).PrinterName; ",
        "[System.Drawing.Printing.PrinterSettings]::InstalledPrinters | ForEach-Object { ",
        "  Write-Output (\"$_`t\" + ($_.Equals($def))) ",
        "}"
    );
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut printers = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (name, is_def) = trimmed
            .rsplit_once('\t')
            .map_or((trimmed, false), |(n, d)| {
                (n.trim(), d.eq_ignore_ascii_case("true"))
            });
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        printers.push(PrinterDeviceInfo {
            name: name.to_string(),
            is_default: is_def,
            is_virtual_pdf: lower.contains("pdf"),
        });
    }
    printers.sort_by_key(|p| !p.is_default);
    Some(printers)
}

#[cfg(windows)]
const WINDOWS_SPOOL_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$cfg = ConvertFrom-Json ([Console]::In.ReadToEnd())
$doc = New-Object System.Drawing.Printing.PrintDocument
$doc.PrinterSettings.PrinterName = $cfg.printer
if (-not $doc.PrinterSettings.IsValid) { throw "Printer tidak valid: $($cfg.printer)" }
$doc.PrinterSettings.Copies = [int16]([Math]::Max(1, [Math]::Min(99, [int]$cfg.copies)))
$doc.PrintController = New-Object System.Drawing.Printing.StandardPrintController
$doc.DefaultPageSettings.Margins = New-Object System.Drawing.Printing.Margins(0, 0, 0, 0)
$paperKind = switch ($cfg.paper) {
    'letter' { 'Letter' }
    'legal'  { 'Legal' }
    'f4'     { 'Folio' }
    default  { 'A4' }
}
foreach ($ps in $doc.PrinterSettings.PaperSizes) {
    if ($ps.Kind.ToString() -eq $paperKind -or $ps.PaperName -like "*$paperKind*") {
        $doc.DefaultPageSettings.PaperSize = $ps
        break
    }
}
$script:idx = 0
$files = @($cfg.files)
$doc.add_QueryPageSettings({
    param($s, $e)
    if ($script:idx -lt $files.Count) {
        $img = [System.Drawing.Image]::FromFile($files[$script:idx])
        $e.PageSettings.Landscape = ($img.Width -gt $img.Height)
        $img.Dispose()
    }
})
$doc.add_PrintPage({
    param($s, $e)
    $img = [System.Drawing.Image]::FromFile($files[$script:idx])
    try {
        $e.Graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $e.Graphics.DrawImage($img, $e.PageBounds)
    } finally {
        $img.Dispose()
    }
    $script:idx++
    $e.HasMorePages = ($script:idx -lt $files.Count)
})
$doc.Print()
"#;

#[cfg(windows)]
fn spool_windows_print_document(
    config: &PrintJobConfig,
    page_files: &[PathBuf],
) -> Result<(), PrintError> {
    let payload = serde_json::json!({
        "printer": config.printer_name,
        "copies": i32::from(config.copies.max(1)),
        "paper": config.paper_size.id(),
        "orientation": config.orientation.id(),
        "files": page_files.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
    });
    let json_str = serde_json::to_string(&payload)
        .map_err(|err| PrintError::SpoolFailed(format!("serialisasi job gagal: {err}")))?;
    let script = WINDOWS_SPOOL_SCRIPT.trim();

    use std::io::Write;
    let mut child = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|err| PrintError::SpoolFailed(format!("gagal menjalankan spooler: {err}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(json_str.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|err| PrintError::SpoolFailed(format!("gagal menunggu spooler: {err}")))?;
    if !out.status.success() {
        let err_msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(PrintError::SpoolFailed(if err_msg.is_empty() {
            format!("spooler keluar dengan kode {:?}", out.status.code())
        } else {
            err_msg
        }));
    }
    Ok(())
}

#[cfg(not(windows))]
fn list_cups_printers() -> Option<Vec<PrinterDeviceInfo>> {
    let out = Command::new("lpstat").arg("-p").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let list = text
        .lines()
        .filter_map(|l| {
            l.strip_prefix("printer ")
                .and_then(|r| r.split_whitespace().next())
        })
        .enumerate()
        .map(|(i, name)| PrinterDeviceInfo {
            name: name.to_string(),
            is_default: i == 0,
            is_virtual_pdf: name.to_ascii_lowercase().contains("pdf"),
        })
        .collect();
    Some(list)
}

#[cfg(not(windows))]
fn spool_cups_print(config: &PrintJobConfig, page_files: &[PathBuf]) -> Result<(), PrintError> {
    let mut cmd = Command::new("lp");
    cmd.args(["-d", &config.printer_name, "-n", &config.copies.to_string()]);
    for f in page_files {
        cmd.arg(f);
    }
    let out = cmd
        .output()
        .map_err(|err| PrintError::SpoolFailed(err.to_string()))?;
    if !out.status.success() {
        return Err(PrintError::SpoolFailed(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(())
}
