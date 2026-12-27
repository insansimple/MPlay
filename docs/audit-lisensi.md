# Audit Kepatuhan Lisensi MPlay (`v1.0.0`)

- **Tanggal Audit:** 24 Desember 2026
- **Lisensi Proyek Utama:** `GPL-3.0-only` ([Cargo.toml](../Cargo.toml), [LICENSE](../LICENSE))
- **Sumber Verifikasi Dependensi:** `cargo metadata --format-version=1` (`719` package pihak ketiga, nol package tanpa metadata lisensi) dan pemeriksaan binary runtime lokal di `vendor/`.

---

## 1. Ringkasan Kepatuhan

Seluruh komponen MPlay (kode Rust, library UI Slint, ikon Lucide, renderer PDF, font, serta sidecar runtime FFmpeg, libmpv, dan Whisper) kompatibel dengan distribusi sumber terbuka **GNU GPL v3 (`GPL-3.0-only`)**:

1. Tidak ada komponen `--enable-nonfree` atau berlisensi proprietary/inkompatibel GPLv3 yang ditautkan ke dalam `media_player.exe`.
2. Seluruh pemberitahuan hak cipta dan teks lisensi pihak ketiga disertakan di [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md) dan disalin otomatis oleh skrip packaging Windows x64 ke paket distribusi.
3. Model AI Whisper (`ggml-*.bin`) **tidak** dibundel di installer; pengguna mengunduhnya secara terpisah on-demand via Model Manager (sesuai mitigasi ukuran installer PRD §12).

---

## 2. Matriks Audit Komponen Utama & Sidecar Runtime

| Komponen | Versi / Sumber Terverifikasi | Lisensi | Cara Penggunaan | Status Kepatuhan (`GPL-3.0-only`) |
| --- | --- | --- | --- | --- |
| **MPlay (aplikasi inti)** | `0.1.0` / rilis `v1.0.0` | `GPL-3.0-only` | Kode sumber Rust & UI Slint di repositori ini | Utama (`LICENSE` wajib disertakan) |
| **Slint (`slint`, `slint-build`, `i-slint-*`)** | `1.19.1` (`14` crate) | `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0` | Dipilih jalur **GPL-3.0-only** sesuai [keputusan-awal.md](keputusan-awal.md) | **Patuh** (seluruh sumber MPlay berlisensi GPLv3) |
| **Lucide Slint (`lucide-slint`)** | `1.95.0` | `(MIT OR Apache-2.0) AND ISC` | Kompilasi aset ikon SVG via `@lucide` (`build.rs`) | **Patuh** (kompatibel GPLv3, atribusi tercantum) |
| **IBM Plex Sans & Mono** | `IBMPlexSans-*`, `IBMPlexMono-*` (IBM Corp., 2017) | `OFL-1.1` (SIL Open Font License 1.1) | Dibundel di `ui/assets/fonts/` beserta `OFL-IBMPlexSans.txt` & `OFL-IBMPlexMono.txt` | **Patuh** (kompatibel dibundel bersama perangkat lunak GPLv3; teks OFL wajib ikut paket) |
| **hayro (`hayro` + `hayro-*`, `vello_cpu`)** | `0.10.0` | `Apache-2.0 OR MIT` | Pure-Rust PDF rasterizer (`#![forbid(unsafe_code)]`), statis | **Patuh** (Apache-2.0 & MIT kompatibel penuh dengan GPLv3) |
| **Decoder Gambar (`image`, `jxl-oxide`, `kamadak-exif`)** | `0.25.10`, `0.12.6`, `0.6.2` | `MIT OR Apache-2.0`, `BSD-2-Clause` | Pure-Rust decoder JPEG/PNG/WebP/GIF/BMP/TIFF/ICO/HDR/EXR/AVIF/JXL & EXIF | **Patuh** |
| **SQLite (`rusqlite` + `bundled`)** | `0.44.0` | `MIT` (+ SQLite Public Domain) | Penyimpanan lokal embedded terkompilasi dalam binary | **Patuh** |
| **`libmpv` (`libmpv2` `7.0.1` + `libmpv2-sys` `4.0.1` + `libmpv-2.dll`)** | `shinchiro/mpv-winbuild-cmake` | Crate `LGPL-2.1`; build DLL mpv/FFmpeg upstream `GPLv2+` / `LGPL` | Delay-loaded sidecar DLL (`/DELAYLOAD:libmpv-2.dll`), diunduh/konfigurasi runtime | **Patuh** (redistribusi di bawah GPLv3 wajib menyediakan korespondensi/link sumber upstream saat dibundel) |
| **FFmpeg & FFprobe** | `9.1-essentials_build-www.gyan.dev` | Flag build terverifikasi: `--enable-gpl --enable-version3` (tanpa `--enable-nonfree`) | Eksekusi sidecar CLI proses terpisah (`Command::args`) | **Patuh** (`GPLv3` murni, nol komponen `nonfree`) |
| **`whisper.cpp` / `whisper-cli.exe`** | `vendor/whisper/Release/` (`whisper-cli.exe`, `whisper.dll`, `ggml*.dll`, `SDL2.dll`) | `whisper.cpp` & `ggml`: `MIT`; `SDL2`: `Zlib` | Eksekusi sidecar CLI lokal & unduhan model GGML on-demand | **Patuh** (`MIT` & `Zlib` kompatibel GPLv3) |
| **Integrasi Windows Desktop (`souvlaki`, `tray-icon`, `keepawake`, `winsafe`, `windows-registry`, `tauri-winrt-notification`)** | `0.9.3`, `0.29.0`, `0.6.1`, `0.0.29`, `0.101.0`, `0.9.0` | `MIT` / `MIT OR Apache-2.0` | SMTC & media keys, System Tray, penahan sleep video, Taskbar Progress (`ITaskbarList3`), akses registry HKCU aman, & notifikasi Toast | **Patuh** (seluruh crate permisif dan aman tanpa `unsafe` di kode `media_player`) |

