//! Penulis PDF multi-halaman pure-Rust berbasis kompresi JPEG `DCTDecode` (`image` crate)
//! tanpa `unsafe` untuk aksi `Simpan ke PDF...` dari Gambar dan Markdown/Teks (Plan 30).

use std::{fs::File, io::Write, path::Path};

use image::{ColorType, codecs::jpeg::JpegEncoder};

use crate::domain::print::PrintError;

use super::RenderedPrintPage;

const PDF_JPEG_QUALITY: u8 = 92;

/// Mengekspor daftar halaman cetak raster ke berkas `.pdf` standar (PDF 1.4).
pub fn export_pages_to_pdf(dest: &Path, pages: &[RenderedPrintPage]) -> Result<(), PrintError> {
    if pages.is_empty() {
        return Err(PrintError::ExportPdfFailed(
            "tidak ada halaman untuk disimpan".into(),
        ));
    }

    let mut body = Vec::from(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".as_slice());
    let mut offsets: Vec<usize> = vec![0]; // obj 0 dummy

    // Obj 1: Catalog, Obj 2: Pages
    offsets.push(0);
    offsets.push(0);
    let mut next_obj = 3usize;
    let mut page_obj_ids = Vec::with_capacity(pages.len());

    let mut page_chunks: Vec<(usize, Vec<u8>)> = Vec::with_capacity(pages.len() * 3);
    for page in pages {
        let jpeg = encode_rgba_on_white_as_jpeg(&page.rgba, page.width, page.height)?;
        let img_id = next_obj;
        let content_id = next_obj + 1;
        let page_id = next_obj + 2;
        next_obj += 3;
        page_obj_ids.push(page_id);

        let w_pt = page.paper_w_pt.max(72.0);
        let h_pt = page.paper_h_pt.max(72.0);
        let img_hdr = format!(
            "{img_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            page.width,
            page.height,
            jpeg.len()
        );
        let mut img_obj = img_hdr.into_bytes();
        img_obj.extend_from_slice(&jpeg);
        img_obj.extend_from_slice(b"\nendstream\nendobj\n");
        page_chunks.push((img_id, img_obj));

        let stream_ops = format!("q {w_pt:.2} 0 0 {h_pt:.2} 0 0 cm /Im0 Do Q\n");
        let content_obj = format!(
            "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream_ops}endstream\nendobj\n",
            stream_ops.len()
        )
        .into_bytes();
        page_chunks.push((content_id, content_obj));

        let page_obj = format!(
            "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_pt:.2} {h_pt:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
        )
        .into_bytes();
        page_chunks.push((page_id, page_obj));
    }

    offsets[1] = body.len();
    body.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    let kids: Vec<String> = page_obj_ids.iter().map(|id| format!("{id} 0 R")).collect();
    offsets[2] = body.len();
    body.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids.join(" "),
            page_obj_ids.len()
        )
        .as_bytes(),
    );

    offsets.resize(next_obj, 0);
    for (id, bytes) in page_chunks {
        offsets[id] = body.len();
        body.extend_from_slice(&bytes);
    }

    let xref_pos = body.len();
    body.extend_from_slice(format!("xref\n0 {next_obj}\n0000000000 65535 f \n").as_bytes());
    for off in offsets.iter().skip(1) {
        body.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    body.extend_from_slice(
        format!("trailer\n<< /Size {next_obj} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n")
            .as_bytes(),
    );

    let mut file = File::create(dest)
        .map_err(|err| PrintError::ExportPdfFailed(format!("gagal membuat berkas: {err}")))?;
    file.write_all(&body)
        .map_err(|err| PrintError::ExportPdfFailed(format!("gagal menulis PDF: {err}")))?;
    Ok(())
}

fn encode_rgba_on_white_as_jpeg(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, PrintError> {
    let pixel_count = (w as usize).saturating_mul(h as usize);
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for px in rgba.as_chunks::<4>().0.iter().take(pixel_count) {
        let a = u16::from(px[3]);
        let inv = 255 - a;
        let r = ((u16::from(px[0]) * a + 255 * inv) / 255) as u8;
        let g = ((u16::from(px[1]) * a + 255 * inv) / 255) as u8;
        let b = ((u16::from(px[2]) * a + 255 * inv) / 255) as u8;
        rgb.push(r);
        rgb.push(g);
        rgb.push(b);
    }
    rgb.resize(pixel_count * 3, 255);

    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, PDF_JPEG_QUALITY);
    enc.encode(&rgb, w, h, ColorType::Rgb8.into())
        .map_err(|err| PrintError::ExportPdfFailed(format!("encode gambar gagal: {err}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::pdf_renderer;

    #[test]
    fn writes_multipage_pdf_readable_by_pdf_renderer() {
        let tmp = std::env::temp_dir().join("mplay_test_export_print.pdf");
        let pages = vec![
            RenderedPrintPage {
                real_page_number: 1,
                width: 120,
                height: 160,
                rgba: vec![200u8; 120 * 160 * 4],
                paper_w_pt: 595.28,
                paper_h_pt: 841.89,
            },
            RenderedPrintPage {
                real_page_number: 2,
                width: 120,
                height: 160,
                rgba: vec![120u8; 120 * 160 * 4],
                paper_w_pt: 595.28,
                paper_h_pt: 841.89,
            },
        ];
        export_pages_to_pdf(&tmp, &pages).unwrap();
        let opened = pdf_renderer::open_pdf(&tmp, None).unwrap();
        assert_eq!(opened.meta.page_count, 2);
        let _ = std::fs::remove_file(&tmp);
    }
}
