//! Renderer dokumen PDF pure-Rust berbasis `hayro` (Plan 21): tanpa sidecar DLL dan tanpa `unsafe`.

use std::{fs, io::ErrorKind, path::Path, sync::Arc};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::InterpreterSettings,
    hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfVersion},
    render,
    vello_cpu::color::palette::css::WHITE,
};

use crate::domain::document::{DocumentError, DocumentMetadata, Rotation};

pub const MAX_PDF_BYTES: u64 = 250 * 1024 * 1024;
const MAX_PIXEL_DIM: u16 = 4096;

pub struct LoadedPdf {
    doc: Pdf,
    pub meta: DocumentMetadata,
}

#[derive(Debug, Clone)]
pub struct RenderedPdfPage {
    pub page_index: usize,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Membuka dokumen PDF dari disk, memvalidasi ukuran & enkripsi, serta mengekstrak metadata.
pub fn open_pdf(path: &Path, password: Option<&str>) -> Result<LoadedPdf, DocumentError> {
    if !path.is_file() {
        return Err(DocumentError::NotFound(path.display().to_string()));
    }
    let fs_meta = fs::metadata(path).map_err(|e| map_io_error(path, &e))?;
    if fs_meta.len() > MAX_PDF_BYTES {
        return Err(DocumentError::CorruptFile(format!(
            "ukuran berkas PDF melebihi batas 250 MB ({} byte)",
            fs_meta.len()
        )));
    }
    let bytes = fs::read(path).map_err(|e| map_io_error(path, &e))?;
    parse_pdf_bytes(path, bytes, fs_meta.len(), password)
}

fn parse_pdf_bytes(
    path: &Path,
    bytes: Vec<u8>,
    file_size_bytes: u64,
    password: Option<&str>,
) -> Result<LoadedPdf, DocumentError> {
    let pw = password.unwrap_or("");
    let is_encrypted_attempt = password.is_some_and(|p| !p.is_empty());
    let doc = match Pdf::new_with_password(Arc::new(bytes), pw) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => {
            return Err(if is_encrypted_attempt {
                DocumentError::InvalidPassword(path.display().to_string())
            } else {
                DocumentError::PasswordRequired(path.display().to_string())
            });
        }
        Err(LoadPdfError::Decryption(err)) => {
            return Err(DocumentError::CorruptFile(err.to_string()));
        }
        Err(LoadPdfError::Invalid) => {
            return Err(DocumentError::CorruptFile(
                "struktur PDF tidak valid atau rusak".into(),
            ));
        }
    };

    let page_count = doc.pages().len();
    if page_count == 0 {
        return Err(DocumentError::CorruptFile(
            "dokumen PDF tidak memiliki halaman".into(),
        ));
    }

    let raw_meta = doc.metadata();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Dokumen.pdf")
        .to_string();
    let meta = DocumentMetadata {
        file_name,
        title: decode_pdf_text(raw_meta.title.as_deref()),
        author: decode_pdf_text(raw_meta.author.as_deref()),
        subject: decode_pdf_text(raw_meta.subject.as_deref()),
        page_count,
        pdf_version: format_pdf_version(doc.version()),
        file_size_bytes,
        is_encrypted: is_encrypted_attempt,
    };

    Ok(LoadedPdf { doc, meta })
}

/// Mengambil dimensi poin `(width_pt, height_pt)` seluruh halaman dokumen tanpa rasterisasi.
#[must_use]
pub fn all_page_points(pdf: &LoadedPdf) -> Vec<(f64, f64)> {
    pdf.doc
        .pages()
        .iter()
        .map(|p| {
            let (w, h) = p.render_dimensions();
            (f64::from(w.max(1.0)), f64::from(h.max(1.0)))
        })
        .collect()
}

/// Mengambil referensi internal `Pdf` untuk pemakaian cache lintas halaman di worker.
pub(crate) fn inner_pdf(pdf: &LoadedPdf) -> &Pdf {
    &pdf.doc
}

/// Merender satu halaman PDF (`0`-indexed) ke buffer RGBA8 dengan skala dan rotasi tervalidasi.
#[cfg(test)]
pub fn render_pdf_page(
    pdf: &LoadedPdf,
    page_index: usize,
    scale: f32,
    rotation: Rotation,
) -> Result<RenderedPdfPage, DocumentError> {
    let cache = RenderCache::new();
    render_pdf_page_with_cache(&pdf.doc, &cache, page_index, scale, rotation)
}

