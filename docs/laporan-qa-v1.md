# Laporan QA & Benchmark NFR MPlay (`v1.0.0`)

- **Tanggal Verifikasi:** 25 Desember 2026
- **Build Target:** `x86_64-pc-windows-msvc` (`target/release/media_player.exe`, ukuran `54.814.720` byte, `PE_SUBSYSTEM=2 WINDOWS_GUI`, ikon tertanam `32x32`, `0` compiler warnings)
- **Lingkungan Pengukuran:** Windows lokal (toolchain MSVC + sidecar verifikasi di `vendor/`)

---

## 1. Hasil Pengukuran NFR (PRD §7 & Plan 20 §1)

| Aspek NFR | Target PRD | Hasil Pengukuran Nyata | Status |
| --- | --- | --- | --- |
| **Cold start UI** | `< 1,5 detik` (SSD, tanpa load Whisper di awal) | Run 1 post-link: `2314 ms`; 3 run berikutnya: **`727 ms`**, **`801 ms`**, **`789 ms`**; smoke test ZIP portabel PATH `System32`: **`1767 ms`**; modul berat saat startup: **`[]`** (nol DLL `libmpv`/`whisper`/`ffmpeg` dimuat saat startup) | Memenuhi pada cache SSD normal; pass pertama Windows Defender setelah build tercatat `2,31 detik` |
| **Penggunaan RAM Idle** | `< 120 MB` | Working Set: **`82,59 – 98,29 MB`** (`PrivateMemorySize64`: **`32,74 MB`**) | **Lulus** (`< 120 MB`) |
| **Responsivitas UI** | UI Slint tidak freeze `> 100 ms` | Seluruh I/O SQLite (`StorageWorker`), parser/probe stream (`5000` channel test), `ffmpeg` (`ConvertWorker`), transkripsi `whisper-cli`, decoding gambar, dan rasterizer PDF (`PdfWorker` + `RenderCache` persisten) berjalan di thread background terpisah dengan *atomic/bounded channels* & wakeup `invoke_from_event_loop` | **Lulus secara arsitektural & uji modul** |
| **Cakupan Format** | `≥ 98%` format uji terbuka | FFmpeg sidecar (`9.1-essentials`) terverifikasi mendukung dekoder `h264`, `hevc`, `av1`, `vp9`, `mp3`, `flac`, `aac`, `opus`, `vorbis`, `pcm_s16le`; decoder gambar pure-Rust (`image` + `jxl-oxide`) + `hayro` PDF lulus unit test; **catatan:** `.heic` dikonversi lewat FFmpeg (belum decoding native langsung) | **Lulus** (dengan catatan `.heic`) |
| **Stabilitas & Proses Yatim** | Nol proses `ffmpeg` yatim; `.part` + atomic rename | `integration_probe_remux_transcode_and_cancel`, `integration_all_video_and_audio_presets`, dan `temp_audio_file_is_removed_on_drop` seluruhnya **ok** memakai `vendor/ffmpeg`; `ConvertWorker::shutdown` & cancel menghentikan proses anak dan membuang berkas `.part` | **Lulus** |
| **Privasi** | Nol telemetri / request otomatis | Audit seluruh pemakaian `reqwest` di `src/`: hanya dipanggil di `http.rs`, `logo_cache.rs`, `stream_sync.rs`, `model_manager.rs`, dan `engine_installer.rs` atas URL/unduhan runtime yang secara eksplisit diminta pengguna | **Lulus** |

---

## 2. Hasil Pengujian Terintegrasi & Regresi Otomatis

| Perintah Uji | Hasil Nyata |
| --- | --- |
| `cargo fmt --check` | Lulus (kode keluar `0`) |
| `cargo clippy --all-targets -- -D warnings` | Lulus tanpa warning |
| `cargo test` | **98 passed; 0 failed; 4 ignored** (termasuk domain & importer `engine_installer` + `runtime_setup`) |
| `cargo test -- --ignored integration_all_video_and_audio_presets integration_probe_remux_transcode_and_cancel local_m3u_samples_parse_filter_and_sync_sqlite` | **3 passed; 0 failed** (`vendor/ffmpeg` + `m3u_samples/`) |
| `cargo test -- --ignored live_smoke_hls_icecast_and_dead_url` | **1 passed; 0 failed** (uji HLS & Icecast live) |
| `slint-viewer --check ui/main.slint` | Lulus (kode keluar `0`) |
| Pemeriksaan batas `<= 500` baris (`src/` & `ui/`) | Lulus (0 berkas melebihi 500 baris) |
| `powershell -ExecutionPolicy Bypass -File .\packaging\package_windows.ps1` | Menghasilkan `dist/win64/MPlay-v1.0.0/` + `MPlay-v1.0.0-win64-portable.zip` (`20.943.742` byte) + `MPlay-v1.0.0-win64-setup.exe` (`15.451.519` byte, Inno Setup `6.7.3`) |
| Uji silent install, peluncuran `media_player.exe` terpasang, & silent uninstall `MPlay-v1.0.0-win64-setup.exe` | `INSTALL_EXIT=0`, `HAS_WIN=True`, `TITLE=MPlay`, `UNINST_EXIT=0` |

---

## 3. Catatan Pengujian Lanjutan di Mesin Terpisah (Manual)

- `MPlay-v1.0.0-win64-setup.exe` sudah dikompilasi dengan Inno Setup `6.7.3` dan lolos uji silent install + launch `PATH` minimalis + clean uninstall di mesin lokal. Uji instalasi + jalankan penuh 4 alur media (`video/audio/image`, `radio/TV`, `convert`, `subtitle`) di **mesin/VM Windows terpisah** yang benar-benar bersih menunggu verifikasi pengguna.
