# Product Requirements Document (PRD)
## All-in-One Desktop Media Suite (Rust + Slint)

| Atribut | Nilai |
| --- | --- |
| **Nama Kerja Proyek** | `media_player` (nama rilis ditentukan kemudian) |
| **Versi Dokumen** | 1.0 |
| **Tanggal** | 23 Desember 2026 |
| **Status** | Draft — Siap Review & Validasi Teknis |
| **Platform Utama (v1)** | Windows 10 / 11 (x64) |
| **Platform Lanjutan** | Linux & macOS (arsitektur dijaga agar portabel) |
| **Teknologi Utama** | Rust + Slint UI (`1.19.x`, `lucide-slint`) + `libmpv2` + FFmpeg + `whisper-rs` |
| **Aturan Desain & UI** | Wajib mengikuti [.agents/rules/design.md](.agents/rules/design.md) |
| **Aturan Coding** | Wajib mengikuti [.agents/rules/coding.md](.agents/rules/coding.md) |

---

## 1. Ringkasan Eksekutif & Visi Produk

Membangun aplikasi desktop multimedia **all-in-one**, ringan, cepat, dan *offline-first* menggunakan **Rust** dan **Slint** yang menyatukan empat kebutuhan utama dalam satu aplikasi:

1. **Universal Media Player** — memutar hampir semua format video, audio, dan gambar.
2. **Radio & TV (Live Streaming)** — memutar radio internet dan IPTV/TV streaming lengkap dengan manajemen playlist dan panduan acara (EPG).
3. **Media Converter** — konversi batch video, audio, dan gambar dengan mode *remux* maupun *transcode*.
4. **Auto Subtitle (Local AI Model)** — menghasilkan subtitle secara lokal/offline dari video atau audio tanpa mengirim file ke cloud.

### Nilai Utama (Value Proposition)
- **Satu aplikasi terpadu** untuk memutar, mengelola siaran langsung, mengonversi format, dan membuat subtitle.
- **Performa native & hemat resource** berkat Rust + UI Slint + akselerasi hardware (`hwdec` & GPU inference opsional).
- **Privasi penuh (Local-First)**: pemrosesan media dan pembuatan subtitle 100% lokal di perangkat pengguna.
- **Stabilitas tinggi**: arsitektur multithreaded Rust mencegah *data race* ketika playback, streaming, konversi background, dan inferensi AI berjalan bersamaan.

---

## 2. Target Pengguna & Persona

1. **Pengguna Harian / Konsumen Media** — ingin satu aplikasi ringan untuk memutar film (MKV/MP4/HEVC/AV1), musik (FLAC/MP3/Opus), foto (JPG/PNG/HEIC/AVIF/WebP/JXL), dan menonton TV/radio online tanpa iklan.
2. **Konten Kreator / Arsiparis Media** — sering mengonversi format file secara batch (remux MKV ke MP4, kompresi video, konversi audio/gambar) dan membutuhkan subtitle otomatis lokal (`.srt`/`.vtt`).
3. **Penonton Film/Podcast/Materi Asing** — membutuhkan auto-subtitle offline (termasuk Bahasa Indonesia dan Inggris) yang bisa langsung dimuat dan disesuaikan timing-nya di player.

---

## 3. Ruang Lingkup (Scope)

### 3.1 In-Scope (Rilis v1.0)
- Pemutaran video & audio lintas format umum dan modern dengan hardware decoding otomatis.
- Penampil gambar universal dengan navigasi folder, zoom/pan, rotasi, slideshow, dan metadata dasar.
- Radio internet & TV streaming (HTTP/HTTPS, HLS `.m3u8`, DASH, RTSP, Icecast/Shoutcast, playlist M3U/M3U8, EPG XMLTV).
- Media converter single & batch (remux & transcode video/audio/gambar) dengan preset, antrian, progress, dan pembatalan.
- Auto subtitle lokal berbasis Whisper (`whisper.cpp` melalui `whisper-rs`) dengan manajemen model, ekspor `.srt`/`.vtt`, auto-load ke player, dan editor teks/offset dasar.
- Riwayat pemutaran (*resume*), playlist, favorit, shortcut keyboard, tema gelap/terang, dan penyimpanan lokal SQLite.

### 3.2 Out-of-Scope (v1.0)
- DRM komersial (Widevine, PlayReady, FairPlay).
- Dukungan tuner TV fisik (DVB-T2/DVB-S2 USB dongle) — dipertimbangkan di rilis pasca-v1.
- Cloud sync akun, kolaborasi online, atau transkripsi berbasis API cloud berbayar.
- Video editing non-linear (timeline multi-track, transisi, efek).
- Penulisan codec video dari nol dalam pure Rust.
- Aplikasi mobile (Android/iOS).

### 3.3 Fitur Lanjutan (Pasca-v1 / v1.x)
- Perekaman siaran TV/Radio (*live recording*) & timeshift.
- Terjemahan subtitle antar-bahasa berbasis model lokal tambahan.
- Hardware encoding lanjutan otomatis (NVENC/AMF/QSV) dengan benchmark deteksi.
- Watch-folder otomatis untuk konversi & pembuatan subtitle.
- Dukungan plugin/extension skrip dan integrasi `yt-dlp` opsional (dinonaktifkan default bila mempertimbangkan distribusi).
- Asosiasi file sistem penuh & installer Windows bertanda tangan.

