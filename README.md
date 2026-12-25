# MPlay — All-in-One Desktop Media Suite

Aplikasi pemutar media serbaguna untuk desktop berbasis **Rust** dan **Slint (`1.19.x`)** berlisensi sumber terbuka **GPL-3.0-only**.

## Fitur Utama (`v1.0.0`)

- **Pemutar Video & Audio**: `libmpv2` dengan akselerasi perangkat keras otomatis (`hwdec`), OSD auto-hide, antrian putar persisten, cover art, dan equalizer grafis 10-band.
- **Penampil Gambar**: mendukung JPG, PNG, WebP, GIF, BMP, TIFF, ICO, AVIF, JXL, SVG, EXR, dan HDR lengkap dengan filmstrip, zoom/pan, rotasi, flip, slideshow, dan panel EXIF.
- **Penampil PDF (`PDF`)**: rendering pure-Rust (`hayro`), mode satu halaman & mode **Gulir**, navigasi halaman kiri yang dapat disembunyikan, `Ctrl + Scroll` zoom, rotasi, info dokumen, dan buka PDF bersandi.
- **Radio & TV + EPG**: impor berkas/URL M3U/M3U8 & XMLTV, kelola ribuan saluran, uji status saluran massal (`Aktif` / `Gagal` / `Offline` / `Belum dicek`), favorit, dan jadwal EPG.
- **Konverter Media**: antrian batch video/audio/gambar menggunakan `ffmpeg`/`ffprobe` dengan penulisan `.part` + *atomic rename*.
- **Subtitle Studio**: transkripsi ucapan-ke-teks lokal berbasis `whisper.cpp` (offline tanpa API cloud) dengan preview independen, waveform audio nyata, timeline interaktif, dan ekspor `.srt`/`.vtt`/`.ass`/`.txt`.
- **Pustaka & Pengaturan**: riwayat lintas media (resume playback & halaman terakhir PDF), tema Terang/Gelap/Sistem, dan diagnostik runtime.

---

## Persyaratan & Komponen Runtime

Binary inti `MPlay` (`media_player.exe`) dapat langsung dijalankan untuk fitur antarmuka, Gambar, PDF, Pustaka, dan Pengaturan. Untuk fitur berikut, pastikan komponen runtime tersedia (letakkan di folder `vendor/` saat pengembangan atau atur path-nya di tab **Pengaturan**):

1. **Pemutaran Video/Audio & Preview Subtitle**: `libmpv-2.dll` (delay-loaded).
2. **Konversi Media & Ekstraksi Audio**: `ffmpeg.exe` dan `ffprobe.exe` (build `--enable-gpl --enable-version3` kompatibel GPLv3).
3. **Transkripsi Auto Subtitle**: `whisper-cli.exe` beserta DLL runtime (`vendor/whisper/Release/`) dan berkas model GGML yang dapat diunduh langsung melalui **Kelola Model** di tab **Subtitle Studio**.

---

## Pintasan Keyboard Utama

| Konteks | Pintasan | Aksi |
| --- | --- | --- |
| Global | `Ctrl + O` | Buka berkas media |
| Global | `Ctrl + B` | Ciutkan / perluas menu samping |
| Pemutar | `Spasi` / `M` / `F` | Putar-Jeda / Bisu / Layar penuh |
| Pemutar | `Kiri / Kanan`, `Atas / Bawah`, `[ / ]` | Seek 10 detik, volume ±5%, kecepatan ±0.25x |
| Pemutar | `S` | Ambil screenshot frame video |
| Gambar | `Kiri / Kanan` | Gambar sebelumnya / berikutnya |
| PDF | `Kiri/Atas/PgUp`, `Kanan/Bawah/PgDn/Spasi` | Pindah halaman |
| PDF | `+ / -`, `Ctrl + Scroll`, `Ctrl + 0`, `Ctrl + G` | Zoom in/out, pas lebar, lompat ke halaman |
| Subtitle Studio | `Spasi`, `Kiri / Kanan`, `Ctrl + S`, `Ctrl + Z / Shift+Z` | Putar-jeda preview, seek 2 detik, simpan, Undo/Redo |

---

## Build dari Source & Packaging (Windows x64)

Prasyarat: **Rust >= 1.95** (`stable-x86_64-pc-windows-msvc`), **Visual Studio Build Tools 2022**, dan `vendor/mpv/` (lihat [vendor/README.md](vendor/README.md)).

```powershell
# Verifikasi & test lengkap
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

# Build rilis
cargo build --release

# Staging & paket portabel Windows x64 (opsional: tambah -IncludeSidecars / installer Inno Setup)
.\packaging\package_windows.ps1
```

---

## Roadmap Pasca-v1 (`v1.x`)

Selaras dengan [PRD.md §3.3](PRD.md) dan [plans/20.plan20-qa_performa_audit_lisensi_dan_packaging.md](plans/20.plan20-qa_performa_audit_lisensi_dan_packaging.md):
- Perekaman siaran TV/Radio (*live recording*) & *timeshift* (`FR-STR-08`).
- Terjemahan subtitle antar-bahasa berbasis model AI lokal.
- Benchmark otomatis deteksi encoder perangkat keras (`NVENC` / `AMF` / `QSV`).
- *Watch-folder* otomatis untuk konversi & transkripsi subtitle, serta batch auto-subtitle (`FR-SUB-09`).
- Engine inferensi alternatif (`ort` / `candle`, `FR-SUB-10`).
- Chapter video, Picture-in-Picture (PiP), tone-mapping HDR-ke-SDR (`FR-VID-09`), gapless/ReplayGain/lirik `.lrc`/audio visualizer (`FR-AUD-05`).
- Asosiasi berkas penuh Windows, *code signing* installer, serta paket distribusi Linux & macOS.

---

## Lisensi & Atribusi

MPlay dilisensikan di bawah **GNU General Public License v3.0 only** ([LICENSE](LICENSE)). Audit lisensi dan daftar lengkap dependensi tersedia di [docs/audit-lisensi.md](docs/audit-lisensi.md) dan [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