/// Merender satu halaman menggunakan `RenderCache` persisten agar glyph dan gambar tidak diulang.
pub(crate) fn render_pdf_page_with_cache<'a>(
    doc: &'a Pdf,
    cache: &RenderCache<'a>,
    page_index: usize,
    scale: f32,
    rotation: Rotation,
) -> Result<RenderedPdfPage, DocumentError> {
    let page = doc.pages().get(page_index).ok_or_else(|| {
        DocumentError::RenderFailed(format!("halaman {} di luar batas", page_index + 1))
    })?;
    let (pt_w, pt_h) = page.render_dimensions();
    let safe_scale = clamp_render_scale(f64::from(pt_w), f64::from(pt_h), f64::from(scale));

    let pixmap = render(
        page,
        cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: safe_scale,
            y_scale: safe_scale,
            bg_color: WHITE,
        },
    );

    let pw = u32::from(pixmap.width());
    let ph = u32::from(pixmap.height());
    if pw == 0 || ph == 0 {
        return Err(DocumentError::RenderFailed(
            "dimensi halaman hasil render bernilai nol".into(),
        ));
    }
    let raw = pixmap.data_as_u8_slice().to_vec();
    let (width, height, rgba) = rotate_rgba(raw, pw, ph, rotation);

    Ok(RenderedPdfPage {
        page_index,
        width,
        height,
        rgba,
    })
}

fn clamp_render_scale(pt_w: f64, pt_h: f64, requested: f64) -> f32 {
    let max_dim = f64::from(MAX_PIXEL_DIM);
    let max_w = max_dim / pt_w.max(1.0);
    let max_h = max_dim / pt_h.max(1.0);
    requested.clamp(0.25, 6.0).min(max_w).min(max_h) as f32
}

fn rotate_rgba(src: Vec<u8>, w: u32, h: u32, rot: Rotation) -> (u32, u32, Vec<u8>) {
    if rot == Rotation::Deg0 {
        return (w, h, src);
    }
    let (uw, uh) = (w as usize, h as usize);
    let mut dst = vec![0u8; src.len()];
    for y in 0..uh {
        for x in 0..uw {
            let (nx, ny, dw) = match rot {
                Rotation::Deg0 => (x, y, uw),
                Rotation::Deg90 => (uh - 1 - y, x, uh),
                Rotation::Deg180 => (uw - 1 - x, uh - 1 - y, uw),
                Rotation::Deg270 => (y, uw - 1 - x, uh),
            };
            let si = (y * uw + x) * 4;
            let di = (ny * dw + nx) * 4;
            if si + 4 <= src.len() && di + 4 <= dst.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
    match rot {
        Rotation::Deg90 | Rotation::Deg270 => (h, w, dst),
        Rotation::Deg0 | Rotation::Deg180 => (w, h, dst),
    }
}

fn decode_pdf_text(raw: Option<&[u8]>) -> String {
    let Some(bytes) = raw else {
        return String::new();
    };
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return String::from_utf16_lossy(&units).trim().to_string();
    }
    String::from_utf8_lossy(bytes).trim().to_string()
}

fn format_pdf_version(v: PdfVersion) -> String {
    match v {
        PdfVersion::Pdf10 => "1.0",
        PdfVersion::Pdf11 => "1.1",
        PdfVersion::Pdf12 => "1.2",
        PdfVersion::Pdf13 => "1.3",
        PdfVersion::Pdf14 => "1.4",
        PdfVersion::Pdf15 => "1.5",
        PdfVersion::Pdf16 => "1.6",
        PdfVersion::Pdf17 => "1.7",
        PdfVersion::Pdf20 => "2.0",
    }
    .into()
}

fn map_io_error(path: &Path, err: &std::io::Error) -> DocumentError {
    match err.kind() {
        ErrorKind::NotFound => DocumentError::NotFound(path.display().to_string()),
        ErrorKind::PermissionDenied => DocumentError::PermissionDenied(path.display().to_string()),
        _ => DocumentError::CorruptFile(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_one_page_pdf() -> Vec<u8> {
        let objs = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>\nendobj\n",
            "4 0 obj\n<< /Length 28 >>\nstream\n0.2 0.3 0.9 rg 10 10 100 50 re f\nendstream\nendobj\n",
        ];
        let mut out = Vec::from(b"%PDF-1.4\n".as_slice());
        let mut offsets = vec![0usize];
        for o in objs {
            offsets.push(out.len());
            out.extend_from_slice(o.as_bytes());
        }
        let xref_pos = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets.iter().skip(1) {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn opens_renders_valid_pdf_and_rejects_corrupt_or_missing() {
        let missing = open_pdf(Path::new("tidak_ada_12345.pdf"), None);
        assert!(matches!(missing, Err(DocumentError::NotFound(_))));

        let bad = parse_pdf_bytes(Path::new("rusak.pdf"), b"bukan-pdf".to_vec(), 9, None);
        assert!(matches!(bad, Err(DocumentError::CorruptFile(_))));

        let bytes = minimal_one_page_pdf();
        let len = bytes.len() as u64;
        let doc = parse_pdf_bytes(Path::new("uji.pdf"), bytes, len, None).unwrap();
        assert_eq!(doc.meta.page_count, 1);
        assert_eq!(doc.meta.pdf_version, "1.4");

        let rendered = render_pdf_page(&doc, 0, 1.0, Rotation::Deg0).unwrap();
        assert_eq!(rendered.width, 200);
        assert_eq!(rendered.height, 100);
        assert_eq!(rendered.rgba.len(), 200 * 100 * 4);

        let rot90 = render_pdf_page(&doc, 0, 1.0, Rotation::Deg90).unwrap();
        assert_eq!(rot90.width, 100);
        assert_eq!(rot90.height, 200);
    }
}