---

## 4. Arsitektur Teknis & Tech Stack

### 4.1 Diagram Arsitektur

```mermaid
flowchart TD
    UI["Slint UI Layer (app-ui)\nViews, OSD, Controls, Themes"]
    CTRL["App State & Orchestrator (tokio runtime)"]

    PB["core-playback\nlibmpv2 (OpenGL/Render Context)"]
    IMG["core-image\nimage, jxl-rs, heic, rawloader"]
    STR["core-stream\nM3U/M3U8, XMLTV EPG, Icecast"]
    CONV["core-convert\nFFmpeg Sidecar Runner & Parser"]
    SUB["core-subtitle\nwhisper-rs / ort + SRT/VTT/ASS"]
    DB["core-storage\nSQLite (rusqlite) & Config"]

    EXT_MPV["Native: libmpv DLL"]
    EXT_FF["Sidecar: ffmpeg / ffprobe"]
    EXT_WH["Local Model: ggml-whisper*.bin"]

    UI <-->|"Slint Properties & Callbacks"| CTRL
    CTRL --> PB
    CTRL --> IMG
    CTRL --> STR
    CTRL --> CONV
    CTRL --> SUB
    CTRL --> DB

    PB --> EXT_MPV
    CONV --> EXT_FF
    SUB --> EXT_FF
    SUB --> EXT_WH
    STR --> PB
```

### 4.2 Pilihan Stack per Komponen

| Komponen | Teknologi / Crate | Alasan Pemilihan |
| --- | --- | --- |
| **Bahasa & Concurrency** | Rust (Edition 2021/2024), `tokio` | Aman dari *data race* saat playback, network streaming, convert, dan AI berjalan paralel. |
| **UI Framework** | **Slint** | Ringan, deklaratif (`.slint`), startup cepat, pemisahan bersih UI vs logika Rust, mendukung integrasi custom OpenGL rendering untuk `libmpv`. |
| **Playback Video/Audio/TV** | **`libmpv2`** | Dukungan format & container paling luas, A/V sync matang, subtitle ASS/SSA/SRT, `hwdec` otomatis (DXVA2/D3D11VA/NVDEC/VAAPI/VideoToolbox), streaming HLS/DASH/RTSP/Icecast. |
| **Image Decoding** | `image`, `jxl-rs`, `heic`, `rawloader` (+ fallback FFmpeg/`libraw` opsional) | Ekosistem gambar Rust kuat, aman memori, cepat, mendukung format modern (WebP, AVIF, HEIC/HEIF, JXL) dan kamera RAW dasar. |
| **Streaming & EPG** | `reqwest`, `quick-xml`, `serde`, custom M3U parser | Async HTTP stabil untuk playlist IPTV, EPG XMLTV, health-check stream, dan metadata radio (ICY headers). |
| **Media Convert & Probe** | **FFmpeg & FFprobe** (sidecar terkelola) | Cakupan format konversi & filter paling lengkap; pendekatan sidecar jauh lebih mudah di-update, di-debug, dan di-build di Windows dibanding linking `ffmpeg-next`. |
| **Auto Subtitle (Local AI)** | **`whisper-rs`** (`whisper.cpp`) + abstraksi trait untuk **`ort`** (ONNX) di masa depan | Terbukti cepat dan hemat RAM dengan kuantisasi GGML; mendukung akselerasi CPU/CUDA/Vulkan dan ekspor timestamp per segmen. |
| **Penyimpanan Lokal** | SQLite (`rusqlite` bundled) + JSON/TOML config | Tanpa server tambahan, transaksi aman untuk antrian job, riwayat playback, channel TV/radio, dan indeks EPG. |
| **Logging & Observability** | `tracing`, `tracing-subscriber` | Diagnostic mudah untuk error FFmpeg, `libmpv`, dan Whisper. |

### 4.3 Catatan Kritis: Integrasi Slint + `libmpv2`
Tantangan teknis tertinggi proyek ini adalah **rendering video di dalam jendela Slint** dengan kontrol OSD (play/pause, seekbar, subtitle, tombol fullscreen) yang tampil mulus di atas video tanpa *flicker* atau penyalinan frame via CPU:
- Gunakan renderer OpenGL Slint dengan `libmpv` *render API* (`mpv_render_context`) ke tekstur/framebuffer yang sama, sehingga overlay Slint terkomposisi langsung di GPU.
- **Wajib dilakukan Spike Teknis (Fase 0)** di Windows 10/11 sebelum pengembangan fitur besar untuk memvalidasi: frame pacing 4K60, DPI scaling, resize jendela, fullscreen toggle, multi-monitor, dan *swapchain* stabil pada GPU NVIDIA/AMD/Intel.
- Pastikan komunikasi dari thread `libmpv`/FFmpeg/Whisper ke UI Slint selalu melalui `slint::invoke_from_event_loop` / weak handle agar bebas deadlock.

---

## 5. Kebutuhan Fungsional Detail

Konvensi prioritas: **P0** (Wajib MVP), **P1** (Penting untuk v1.0), **P2** (Peningkatan / Pasca-MVP).

### 5.1 Modul 1 — Universal Media Player (Video, Audio, Image)

