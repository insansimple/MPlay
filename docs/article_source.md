# MPlay: Rancangan dan Evaluasi Aplikasi Suite Multimedia Desktop Terpadu Berbasis Rust dan Slint dengan Arsitektur Multi-Worker Non-Blocking

- **Versi Acuan:** `v1.1.0` (`media_player`)
- **Repositori:** [https://github.com/insansimple/MPlay](https://github.com/insansimple/MPlay)
- **Lisensi:** GNU General Public License v3.0 only (`GPL-3.0-only`)
- **Tujuan Dokumen:** Sumber fakta teknis terverifikasi, arsitektur sistem, hasil pengukuran empiris, tangkapan layar aplikasi, serta bahan penyusunan artikel ilmiah / jurnal teknik informatika & rekayasa perangkat lunak.

---

## 1. Ringkasan Eksekutif & Konteks Permasalahan

Kebutuhan pengolahan media pada komputer desktop modern umumnya tersebar ke banyak perangkat lunak terpisah: pemutar video/audio, pembaca PDF/Markdown, penampil gambar teknis (RAW/PSD/EXR), pemutar IPTV/Radio berjadwal EPG, alat konversi format (*transcoder*), dan utilitas transkripsi subtitle otomatis. Selain membebani memori saat beberapa aplikasi dibuka bersamaan, layanan transkripsi berbasis *cloud* sering mengorbankan privasi berkas lokal serta membutuhkan koneksi internet.

**MPlay** dirancang sebagai *all-in-one desktop media suite* sumber terbuka (`GPL-3.0-only`) yang dibangun menggunakan bahasa pemrograman **Rust** (edisi `2024`, `rustc >= 1.95`) dan framework UI deklaratif GPU-accelerated **Slint `1.19.1`**. Aplikasi ini menyatukan sembilan ruang kerja dalam satu jendela tunggal *frameless* berjejak memori ringan (`82,59 – 98,29 MB` *working set* saat *idle*, *cold start* `727 – 801 ms` pada cache SSD normal), dengan seluruh operasi I/O disk, jaringan, SQLite, decoding PDF/gambar/Markdown, konversi FFmpeg, serta inferensi ucapan-ke-teks lokal (`whisper.cpp`) dipisahkan secara ketat ke thread latar belakang agar *UI thread* tetap responsif.

### Cakupan Fitur Utama (`v1.1.0`)

| Ruang Kerja | Engine / Library Inti | Kemampuan Utama |
| --- | --- | --- |
| **Sedang Diputar (Video)** | `libmpv2` `7.0.1` (OpenGL FBO + `/DELAYLOAD`) | Pemutaran 4K/60fps, *hardware decode* (`auto-safe`/`d3d11va`/`nvdec`/`no`), OSD *auto-hide*, loop A–B, rotasi, penyesuaian visual, screenshot `PNG`/`JPEG`, resume SQLite. |
| **Sedang Diputar (Audio)** | `libmpv2` + `audio_meta` + `image` | Pemutaran lossless/lossy, ekstraksi cover art folder (`cover.*`/`folder.*`/`front.*`) & metadata UTF-8 ringan, antrian persisten (shuffle/repeat/reorder), equalizer grafis 10-band via filter `lavfi` dengan preset. |
| **Penampil Gambar** | `image` `0.25.10`, `jxl-oxide`, `zune-psd`, `resvg`, `kamadak-exif` | Mendukung JPG, PNG, WebP, GIF, BMP, TIFF, ICO, HDR, EXR, AVIF, JXL, PSD, SVG, RAW dasar (`cr2`/`nef`/`arw`/`dng`), `.heic` (via FFmpeg), filmstrip, zoom/pan, rotasi/flip, panel EXIF. |
| **Radio & TV + EPG** | Parser streaming M3U/M3U8 & XMLTV + `reqwest` (`native-tls`) | Daftar virtualized untuk `5.000+` saluran, grup, favorit, uji konektivitas massal progresif + filter status (`Aktif`/`Gagal`/`Offline`/`Belum dicek`), cache logo, auto-reconnect, EPG Now/Next & harian. |
| **Media Converter** | Sidecar `ffmpeg` & `ffprobe` (`9.1-essentials`, `--enable-gpl --enable-version3`) | Batch konversi video/audio/gambar, target per berkas, kebijakan konflik (`Lewati`/`Ganti nama`/`Timpa`), penulisan `.part` + *atomic rename*, pembatalan tanpa proses yatim. |
| **Subtitle Studio** | `whisper-cli.exe` (`whisper.cpp`) + `libmpv2` independen + generator waveform | Pratinjau video independen, ekstraksi WAV 16 kHz mono & deteksi puncak waveform nyata, streaming transkripsi per potongan `2` menit (CPU & fallback GPU Vulkan), editor segmen & timeline *drag/resize* (Undo/Redo), ekspor `.srt`/`.vtt`/`.ass`/`.txt`. |
| **Penampil PDF** | `hayro` `0.10.0` (pure-Rust, `#![forbid(unsafe_code)]`) | Render halaman lokal tanpa sidecar, multi-tab bawah dengan tombol tutup, panel navigasi thumbnail kiri, mode halaman tunggal & **Gulir**, zoom `Ctrl + Scroll`, rotasi, sandi PDF terenkripsi, resume halaman. |
| **Penampil Markdown & Teks** | `pulldown-cmark` `0.13.6`, `resvg` `0.49.0`, `arboard` `3.7.0`, perender math/Mermaid pure-Rust | Penampil *read-only* `.md`/`.markdown`/`.txt` multi-tab bawah, panel Outline kiri, pencarian `Ctrl+F`, zoom + margin adaptif (`min 50px`), baris jarak `1.5`, tabel GFM tersambung, formula LaTeX SVG/Unicode, diagram Mermaid (`pie`, `xychart-beta`, `flowchart`, `sequence`, `state`), opt-in gambar jarak jauh. |
| **Pustaka, PiP & Runtime Setup** | SQLite `rusqlite` `0.44.0` (`bundled`), `glow` `0.18.0`, SHA-256 verifier | Riwayat lintas media dengan tombol aksi adaptif (`Putar`/`Dengarkan`/`Lihat`/`Buka`/`Baca`), floating OpenGL PiP overlay lintas tab, serta dialog unduh awal runtime `EngineSetupDialog`. |

---

## 2. Arsitektur Perangkat Lunak & Penegakan Kualitas Kode

MPlay menerapkan **arsitektur berlapis searah** (*unidirectional layered architecture* berpola *Hexagonal / Ports & Adapters*):

```text
  ui/*.slint (Deklarasi tampilan Slint 1.19.1, tanpa logika bisnis)
       │  in-out property & callback
       ▼
  src/app/ (Koordinator state UI, shortcut, worker event draining via invoke_from_event_loop)
       │                                    │
       ▼                                    ▼
  src/domain/ (Model murni, AST, state machine, trait repository; nol ketergantungan UI/OS)
       ▲
       │ implementasi trait & adapter I/O
  src/infra/ (SQLite WAL, libmpv2 OpenGL/PiP, ffmpeg/whisper runner, hayro PDF, image/markdown renderer)
```

### Karakteristik Rekayasa & Batasan Statis
Berdasarkan pengukuran langsung atas basis kode rilis `v1.1.0`:
- **Skala kode terstruktur:** **`112` berkas Rust** (`27.964` baris kode termasuk unit test) dan **`45` berkas Slint** (`9.118` baris deklarasi UI), seluruhnya mematuhi batas keras **`<= 500` baris per berkas** (berkas terpanjang tepat `500` baris) guna mencegah pembengkakan modul monolitik.
- **Disiplin kompilator (`Cargo.toml` & `clippy.toml`):**
  - `unsafe_code = "deny"` di tingkat crate (dengan isolasi `#[allow(unsafe_code)]` yang sangat sempit dan terdokumentasi komentar `// SAFETY:` hanya pada jembatan pointer FFI `libmpv2` di [render.rs](file:///d:/Eksperimen/media_player/src/infra/mpv/render.rs) serta operasi offscreen OpenGL FBO PiP di [pip_fbo.rs](file:///d:/Eksperimen/media_player/src/infra/mpv/pip_fbo.rs)).
  - `unwrap_used = "deny"`, `expect_used = "deny"`, `todo = "deny"`, `dbg_macro = "deny"`, `print_stdout = "deny"`, serta `too_many_lines = "warn"` (`too-many-lines-threshold = 80`).
- **Model Konkurensi Non-Blocking:**
  - *UI thread* hanya menjalankan event loop Slint dan pembaruan `VecModel`.
  - Seluruh akses database diarahkan ke `StorageWorker` khusus melalui channel asinkron; pemuatan gambar/PDF/Markdown, transcoding FFmpeg, probing stream massal, serta transkripsi Whisper berjalan di worker thread terpisah dan mengembalikan hasil via `Weak<MainWindow>` + `slint::invoke_from_event_loop`.

### Skema Persistensi SQLite (`src/infra/storage/migrations.rs`)
Basis data lokal SQLite (mode *embedded* lewat `rusqlite` `bundled` tanpa dependensi server eksternal) mengelola **`11` tabel inti** dalam **`3` versi migrasi**:
1. `media_history` (dengan migrasi v2 `document` & v3 `markdown` pada `CHECK (media_type IN ...)`), `playlists`, `playlist_items` (on-delete cascade).
2. `stream_sources`, `channels` (diindeks pada `source_id`, `tvg_id`, `group_name`), `epg_programs` (diindeks pada `tvg_id, start_ts`).
3. `convert_jobs`, `convert_presets`, `subtitle_jobs`, `local_models` (menyimpan path + checksum SHA-256), `app_settings` (JSON tervalidasi).

---

## 3. Desain Antarmuka (*Dek Studio Matte*) & Modul Inti

Desain UI MPlay mengacu pada panduan **Dek Studio Matte** ([docs/brief-desain.md](file:///d:/Eksperimen/media_player/docs/brief-desain.md)) yang memprioritaskan kepadatan alat kerja desktop *edge-to-edge* dengan sudut jendela *frameless* membulat `8px`, bilah kontrol `28px`, `TopToolbar` `44px`, bilah navigasi kiri tersembunyi/melebar (`Sidebar`), serta *transport/status chrome* bawah persisten (`BottomChrome`) yang berfungsi ganda sebagai *mini-player* lintas halaman.

### 3.1 Shell Aplikasi & Pemutar Video (`libmpv2` OpenGL + `/DELAYLOAD`)

![Shell utama MPlay dan panel pengaturan video di tema gelap](screenshots/fig1_shell_video_osd.png)
*Gambar 1. Antarmuka utama MPlay dalam tema gelap pada halaman `Sedang Diputar` (`1280×720`) menampilkan bilah navigasi samping yang diperluas, kontrol transport bawah persisten, serta popup pengaturan pemutaran dan warna video.*

Integrasi pemutar video menanamkan `libmpv2` langsung ke pipeline OpenGL Slint FemtoVG (`BeforeRendering` / `AfterRendering` + `RenderingTeardown`) dengan callback `set_update_callback` yang memicu `request_redraw()`. Di Windows MSVC, `build.rs` mengonfigurasi `/DELAYLOAD:libmpv-2.dll` agar berkas biner utama tetap dapat diluncurkan meski sidecar `libmpv-2.dll` belum diunduh, sehingga dialog penyiapan awal dapat tampil lebih dulu.

### 3.2 Streaming Radio & TV dengan EPG (`5.000+` Saluran)

![Layar Radio & TV beserta panel jadwal EPG](screenshots/fig2_radio_tv_epg.png)
*Gambar 2. Modul `Radio & TV` menampilkan daftar saluran virtualized `ListView`, filter tipe & status pengecekan saluran (`Aktif`, `Gagal`, `Offline`, `Belum dicek`), panel jadwal siaran EPG kanan (*Now/Next*), serta mini-player di bagian bawah.*

Parser M3U/M3U8 & XMLTV mendukung impor dari berkas lokal maupun URL jarak jauh (dengan opsi `User-Agent` khusus). Pengecekan kesehatan saluran massal berjalan secara paralel terbatas dengan pembaruan progres inkremental dan dapat dibatalkan kapan saja, sementara pengelola playback menjaga mekanisme *auto-reconnect* terukur saat aliran terputus.

### 3.3 Media Converter Batch & Atomic Output

![Antrian Media Converter batch dengan progress real-time](screenshots/fig3_media_converter.png)
*Gambar 3. Layar `Konverter` dengan split dropdown penambahan berkas/folder, pilihan format target adaptif per jenis media (`.mkv`, `.wav`, `.psd`), indikator progres kecepatan/ETA, serta kontrol jeda/batal aman.*

Untuk mencegah berkas hasil korup jika pengguna membatalkan pekerjaan atau aplikasi ditutup mendadak, `ffmpeg` selalu menulis ke berkas sementara `.part` dan baru melakukan *atomic rename* setelah proses keluar dengan status sukses. Pembatalan pekerjaan menghentikan pohon proses anak secara langsung sehingga tidak meninggalkan proses `ffmpeg` yatim di sistem operasi.

### 3.4 Subtitle Studio Lokal Independen (`whisper.cpp`)

![Subtitle Studio dengan waveform audio, pratinjau independen, dan timeline interaktif](screenshots/fig4_subtitle_studio.png)
*Gambar 4. `Subtitle Studio` menampilkan panel konfigurasi transkripsi lokal di sisi kiri, pratinjau video independen beserta overlay teks subtitle di tengah atas, dan timeline interaktif dengan grafik waveform nyata untuk penggeseran waktu cue.*

Berbeda dari pemutar utama, `Subtitle Studio` mengisolasi instans pratinjau `libmpv` independen agar pengeditan subtitle tidak mengganggu antrian tonton pengguna. Audio diekstrak menjadi PCM 16 kHz mono dan diproses dalam potongan streaming berdurasi `2` menit sehingga segmen hasil transkripsi langsung tampil bertahap selama proses berlangsung. Model Whisper dikelola secara lokal lewat unduhan terverifikasi **SHA-256** tanpa panggilan API eksternal.

### 3.5 Penampil PDF Multi-Tab & Floating PiP OpenGL

![Penampil PDF multi-tab dengan overlay PiP video mengambang](screenshots/fig5_pdf_multitab_pip.png)
*Gambar 5. `Penampil PDF` berbasis `hayro` (`pure-Rust`) dengan panel navigasi thumbnail halaman di kiri, bilah multi-tab di bawah, serta jendela overlay Picture-in-Picture (PiP) OpenGL yang dapat digeser saat pengguna membaca dokumen sambil tetap memantau video/siaran aktif.*

Fitur **Floating PiP** (`src/infra/mpv/pip_fbo.rs`) mengalokasikan *offscreen Framebuffer Object* (FBO) dan tekstur RGBA8 pada konteks OpenGL Slint menggunakan `glow` untuk merender frame video aktif saat pengguna keluar dari tab `Sedang Diputar`. Fitur ini dapat dimatikan kapan saja melalui halaman `Pengaturan`. Sementara itu, `PdfWorker` menjaga responsivitas saat membuka dokumen besar melalui cache LRU halaman dan antrian prioritas viewport.

### 3.6 Penampil Dokumen Markdown, Teks, Tabel GFM, Formula & Mermaid

![Penampil Markdown dengan Outline, Tabel GFM, Formula LaTeX, dan Diagram](screenshots/fig6_markdown_viewer.png)
*Gambar 6. Tab `Markdown` (*read-only*) menampilkan daftar isi (*Outline*) kiri, konversi matematika inline & blok LaTeX ke SVG pure-Rust, tabel GFM tersambung dengan perataan kolom, grafik batang Mermaid ter-rasterisasi via `resvg`, serta bilah multi-tab bawah.*

Modul Penampil Markdown & Teks (`.md`, `.markdown`, `.txt`) ditambahkan pada rilis `v1.1.0` tanpa ketergantungan WebView/Chromium:
- Menguraikan CommonMark + GFM (`pulldown-cmark` `0.13.6` dengan fitur tabel, tasklist, strikethrough, footnote, dan `ENABLE_MATH`), dilengkapi praproses delimiter `\[...\]` & `\(...\)`.
- Memuat **perender formula LaTeX pure-Rust** (`math_ast.rs` & `math_svg.rs`) menggunakan tata letak kotak (*box layout*) rekursif `(width, ascent, descent)` untuk menyusun pecahan bertingkat (`\frac`), akar kuadrat (`\sqrt`), limit/pangkat (`\sum`, `\int`, `^`, `_`), dan matriks/cases menjadi SVG yang dirasterisasi tajam lewat `resvg` `0.49.0`.
- Mengubah blok `mermaid` (`pie`, `xychart-beta`, `flowchart`/`graph`, `sequenceDiagram`, `stateDiagram`) menjadi grafik vektor SVG adaptif tema terang/gelap, serta menahan pemuatan gambar HTTP/HTTPS eksternal secara default demi privasi hingga pengguna menekan `Muat gambar eksternal`.
- Lebar baca awal `840px` berpusat dengan jarak baris `1.5`, dan otomatis melonggar saat diperbesar (*zoom* `Ctrl+Scroll`) hingga menyisakan margin kiri-kanan minimal `50px`.

### 3.7 Pustaka Lintas Media & Unduh Awal Engine Runtime

![Dialog unduh awal komponen runtime di atas halaman Pustaka tema gelap](screenshots/fig7_engine_setup_dark.png)
*Gambar 7. Dialog `EngineSetupDialog` untuk mengunduh/memilih manual sidecar runtime (`libmpv`, `FFmpeg & FFprobe`, `Whisper CLI`) dengan verifikasi SHA-256, tampil di atas halaman `Pustaka` dalam tema gelap.*

---

## 4. Evaluasi Empiris, Benchmark & Jaminan Kualitas

Pengukuran nyata dijalankan pada sistem target `x86_64-pc-windows-msvc` (build rilis `media_player.exe`, `54.814.720` byte, subsistem `WINDOWS_GUI`, `0` compiler warnings proyek) dengan hasil terarsip pada [docs/laporan-qa-v1.md](file:///d:/Eksperimen/media_player/docs/laporan-qa-v1.md) dan [docs/hasil-spike-mpv.md](file:///d:/Eksperimen/media_player/docs/hasil-spike-mpv.md).

### 4.1 Pengukuran Kebutuhan Non-Fungsional (NFR)

| Aspek NFR | Target PRD | Hasil Pengukuran Nyata | Keterangan |
| --- | --- | --- | --- |
| **Cold Start UI** | `< 1,5 detik` (SSD) | Warm SSD: **`727 ms`**, **`801 ms`**, **`789 ms`** (pass pertama post-link: `2314 ms`; ZIP portabel `PATH=System32`: `1767 ms`) | Nol DLL `libmpv`/`ffmpeg`/`whisper` dimuat pada fase startup (`[]`). |
| **Penggunaan RAM Idle** | `< 120 MB` | *Working Set*: **`82,59 – 98,29 MB`** (`PrivateMemorySize64`: **`32,74 MB`**) | Jauh di bawah batas maksimum memori desktop ringan. |
| **Responsivitas UI** | Bebas freeze `> 100 ms` | Lulus arsitektural & uji worker (`5.000` saluran SQLite/parser, `PdfWorker`, `ConvertWorker`, `markdown_renderer`) | Pembaruan UI dikelompokkan melalui event loop asinkron. |
| **Stabilisasi Proses Anak** | Nol proses yatim & berkas korup | Lulus seluruh uji integrasi FFmpeg (`cancel`, `drop`, `.part` *atomic rename*) | Pembersihan sumber daya terjamin lewat `Drop` & `shutdown`. |
| **Ukuran Paket Distribusi** | Efisiensi distribusi | Installer Inno Setup `v1.0.0`: **`15.451.519` byte** (`~14,7 MB`); arsip portabel ZIP: **`20.943.742` byte** (`~20,0 MB`) | Model AI (`ggml-*.bin`) dan FFmpeg/Whisper diunduh sesuai kebutuhan (*on-demand*). |

### 4.2 Studi Kasus Benchmark Pemutaran Video 4K 60fps (`Intel UHD Graphics 620`)

Selama spike integrasi `libmpv2` + Slint OpenGL ([docs/hasil-spike-mpv.md](file:///d:/Eksperimen/media_player/docs/hasil-spike-mpv.md)) pada berkas uji `3840×2160 59.94fps H.264` selama `9` detik (driver Intel `30.0.101.1122`):

| Mode `hwdec` | `hwdec-current` Aktual | Puncak RAM | Beban CPU (`9s`) | Laju *Drop Frame* |
| --- | --- | --- | --- | --- |
| `auto-safe` | `d3d11va-copy` | `361,8 MB` | `4,58 s` | **~51 fps dropped** (283 di `5,5 s`) |
| `dxva2-copy` | `dxva2-copy` | `570,3 MB` | `10,09 s` | **~28 fps dropped** (166 di `5,6 s`) |
| `d3d11va` | `no` (fallback SW) | `471,6 MB` | `19,69 s` | **~0,5–1 fps dropped** (8 di `3,7 s`) |
| `no` (Software murni) | `no` | `470,9 MB` | `27,66 s` | **~0,6 fps dropped** (11 di `5,8 s`) |

Temuan empiris ini membuktikan bahwa karena renderer Slint FemtoVG di Windows berjalan di atas **WGL OpenGL** (bukan D3D11/ANGLE EGL), mode *zero-copy* `d3d11va` tidak dapat diaktifkan langsung pada iGPU lama dan jatuh ke mekanisme *copy-back* (`d3d11va-copy`) yang menciptakan *bottleneck* salin memori VRAM→RAM pada 4K 60fps. Atas dasar temuan ini, MPlay menyediakan pemantauan *drop-rate* aktif serta sakelar langsung `hwdec` (`Otomatis` vs `Mati / Software`) pada popup video dan `Pengaturan`.

### 4.3 Verifikasi Otomatis & CI/CD

- **Suite Pengujian Unit & Integrasi:** Perhitungan rilis `v1.1.0` mencatat **`119` kasus uji** terdaftar (`cargo test -- --list`), mencakup domain playback, equalizer, image decoder (termasuk `.psd`), parser M3U/XMLTV `5.000` saluran, command builder & progress parser FFmpeg, parser SRT/VTT/ASS, subtitle streaming chunk 2 menit, migrasi SQLite v1–v3, PDF worker/tabs, serta Markdown AST/LaTeX/Mermaid/SVG.
- **Linter & UI Check:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `slint-viewer --check ui/main.slint`, dan audit batas `500` baris lulus tanpa galat sebelum penyematan tag `v1.1.0`.
- **Otomatisasi Rilis:** Pipeline GitHub Actions ([.github/workflows/release.yml](file:///d:/Eksperimen/media_player/.github/workflows/release.yml)) mengompilasi target `--release` (`x86_64-pc-windows-msvc`), membangun import library `mpv.lib` dari release resmi `libmpv` menggunakan MSVC `dumpbin.exe`/`lib.exe`, mengemas installer Inno Setup 6 dan ZIP portabel, lalu menerbitkan aset rilis otomatis pada setiap tag `v*`.

---

## 5. Kepatuhan Lisensi & Privasi

Audit menyeluruh terhadap seluruh **`719` crate pihak ketiga** (`cargo metadata --format-version=1`, tercatat lengkap di [docs/audit-lisensi.md](file:///d:/Eksperimen/media_player/docs/audit-lisensi.md) dan [THIRD_PARTY_LICENSES.md](file:///d:/Eksperimen/media_player/THIRD_PARTY_LICENSES.md)) memastikan nol konflik lisensi terhadap **GNU GPL v3 (`GPL-3.0-only`)**:
- `700` package berlisensi permisif (`MIT`, `Apache-2.0`, `BSD-2/3-Clause`, `ISC`, `Zlib`, dll.).
- `14` crate keluarga **Slint `1.19.1`** menggunakan opsi dual-lisensi `GPL-3.0-only`.
- `5` package *weak copyleft* (`LGPL-2.1` pada `libmpv2`/`libmpv2-sys`, `MPL-2.0` pada `option-ext`, `r-efi`) kompatibel dengan GPLv3.
- `0` package tanpa lisensi maupun komponen `--enable-nonfree`.
- **Jaminan Privasi:** Tidak ada SDK telemetri, pelacakan penggunaan, ataupun permintaan jaringan implisit; koneksi HTTP keluar hanya dipicu oleh aksi eksplisit pengguna (membuka URL streaming, mengimpor playlist/EPG, menekan `Muat gambar eksternal` pada Markdown, atau mengunduh runtime/model AI terverifikasi SHA-256).

---

## 6. Keterbatasan & Arah Riset Lanjutan

1. **Interoperabilitas WGL vs D3D11 Zero-Copy:** Penelitian lanjutan dapat mengevaluasi integrasi ekstensi WGL/DX interop (`WGL_NV_DX_interop2`) atau backend rendering Skia/WGPU agar decoding 4K60 pada GPU terintegrasi tidak mengalami *bottleneck* salinan memori.
2. **Dekoder `.heic` Native Pure-Rust:** Penampil Gambar saat ini mengandalkan FFmpeg fallback untuk konversi `.heic` karena kendala kompilasi/paten decoder native murni di ekosistem Rust Windows; pengintegrasian decoder bebas paten di masa depan akan menghilangkan ketergantungan tersebut.
3. **Pengembangan Pasca-v1:** Perekaman siaran TV/Radio (*timeshift* `FR-STR-08`), terjemahan subtitle antar-bahasa lokal, pemrosesan subtitle batch (`FR-SUB-09`), dukungan akselerasi `ort`/`candle` (`FR-SUB-10`), serta paket distribusi Linux (AppImage/Flatpak) dan macOS.