---

## 3. Ringkasan Audit Seluruh 719 Crate Rust (`cargo metadata`)

Hasil pengelompokan lisensi dari seluruh 719 package dependensi (di luar `media_player`):

| Kategori Ekspresi Lisensi | Jumlah Package | Catatan Kepatuhan terhadap `GPL-3.0-only` |
| --- | --- | --- |
| Permisif (`MIT`, `Apache-2.0`, `MIT OR Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `BSL-1.0`, `Zlib`, `0BSD`, `Unlicense`, `CC0-1.0`, `Unicode-3.0`, `NCSA`) | `700` | Kompatibel langsung dengan `GPL-3.0-only` |
| Dual-lisensi dengan Slint (`GPL-3.0-only OR LicenseRef-Slint-...`) | `14` | Memakai opsi `GPL-3.0-only` |
| Copyleft lemah / file-level (`LGPL-2.1`, `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, `MPL-2.0`) | `5` | `libmpv2`, `libmpv2-sys` (`LGPL-2.1`), `r-efi` (opsi `MIT/Apache-2.0`), `option-ext` (`MPL-2.0`) — semuanya kompatibel GPLv3 |
| Lisensi kosong / tidak dikenal / proprietary | `0` | Nihil |

Daftar lengkap seluruh 719 crate dan lisensinya terdokumentasi di [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).

---

## 4. Kewajiban Distribusi Rilis Publik

Sebelum mendistribusikan installer/arsip biner Windows (`MPlay-v1.0.0`):
1. Sertakan berkas `LICENSE` (`GPL-3.0-only`), `THIRD_PARTY_LICENSES.md`, `OFL-IBMPlexSans.txt`, dan `OFL-IBMPlexMono.txt` di folder aplikasi terinstal.
2. Cantumkan tautan ke repositori kode sumber MPlay dan tautan sumber upstream `FFmpeg` (`gyan.dev` / `ffmpeg.org`), `mpv` (`shinchiro/mpv-winbuild-cmake`), serta `whisper.cpp` apabila arsip biner mendistribusikan sidecar tersebut.
3. Jangan menyertakan model Whisper (`*.bin` / `*.gguf`) di dalam paket installer untuk menjaga ukuran distribusi tetap ringkas.