#### A. Pemutaran Video
- **FR-VID-01 (P0):** Mendukung format & container umum hingga modern: MP4, MKV, WebM, AVI, MOV, FLV, WMV, TS/M2TS, OGV; codec H.264, H.265/HEVC, VP9, AV1, MPEG-2/4, dan lainnya yang didukung `libmpv`.
- **FR-VID-02 (P0):** Kontrol pemutaran lengkap: Play/Pause, Stop, Seek (scrubbing + preview waktu), Skip ±5/±10/±30 detik, Next/Previous playlist, Volume, Mute, Fullscreen.
- **FR-VID-03 (P0):** Pemilihan multi-track audio dan multi-track subtitle (embedded maupun eksternal `.srt`, `.vtt`, `.ass`, `.ssa`, `.sub`/`.idx`).
- **FR-VID-04 (P0):** Hardware decoding otomatis (`auto-safe`) dengan toggle manual (Off / Auto / Copy-back) dan fallback mulus ke software decoding.
- **FR-VID-05 (P1):** Pengaturan kecepatan putar (`0.25x` – `4.0x`), aspect ratio, rotasi video (`0°/90°/180°/270°`), loop single/playlist, dan A–B repeat.
- **FR-VID-06 (P1):** Penyesuaian subtitle (delay ±ms, ukuran font, warna, posisi) dan audio delay (±ms).
- **FR-VID-07 (P1):** Resume playback otomatis dari posisi terakhir untuk file video panjang.
- **FR-VID-08 (P1):** Penyesuaian visual dasar (brightness, contrast, saturation, gamma) dan screenshot frame saat ini ke PNG/JPG.
- **FR-VID-09 (P2):** Dukungan chapter navigation, Picture-in-Picture / always-on-top mini window, dan HDR-to-SDR tone mapping (via `libmpv` shader/gpu-next).

#### B. Pemutaran Audio
- **FR-AUD-01 (P0):** Mendukung MP3, FLAC, WAV, AAC, M4A, OGG/Vorbis, Opus, ALAC, WMA, APE, AIFF, MKA.
- **FR-AUD-02 (P0):** Tampilan album art (embedded atau `cover.jpg`/`folder.jpg`), metadata tag (judul, artis, album, tahun, durasi, bitrate, sample rate).
- **FR-AUD-03 (P1):** Playlist musik & antrian (*queue*) dengan shuffle, repeat all/one, dan reorder drag-and-drop.
- **FR-AUD-04 (P1):** Equalizer grafis (minimal 10-band + preset dasar) via filter audio `libmpv`.
- **FR-AUD-05 (P2):** Gapless playback, replay gain, lirik tersinkron (`.lrc`), dan visualizer sederhana.

#### C. Penampil Gambar (Image Viewer)
- **FR-IMG-01 (P0):** Mendukung JPEG, PNG, WebP, GIF (animasi), BMP, TIFF, ICO, AVIF, HEIC/HEIF, JXL, SVG (rasterisasi dasar); fallback decoding kamera RAW (CR2, NEF, ARW, DNG) via `rawloader` atau FFmpeg.
- **FR-IMG-02 (P0):** Navigasi otomatis antar gambar dalam folder yang sama (Next/Previous via panah keyboard atau tombol layar).
- **FR-IMG-03 (P0):** Zoom (fit-to-window, 100%, zoom ke posisi kursor), pan (drag), rotate 90° kiri/kanan, flip horizontal/vertikal.
- **FR-IMG-04 (P1):** Mode slideshow dengan interval kustom dan transisi sederhana.
- **FR-IMG-05 (P1):** Panel informasi gambar & EXIF (resolusi, format, ukuran file, color space, kamera, lensa, ISO, shutter, lokasi jika ada).
- **FR-IMG-06 (P2):** Strip thumbnail (filmstrip) di bagian bawah untuk loncat cepat dan konversi cepat satu klik ke modul Converter.

#### D. Input & Integrasi Universal
- **FR-UNI-01 (P0):** Membuka file via file picker, drag-and-drop ke jendela aplikasi, maupun argumen CLI (`media_player.exe <path>`).
- **FR-UNI-02 (P0):** Deteksi tipe media otomatis (Video / Audio / Image / Playlist M3U) untuk memilih mode tampilan yang tepat.

**Kriteria Penerimaan (Modul 1):**
- Video 1080p dan 4K H.264/HEVC/AV1 berputar mulus tanpa *screen tearing* maupun UI freeze.
- Seekbar responsif saat di-drag dan OSD otomatis tersembunyi setelah 2–3 detik tanpa aktivitas mouse saat fullscreen.
- Gambar HEIC/AVIF/JXL/WebP terbuka tanpa crash dan orientasi EXIF diterapkan otomatis.

---

### 5.2 Modul 2 — Radio & TV (Live Streaming)

