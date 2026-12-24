# Keputusan Awal Proyek (`media_player`)

Dokumen ini merekam keputusan final atas 5 pertanyaan terbuka pada [PRD.md §13](../PRD.md) serta hasil pengecekan awal toolchain pengembangan lokal.

- **Tanggal Keputusan:** 23 Desember 2026
- **Status:** Disetujui pengguna

---

## 1. Keputusan Arsitektur & Produk

| No | Topik | Keputusan Final | Konsekuensi Teknis |
| --- | --- | --- | --- |
| 1 | **Model lisensi produk** | Open-source **GPLv3** | Selaras dengan lisensi GPLv3 gratis dari Slint (`GPL-3.0-only`) dan memungkinkan penggunaan build GPL `ffmpeg` / `libmpv` tanpa kewajiban komersial tertutup. Seluruh distribusi kode sumber dan pemberitahuan lisensi wajib dipenuhi saat rilis (Plan 20). |
| 2 | **Strategi GPU Auto Subtitle v1** | **CPU + Vulkan** | Mendukung akselerasi GPU lintas vendor (NVIDIA, AMD, Intel) dengan build yang lebih ringan dibanding CUDA. Fallback otomatis ke CPU wajib tetap tersedia bila Vulkan gagal diinisialisasi. |
| 3 | **Bahasa antarmuka awal** | **Bahasa Indonesia** dulu, struktur siap i18n (`@tr()`) | Seluruh string UI ditulis dalam Bahasa Indonesia dengan kata kerja jelas dan dibungkus `@tr()` agar penambahan bahasa Inggris di rilis berikutnya tidak memerlukan refactor view. |
| 4 | **Cakupan format gambar v1.0** | Format modern + RAW dasar + format profesional (**PSD, EXR, HDR**) | Selain JPEG/PNG/WebP/GIF/BMP/TIFF/ICO/AVIF/HEIC/HEIF/JXL/SVG dan RAW dasar (CR2/NEF/ARW/DNG), Plan 05 (`media_kind.rs`), Plan 09 (`image_decoder.rs`), dan Plan 20 (dataset uji) wajib mencakup **PSD, EXR, dan HDR**. |
| 5 | **Distribusi sidecar `ffmpeg`/`ffprobe` & `libmpv` DLL** | **Unduh otomatis saat pertama kali dibuka** | Ukuran installer jauh lebih kecil. Aplikasi harus menyediakan alur pengunduhan awal yang jelas (verifikasi checksum, file `.part` + atomic rename, opsi import manual/path lokal di Settings, dan pesan gagal yang bisa diulang). |

---

## 2. Snapshot Toolchain Lokal (Windows x64)

Hasil pemeriksaan pada 23 Desember 2026:

| Perangkat | Status | Versi / Catatan |
| --- | --- | --- |
| `rustc` | Tersedia | `1.99.0` (`stable-x86_64-pc-windows-msvc`) |
| `cargo` | Tersedia | `1.99.0` |
| Visual Studio Community 2022 | Tersedia | `17.14.37710.0` |
| `cmake` | Tersedia | `4.4.1` (WinLibs MinGW winget) |
| `git` | Tersedia | `2.55.0.windows.2` |
| `slint-viewer` | Belum terpasang | Diperlukan mulai Plan 02 untuk `--check` dan `--screenshot` (dapat dipasang via `cargo install slint-viewer`). |
| `clang` / `llvm-config` | Belum terpasang | Diperlukan untuk bindgen/build C/C++ tertentu pada Plan 03 (`libmpv2`) dan Plan 17 (`whisper-rs`). |
| `ffmpeg` / `ffprobe` | Belum terpasang | Diperlukan untuk pengujian integrasi sidecar di Plan 14 & Plan 17 (lihat [vendor/README.md](../vendor/README.md)). |
| `vcpkg` | Belum terpasang | Opsional untuk dependensi native Windows jika tidak memakai binary pra-kompilasi di `vendor/`. |

---

## 3. Versi Dependensi Awal Terverifikasi

- `slint = "1.19.1"` (GPL-3.0-only OR Royalty-Free OR Commercial)
- `slint-build = "1.19.1"` (membutuhkan `rustc >= 1.95`)
- `lucide-slint = "1.95.0"` (`(MIT OR Apache-2.0) AND ISC`)
- `thiserror = "2.0.23"`
- `anyhow = "1.0.105"`
- `tracing = "0.1.45"`
- `tracing-subscriber = "0.3.24"`
- `hayro = "0.10.0"` (`Apache-2.0 OR MIT`, pure-Rust PDF renderer tanpa sidecar biner; kompatibel GPLv3)