- **FR-STR-01 (P0):** Tambah stasiun radio atau channel TV secara manual melalui URL stream (HTTP/HTTPS, HLS `.m3u8`, DASH `.mpd`, RTSP, Icecast/Shoutcast).
- **FR-STR-02 (P0):** Import & kelola playlist **M3U / M3U8** (dari file lokal atau URL remote) termasuk parsing atribut `tvg-id`, `tvg-name`, `tvg-logo`, dan `group-title`.
- **FR-STR-03 (P0):** Pemisahan kategori **TV** dan **Radio**, filter berdasarkan grup/kategori/negara, pencarian cepat, dan penanda **Favorit**.
- **FR-STR-04 (P0):** Auto-reconnect dengan *exponential backoff* ketika koneksi terputus serta indikator status (Buffering, Live, Offline/Error).
- **FR-STR-05 (P1):** Metadata *Now Playing* (judul lagu/artis dari header ICY stream) untuk radio internet.
- **FR-STR-06 (P1):** Import & tampilan **EPG (XMLTV)** lokal atau URL untuk menampilkan acara *Now / Next* serta jadwal harian per channel TV.
- **FR-STR-07 (P1):** Refresh playlist & EPG terjadwal/manual, plus deteksi channel mati (*stream health check* batch opsional dengan batas konkurensi).
- **FR-STR-08 (P2):** Riwayat channel terakhir ditonton, kustomisasi user-agent/header HTTP per playlist, dan fitur *record live stream* ke file MP4/TS/MP3.

**Kriteria Penerimaan (Modul 2):**
- Playlist IPTV berisi ≥ 5.000 channel tetap dapat dicari dan di-scroll dengan lancar di Slint tanpa blocking UI thread (virtualized list / lazy model).
- URL stream rusak atau timeout tidak membuat aplikasi hang/crash.
- Logo channel dimuat secara async dengan cache lokal dan placeholder jika gagal.

---

### 5.3 Modul 3 — Media Converter

- **FR-CNV-01 (P0):** Input file tunggal atau batch (multi-select / drag-and-drop / tambah folder) untuk video, audio, dan gambar.
- **FR-CNV-02 (P0):** Deteksi metadata sumber otomatis menggunakan `ffprobe` (codec, resolusi, durasi, bitrate, audio stream, subtitle stream, ukuran file).
- **FR-CNV-03 (P0):** Dua mode pemrosesan:
  - **Remux (Stream Copy):** ganti container (mis. MKV → MP4) tanpa re-encode (cepat, tanpa penurunan kualitas).
  - **Transcode:** encode ulang dengan kontrol penuh format & kualitas.
- **FR-CNV-04 (P0):** Preset siap pakai:
  - Video: MP4 (H.264 + AAC kompatibel semua device), MKV/MP4 (H.265/HEVC), WebM/MKV (AV1/VP9 + Opus), Audio-only extraction.
  - Audio: MP3 (128/192/320 kbps), AAC, FLAC (lossless), WAV, Opus.
  - Image: JPG, PNG, WebP, AVIF, JXL (kualitas lossless/lossy, resize, strip metadata opsional).
- **FR-CNV-05 (P0):** Kustomisasi parameter lanjutan: resolusi/scale, FPS, CRF/bitrate video, bitrate/sample rate/channel audio, pemilihan track audio, trim waktu mulai–akhir.
- **FR-CNV-06 (P0):** Antrian pekerjaan (*Job Queue*) dengan kontrol Start/Pause/Cancel/Retry/Remove, status per item, **progress bar real-time**, kecepatan (`x` speed), dan ETA (mem-parsing output `-progress pipe:1` FFmpeg).
- **FR-CNV-07 (P0):** Kebijakan penamaan & konflik file output (suffix otomatis, skip, overwrite, pilih folder tujuan).
- **FR-CNV-08 (P1):** Penanganan subtitle saat convert: copy subtitle, mux subtitle eksternal `.srt`/`.vtt` ke container, atau *burn-in* (hardcode) ke video.
- **FR-CNV-09 (P1):** Deteksi & opsi akselerasi hardware encoding (NVENC, AMF, QSV) dengan fallback ke software (`libx264`/`libx265`/`libsvtav1`).
- **FR-CNV-10 (P1):** Penyimpanan preset kustom pengguna & log detail per job (perintah FFmpeg + stderr saat gagal).
- **FR-CNV-11 (P1):** Persistensi antrian ke SQLite agar job yang belum selesai tidak hilang saat aplikasi ditutup.

**Kriteria Penerimaan (Modul 3):**
- Remux video 1 GB selesai dalam hitungan detik (terbatas kecepatan disk).
- Membatalkan job langsung menghentikan proses child `ffmpeg` tanpa meninggalkan proses yatim (*orphan process*) atau file corrupt (menulis ke file `.part` lalu rename saat sukses).
- UI tetap responsif dan video player tetap bisa dipakai saat konversi berjalan di background (dengan pengaturan batas thread/prioritas proses).

---

### 5.4 Modul 4 — Auto Subtitle (Local AI Model)

- **FR-SUB-01 (P0):** Sumber input fleksibel: pilih file video/audio lokal, drag-and-drop, atau tombol **"Generate Subtitle"** langsung dari video yang sedang diputar (memilih track audio aktif).
- **FR-SUB-02 (P0):** Ekstraksi & normalisasi audio otomatis ke PCM 16 kHz mono WAV sementara menggunakan FFmpeg, lalu pembersihan file temporer otomatis setelah selesai/batal.
- **FR-SUB-03 (P0):** **Model Manager lokal**:
  - Daftar model Whisper yang didukung (mis. `tiny`, `base`, `small`, `medium`, `large-v3-turbo`, varian quantized `q5`/`q8`).
  - Unduh dengan progress bar + resume/verifikasi checksum, import file model lokal manual, lihat ukuran disk, dan hapus model.
  - Rekomendasi otomatis berdasarkan RAM/VRAM yang tersedia.
- **FR-SUB-04 (P0):** Konfigurasi transkripsi:
  - Pilihan bahasa eksplisit (termasuk Bahasa Indonesia `id`, Inggris `en`, Jepang, Korea, dll.) atau *Auto-detect*.
  - Mode *Transcribe* (bahasa asli) dan opsi *Translate to English* bawaan Whisper.
  - Pemilihan backend perangkat: Auto (GPU jika tersedia → fallback CPU), GPU saja, atau CPU dengan batas thread.
- **FR-SUB-05 (P0):** Progress pemrosesan real-time, estimasi waktu, pembatalan aman, dan notifikasi saat selesai.
- **FR-SUB-06 (P0):** Ekspor output ke **`.srt`** dan **`.vtt`** (opsional `.txt` & `.ass` dasar), dengan tombol **muat langsung ke player** jika berasal dari media yang sedang diputar.
- **FR-SUB-07 (P1):** Pencegahan halusinasi / segmen kosong panjang (integrasi VAD/filter energi diam dan parameter panjang segmen/baris subtitle ideal).
- **FR-SUB-08 (P1):** **Editor Subtitle Dasar** di dalam aplikasi:
  - Daftar segmen (No, Waktu Mulai, Waktu Selesai, Teks) dengan sinkronisasi klik-ke-timestamp video.
  - Edit teks inline, ubah timestamp, *split/merge* segmen sederhana.
  - Geser offset global (±ms) untuk seluruh subtitle.
  - Simpan ulang ke `.srt`/`.vtt` atau kirim ke modul Converter untuk *mux/burn-in*.
- **FR-SUB-09 (P2):** Batch generate subtitle untuk banyak video sekaligus (integrasi dengan Job Queue).
- **FR-SUB-10 (P2):** Dukungan engine alternatif via trait backend (mis. `ort`/ONNX Runtime untuk model SenseVoice/Moonshine atau `candle`) tanpa mengubah antarmuka UI.

**Kriteria Penerimaan (Modul 4):**
- Berjalan **100% offline** setelah file model tersedia di perangkat.
- File output `.srt`/`.vtt` valid (format timestamp `HH:MM:SS,mmm` / `HH:MM:SS.mmm`, urutan monotonik, UTF-8 tanpa karakter rusak).
- Kegagalan inisialisasi GPU otomatis fallback ke CPU dengan pemberitahuan jelas kepada pengguna.

---

### 5.5 Modul 5 — Shell, Library, & Pengaturan

- **FR-SYS-01 (P0):** Navigasi sidebar terpadu: *Now Playing*, *Media Library/Files*, *Image Viewer*, *Radio & TV*, *Converter*, *Auto Subtitle*, dan *Settings*.
- **FR-SYS-02 (P0):** Tema Dark (default untuk kenyamanan menonton), Light, dan Follow System menggunakan token warna Slint.
- **FR-SYS-03 (P0):** Pintasan keyboard global & kontekstual (Space play/pause, F fullscreen, M mute, Panah seek/volume, `[`/`]` speed, dll.).
- **FR-SYS-04 (P1):** Pengaturan direktori default (output convert, cache thumbnail, penyimpanan model Whisper), manajemen cache, dan info versi/dependensi (`libmpv`, `ffmpeg`, backend Whisper).
- **FR-SYS-05 (P1):** Pemulihan state sederhana (volume terakhir, tema, halaman aktif, posisi jendela).
- **FR-SYS-06 (P2):** Pengingat/indikator proses latar belakang (ikon progress mini di sidebar jika Converter atau Auto Subtitle masih aktif saat pengguna sedang menonton video).

---

## 6. Rancangan UX & Tata Letak Antarmuka (Slint)

Seluruh perancangan, sistem desain, komponen, ikonografi, arsitektur `.slint`, dan verifikasi UI **WAJIB** mengikuti aturan pada [.agents/rules/design.md](.agents/rules/design.md).

### 6.1 Aturan Desain Wajib (Ringkasan Kepatuhan `.agents/rules/design.md`)
- **Brief Sebelum Kode:** Sebelum membuat kode UI pertama, siapkan brief visual spesifik (pengguna/tugas utama, konteks pemakaian, kepadatan, arah visual 1 kalimat non-generik, 1 elemen ciri khas, dan sketsa ASCII layar utama) dan minta persetujuan.
- **Sistem Desain (`ui/theme.slint`):** Dibuat sebelum layar pertama; seluruh warna (terang & gelap, kontras ≥ 4,5:1 teks biasa / ≥ 3:1 teks besar & ikon), huruf (maks 2 keluarga, 4 ukuran, 2–3 bobot, file font + lisensi disertakan), jarak (`4, 8, 12, 16, 24, 32 px`), radius (2–3 tingkat), bayangan (hanya menu/popup/dialog), dan durasi (`100–200 ms`) wajib berasal dari token.
- **Ikonografi & Anti-Slop:** Hanya menggunakan **Lucide** via `lucide-slint` (`@lucide`, warna selalu dari token, 2–3 ukuran dengan tebal garis seragam, `accessible-label` + tooltip untuk ikon tanpa teks). Dilarang memakai emoji, karakter Unicode ikon, simbol peluru (`•`, `●`, dll.), titik status berdenyut/pulse indikator "Live", nomor hiasan (`01`/`#01`), dan kartu bersarang.
- **Status & Proses:** Status ditulis sebagai kata ("Aktif", "Siaran langsung", "Gagal"); proses berjalan memakai `ProgressIndicator`/`Spinner` + keterangan singkat.
- **Empat Keadaan Layar Data:** Setiap layar daftar/data (Library, Radio & TV, Converter, Auto Subtitle, EPG) wajib memiliki keadaan **Kosong** (dengan tombol aksi), **Memuat**, **Gagal** (sebab + tombol coba lagi), dan **Berisi** (diuji 0, 1, hingga ribuan item via `ListView` + `ModelRc`/`VecModel`).
- **Teks & Aksesibilitas:** Seluruh teks UI memakai kata kerja yang jelas, dibungkus `@tr()`, teks rata kiri dan angka tabel rata kanan, serta seluruh alur utama dapat dioperasikan dengan keyboard.

### 6.2 Struktur Shell Utama
- **Sidebar Kiri (collapsible, lebar ±64px icon-only atau ±220px expanded):** navigasi modul utama + indikator background job aktif (Converter / Subtitle) memakai `ProgressIndicator`/`Spinner` dan keterangan singkat.
- **Area Konten Utama:** berganti sesuai modul aktif tanpa memutus playback audio/radio (mini bar pemutaran tetap tampil di bawah saat berpindah ke Converter/Subtitle/TV Guide).
- **Overlay OSD di Mode Video:** top bar (judul, tombol auto-subtitle, info codec/hwdec, always-on-top) dan bottom bar (seekbar, play/pause, prev/next, waktu, audio/sub track, speed, volume, fullscreen) dengan *auto-hide* saat fullscreen.
- **Ukuran Jendela Minimum:** `960 × 600` (disarankan default `1280 × 720`), tetap rapi pada skala DPI `100%–200%` dan teks panjang Bahasa Indonesia.

### 6.3 Alur Utama yang Harus Mulus (Zero-Friction)
1. **Putar Cepat:** Drag file ke jendela → langsung memutar sesuai tipe (video/audio/image/playlist).
2. **Video → Auto Subtitle → Nonton:** Klik tombol *"Buat subtitle"* di player → pilih bahasa & model → proses jalan di background (video tetap bisa ditonton/dijeda) → selesai → subtitle otomatis terpasang.
3. **Nonton/Lihat → Convert:** Dari file yang sedang dibuka → klik *"Konversi media"* → file langsung masuk ke tab Converter lengkap dengan metadata sumber.
4. **Radio/TV Multi-Task:** Putar stasiun radio → pindah ke tab Converter atau Image Viewer → radio tetap jalan lewat mini-player bar di bawah.

---

## 7. Kebutuhan Non-Fungsional (NFR)

| Kategori | Target / Ketentuan |
| --- | --- |
| **Performa Startup** | Cold start UI < 1,5 detik pada SSD modern (tanpa memuat model Whisper ke RAM di awal). |
| **Penggunaan RAM Idle** | Target < 120 MB saat idle (tanpa playback 4K dan tanpa model AI aktif). |
| **Pemutaran Video** | Mendukung 4K 60fps H.264/HEVC/AV1 dengan `hwdec` aktif tanpa frame drop UI. |
| **Responsivitas UI** | Seluruh I/O disk, jaringan, `ffprobe`/`ffmpeg`, dan inferensi Whisper berjalan di thread/task terpisah; UI Slint tidak boleh freeze > 100 ms. |
| **Keamanan** | Parser M3U/XMLTV aman memori (Rust) dengan batas ukuran file & timeout HTTP; argumen FFmpeg dipassing sebagai array (`Command::args`), bukan string shell untuk mencegah *command injection*. |
| **Privasi** | Tidak ada telemetri default dan tidak ada unggah media/audio ke server eksternal. |
| **Keandalan** | Penulisan output convert/subtitle ke file sementara lalu *atomic rename*; pembersihan proses child FFmpeg saat aplikasi ditutup. |
| **Lokalisasi** | Mendukung UTF-8 penuh (nama file, tag ID3, subtitle CJK/Arab/Indonesia); UI awal dalam Bahasa Indonesia atau Inggris (struktur string siap i18n). |
| **Lisensi & Distribusi** | Wajib audit kepatuhan sebelum rilis publik: **Slint** (GPLv3 / Royalty-Free / Commercial), **FFmpeg & libmpv** (LGPL vs GPL tergantung flag build — hindari mencampur build GPL dengan lisensi tertutup tanpa kepatuhan), **`whisper.cpp`** (MIT). |

---

## 8. Skema Penyimpanan Lokal (SQLite)

| Tabel | Kolom Utama | Kegunaan |
| --- | --- | --- |
| `media_history` | `id`, `path_or_url`, `media_type`, `title`, `last_position_ms`, `duration_ms`, `play_count`, `last_played_at` | Resume playback & daftar terakhir diputar |
| `playlists` | `id`, `name`, `kind` (`video`/`audio`/`mixed`), `created_at` | Daftar playlist lokal |
| `playlist_items` | `id`, `playlist_id`, `uri`, `title`, `order_index`, `duration_ms` | Isi & urutan playlist |
| `stream_sources` | `id`, `name`, `source_type` (`m3u`/`epg`), `url_or_path`, `user_agent`, `last_synced_at`, `auto_refresh` | Sumber IPTV/Radio & XMLTV |
| `channels` | `id`, `source_id`, `kind` (`tv`/`radio`), `name`, `group_name`, `stream_url`, `logo_url`, `tvg_id`, `is_favorite`, `status` | Katalog channel TV & Radio |
| `epg_programs` | `id`, `tvg_id`, `title`, `description`, `start_ts`, `end_ts` | Indeks jadwal acara TV |
| `convert_jobs` | `id`, `input_path`, `output_path`, `preset_id`, `ffmpeg_args_json`, `status`, `progress`, `error_log`, `created_at`, `finished_at` | Persistensi antrian & riwayat convert |
| `convert_presets` | `id`, `name`, `category` (`video`/`audio`/`image`), `params_json`, `is_builtin` | Preset bawaan & kustom |
| `subtitle_jobs` | `id`, `input_path`, `output_path`, `model_id`, `language`, `task`, `status`, `progress`, `error_log`, `created_at` | Riwayat & status job auto subtitle |
| `local_models` | `id`, `engine`, `name`, `file_path`, `size_bytes`, `sha256`, `installed_at` | Manajemen model AI lokal |
| `app_settings` | `key`, `value_json`, `updated_at` | Preferensi pengguna |

---

## 9. Struktur Direktori Proyek

Struktur awal wajib mengikuti konvensi [.agents/rules/design.md](.agents/rules/design.md) dan [.agents/rules/coding.md](.agents/rules/coding.md) (kompilasi Slint via `build.rs` dengan `lucide-slint`, pemisahan UI vs domain murni tanpa tipe Slint). Modul `domain/` dan `infra/` dapat dipisah menjadi Cargo workspace crates tersendiri bila kompleksitas sudah memerlukannya.

```text
media_player/
├── AGENTS.md                   # Entry point yang merujuk ke .agents/rules/
├── .agents/rules/
│   ├── design.md               # Aturan wajib desain UI & arsitektur Slint
│   └── coding.md               # Aturan wajib coding Rust + Slint & lint otomatis
├── PRD.md                      # Dokumen ini
├── docs/                       # ADR, brief desain, hasil spike, laporan QA & lisensi
├── plans/                      # Pemecahan rencana kerja (00–20)
├── Cargo.toml
├── clippy.toml
├── build.rs                    # slint-build + konfigurasi library @lucide (lucide-slint)
├── ui/
│   ├── main.slint              # Jendela utama dan susunan layar
│   ├── theme.slint             # Token warna, huruf, jarak, radius, durasi
│   ├── components/             # Komponen pakai ulang (Button, OSD, MiniPlayer, Dialog)
│   ├── views/                  # Satu file per layar (Player, ImageViewer, RadioTv, Converter, Subtitle, Settings)
│   └── assets/                 # Font (beserta lisensi), logo, gambar
├── src/
│   ├── main.rs                 # Inisialisasi, hook OpenGL mpv, dan penyambungan event loop
│   ├── app/                    # Penghubung callback UI (as_weak) ke domain
│   ├── domain/                 # Logika murni (tanpa tipe Slint):
│   │   ├── playback.rs         # Abstraksi & state playback
│   │   ├── image.rs            # Metadata, zoom/transform, slideshow
│   │   ├── stream.rs           # Parser M3U/M3U8, XMLTV EPG, filter/search
│   │   ├── convert.rs          # Builder perintah FFmpeg, preset, progress parser
│   │   └── subtitle.rs         # SRT/VTT/ASS, VAD/chunking, editor offset
│   └── infra/                  # Berkas, SQLite, jaringan, sidecar & FFI:
│       ├── mpv.rs              # Integrasi libmpv2
│       ├── image_decoder.rs    # image / jxl-rs / heic / rawloader
│       ├── http.rs             # reqwest client, ICY metadata, download model
│       ├── ffmpeg.rs           # Runner sidecar ffmpeg/ffprobe
│       ├── whisper.rs          # Integrasi whisper-rs & model manager
│       └── storage.rs          # SQLite migrations & repository
└── vendor/                     # (Opsional dev) binary ffmpeg/ffprobe & libmpv DLL (gitignored)
```

---

## 10. Roadmap Pengembangan & Milestones

```mermaid
flowchart LR
    F0["Fase 0\nSpike Slint + libmpv2"] --> F1["Fase 1\nMVP Video, Audio & Image"]
    F1 --> F2["Fase 2\nRadio, TV & EPG"]
    F2 --> F3["Fase 3\nMedia Converter"]
    F3 --> F4["Fase 4\nAuto Subtitle Local"]
    F4 --> F5["Fase 5\nPolish & Packaging"]
```

| Fase | Fokus Utama | Deliverable / Exit Criteria |
| --- | --- | --- |
| **Fase 0 — Technical Spike & Brief UI** | Validasi integrasi **Slint 1.19.x + `libmpv2`** di Windows + setup toolchain MSVC/CMake/FFmpeg/Whisper, **serta persetujuan Brief Desain & `ui/theme.slint`** sesuai [.agents/rules/design.md](.agents/rules/design.md). | Prototype kecil yang memutar video 4K60 dalam jendela Slint dengan overlay tombol transparan, resize & fullscreen mulus; `ui/theme.slint` & brief disetujui. |
| **Fase 1 — MVP Player** | Shell Slint, video/audio player (`libmpv2`), image viewer dasar, playlist, drag-and-drop, resume SQLite, tema Dark/Light. | Aplikasi bisa dipakai harian untuk video, musik, dan gambar. |
| **Fase 2 — Radio & TV** | Parser M3U/M3U8, kategori TV/Radio, favorit, auto-reconnect, ICY metadata, import & tampilan EPG XMLTV. | Playlist IPTV besar (≥ 5.000 channel) responsif dengan EPG Now/Next. |
| **Fase 3 — Media Converter** | Runner `ffprobe`/`ffmpeg` sidecar, remux/transcode, preset video/audio/image, queue persisten, progress & cancel aman. | Konversi batch berjalan stabil sambil player tetap aktif. |
| **Fase 4 — Auto Subtitle** | Model manager lokal, ekstraksi audio FFmpeg, `whisper-rs` (CPU/GPU fallback), ekspor `.srt`/`.vtt`, auto-load & editor subtitle dasar. | Generate subtitle offline end-to-end dan sinkron dengan video player. |
| **Fase 5 — Polish & Distribusi** | Optimalisasi RAM/CPU, shortcut kustom, audit lisensi, automated tests, bundling DLL/sidecar, installer Windows (NSIS/MSI/WiX). | Paket rilis v1.0 siap distribusi di mesin Windows bersih tanpa dependency manual. |

---

## 11. Metrik Keberhasilan (KPI)

- **Stabilitas playback:** tingkat crash < 0,1% per jam sesi pemutaran di dataset uji (MP4, MKV HEVC/AV1, FLAC, HEIC/JXL, HLS).
- **Cakupan format:** ≥ 98% file uji umum (video/audio/gambar) terbuka tanpa perlu codec pack eksternal.
- **Efisiensi converter:** tidak ada proses `ffmpeg` yatim saat cancel/exit; 100% file output yang berstatus *Completed* dapat diputar kembali oleh modul Player.
- **Kualitas & UX subtitle:** proses 100% offline dengan output `.srt`/`.vtt` lolos validasi parser; fallback CPU berjalan otomatis jika GPU gagal.
- **Responsivitas UI:** tidak ada freeze perceptible selama operasi streaming, batch convert, maupun inferensi subtitle.

### 11.1 Gerbang Verifikasi UI & Kode (Sesuai `.agents/rules/design.md` & `.agents/rules/coding.md`)
Setiap milestone UI/fitur baru belum dianggap selesai sebelum lulus:
1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test`
4. `slint-viewer --check ui/main.slint`
5. Tangkapan layar `slint-viewer --screenshot` pada tema terang & gelap serta ukuran jendela kecil & besar (ditinjau secara visual).
6. Uji alur utama hanya menggunakan keyboard.

---

## 12. Risiko Utama & Mitigasi

| Risiko | Dampak | Probabilitas | Mitigasi |
| --- | --- | --- | --- |
| **Konflik OpenGL/DPI/Fullscreen antara Slint & `libmpv2` di Windows** | Tinggi | Sedang | Wajib selesaikan Fase 0 (Technical Spike) sebelum membangun fitur lain; kunci satu backend grafis yang paling stabil. |
| **Kompleksitas build toolchain C/C++ di Windows (`libmpv`, `whisper-rs`, LLVM/CMake)** | Sedang | Tinggi | Gunakan FFmpeg sebagai **sidecar** (bukan `ffmpeg-next`), dokumentasikan skrip setup environment/vcpkg, dan pertimbangkan fitur Cargo terpisah (`--features gpu-cuda` / `gpu-vulkan`). |
| **Ukuran installer & distribusi binary bengkak (DLL + FFmpeg + Whisper + Model)** | Sedang | Tinggi | **Jangan** bundel file model Whisper di installer — unduh on-demand lewat Model Manager; pilih build FFmpeg minimal sesuai kebutuhan. |
| **Lisensi campuran (Slint + GPL FFmpeg/mpv)** | Tinggi | Sedang | Audit flag build FFmpeg/libmpv (LGPL vs GPL) dan tentukan skema lisensi aplikasi (open-source vs komersial) sejak awal. |
| **Performa lambat & panas saat Whisper jalan di CPU** | Sedang | Sedang | Tawarkan model quantized (`q5_0`/`q8_0`) dan `tiny`/`base`/`small` sebagai default CPU, batasi jumlah thread agar player tetap lancar, serta aktifkan deteksi GPU opsional. |
| **Kualitas subtitle / halusinasi pada audio hening atau berisik** | Sedang | Sedang | Gunakan VAD/filter diam sebelum inferensi dan sediakan editor teks/offset bawaan. |

---

## 13. Keputusan Awal (Telah Diputuskan)

Seluruh keputusan awal dicatat lengkap di [docs/keputusan-awal.md](docs/keputusan-awal.md):
1. **Model Lisensi Produk:** Open-source **GPLv3**.
2. **Strategi GPU Auto Subtitle v1:** **CPU + Vulkan** (dengan fallback otomatis ke CPU).
3. **Bahasa Antarmuka (UI):** **Bahasa Indonesia** terlebih dahulu, seluruh teks dibungkus `@tr()` agar siap i18n.
4. **Cakupan Image RAW & Profesional:** Format modern + RAW dasar + **PSD, EXR, dan HDR**.
5. **Distribusi `ffmpeg` & `libmpv`:** **Unduh otomatis** saat aplikasi pertama kali dibuka (installer ringan).
