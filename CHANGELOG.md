# Changelog

Seluruh perubahan penting pada **MPlay** dicatat pada berkas ini.

## [1.5.0] - 2026-12-30

### Ditambahkan
- **Cetak Terpadu & Pencarian Dokumen (`Plan 30`):** modal pratinjau & cetak (`Ctrl+P`) untuk **Penampil Gambar**, **Markdown/Teks**, dan **PDF** lengkap dengan pemilihan printer Windows, rentang halaman (`Semua`, `Halaman ini`, `Kustom`), `Urutan terbalik (Reverse order)`, orientasi, skala, margin, salinan, ekspor langsung **`Simpan ke PDF...`** pure-Rust, serta bilah pencarian teks (`Ctrl+F`, `F3`/`Shift+F3`, `Aa`, `Esc`) dengan indeksasi non-blocking dan kotak sorot presisi pada **PDF** & mode sumber mentah **Markdown**.
- **Dukungan Dual Bahasa Indonesia & Inggris (`Plan 31`):** pengaktifan Slint Bundled Translations (`i18n/en/LC_MESSAGES/media_player.po`, 656 entri `@tr(...)`), modul `domain::i18n`, penerjemahan teks dinamis & dialog OS di seluruh tab, dan pergantian bahasa langsung (`Indonesia` <-> `English`) tanpa restart.
- **Riwayat Gambar:** pencatatan otomatis berkas gambar (raster & SVG) yang berhasil dibuka ke database riwayat `Pustaka` lengkap dengan tampilan baris & filter `Gambar`.

### Diperbaiki
- **Zoom Halus & Anti-Panic Keluar Aplikasi:** optimasi zoom `Ctrl+Scroll` pada penampil Gambar, PDF, dan Markdown; pemfokusan otomatis bilah pencarian + `Ctrl+F`/`Ctrl+P`; perbaikan siklus referensi `Rc<AppState>` pada Slint `Timer` yang memicu panic saat keluar aplikasi; perbaikan `RefCell` borrow di render PDF; serta penyesuaian lebar khusus sidebar **Downloader** (`260px`) dan tombol ikon ringkas toolbar PDF/Markdown.

## [1.4.0] - 2026-12-27

### Ditambahkan
- **Tab `Downloader` Multi-Koneksi (`Plan 29`):** manajer unduhan HTTP/HTTPS multi-segmen paralel (`reqwest` dengan `timeout(None)` & `tcp_keepalive`), probe `HEAD`/`Range`, berkas `.mpart` + antrean/segmen persisten SQLite migrasi `v6`, batas kecepatan, jumlah unduhan bersamaan, filter kategori, pemulihan otomatis tugas terputus, integrasi Taskbar Progress & Toast Windows, serta dukungan pengunduhan video/stream web (`.m3u8` HLS, `.mpd` DASH, situs video) via `yt-dlp` dan fallback `ffmpeg`.
- **Ekstensi Chrome Manifest V3 (`MPlay Web Grabber`):** ekstensi siap pakai di `extensions/mplay-chrome-extension/` (juga dibundel di paket installer `{app}\chrome-extension`) dengan ikon resmi MPlay, Extension ID tetap (`ppjifkmfcpccmklleapkmgkjddnjnlkj`), detektor video multi-frame (`all_frames: true`) + sniffer `webRequest` + parser varian & durasi HLS/DASH, klasifikasi **`Video Utama`** vs **`Klip Pendek / Kemungkinan Iklan`** untuk halaman dengan banyak layer iklan, tangkap unduhan browser otomatis, menu klik-kanan, dan tombol putar/unduh langsung ke MPlay.
- **Jembatan Chrome ↔ MPlay & Wizard Pemasangan:** mode Chrome Native Messaging Host (`chrome-extension://` & `--chrome-native-host` yang berjalan sebelum logger agar `stdout` bersih, serta spawn proses GUI terpisah saat MPlay tertutup), auto-registrasi registry `HKCU` untuk Chrome/Edge/Brave (termasuk lewat flag `--register-chrome-host` di installer `mplay_setup.iss`), HTTP Loopback lokal bertoken (`127.0.0.1:47831`), dan tombol **`Pasang Ekstensi Chrome`** di tab `Downloader`.

### Diperbaiki
- **Resiliensi & Penanganan Error Unduhan:** menonaktifkan batas total request 30 detik bawaan `reqwest::blocking`, menambah auto-retry segmen dengan *exponential backoff* (hingga 4x) & resume `Range` single-stream, auto-fallback ke 1 koneksi saat `HTTP 403`/`429`/`503`, penerusan header `Origin`/`Cookie` serta `--continue --retries 15` untuk `yt-dlp`, pembaruan baris in-place di `ListView` agar tombol **Jeda** selalu responsif, perataan tombol aksi di ujung kanan, indikator progres persentase + `ProgressIndicator`, dan penghapusan berkas hasil/sementara dari disk saat klik **Hapus**.

## [1.3.0] - 2026-12-27

### Ditambahkan
- **Integrasi Windows Desktop (`Plan 25`):** dukungan *single-instance* Named Pipe dari Windows Explorer (`--enqueue` / argumen berkas), kontrol media OS & tombol multimedia keyboard (SMTC Windows 10/11 via `souvlaki`), System Tray native pada thread terpisah (`mplay-tray`) dengan opsi **Tutup ke System Tray**, notifikasi Toast saat konversi/transkripsi selesai, progres taskbar (`ITaskbarList3`) & Jump List Windows, penahan sleep layar saat pemutaran video, serta manajemen menu klik-kanan Explorer & bagian pengaturan Windows di tab `Pengaturan` dan installer Inno Setup (`mplay_setup.iss`).
- **Redesain Navigasi `Radio & TV` 3 Panel (`Plan 28`):** tata letak 3 panel (`Sumber & Grup` di kiri, `Daftar Saluran` di tengah, `Split Preview TV + EPG` yang dapat ditutup-buka di kanan), tombol **`Muat Siaran Publik`** satu klik dari `iptv-org` (TV Indonesia & Publik) serta `Radio Browser` (Radio Indonesia & Dunia), *Channel Drawer* di samping kanan layar `Sedang Diputar` yang tetap tampil saat buffering/ganti saluran dan otomatis menggulir daftar ke saluran aktif, aksi edit/hapus saluran dan hapus sumber individual, serta navigasi keyboard penuh (`Ctrl+F`, panah, `Enter`, `Delete`, `F`, `Alt+Up`/`Alt+Down`).
- **Peta Jalan Plan Baru & Aturan Proyek:** dokumentasi rencana ekspansi (`Plan 24` Glosarium & Dual Subtitle, `Plan 25` Windows Desktop, `Plan 26` Asisten LLM Lokal, `Plan 27` Image Generator Lokal Vulkan, dan `Plan 28` Redesain Radio & TV) beserta aturan pelacakan plan di `AGENTS.md` dan `plans/00.plan00-indeks_roadmap.md`.

## [1.2.7] - 2026-12-27

### Ditambahkan
- **Pemisahan Pengaturan Backend, Transkripsi & Translasi (`Subtitle Studio`):** memisahkan panel menjadi **Pengaturan Backend** (beserta banner status perangkat keras aktif di bagian atas), **Pengaturan Transkripsi** (aktif hanya saat media dipilih, dengan centang `Translasi hasil transkripsi`), dan **Pengaturan Translasi** (aktif saat centang translasi atau menerjemahkan file SRT/VTT) beserta perataan vertikal rapat (`alignment: start`).
- **Dropdown Model 2 Baris (`ModelSelector`) & Kategori Model:** menampilkan judul singkat, status `Terpasang`/`Belum`, dan deskripsi peran 2 baris tanpa terpotong, plus penanda kategori `Transkripsi` vs `Translasi` di dialog `Kelola model transkripsi & translasi`.
- **Katalog 99+ Bahasa & Model Baru:** menambahkan `kotoba-whisper-v2.0-q5_0` (khusus Jepang) dan `large-v3-q5_0` (akurasi penuh multi-bahasa), serta daftar 99 bahasa `whisper.cpp` (termasuk Indonesia, Jawa, Sunda, Melayu, Thailand, Vietnam, Tagalog, Kanton) yang otomatis menyesuaikan kemampuan model terpilih dan terhubung ke `Bahasa Sumber` / `Bahasa Translasi`.
- **Simpan Ganda & Anti-Timpa Berkas:** hasil transkrip asli (`<nama>.srt`) dan hasil translasi (`<nama>.<target>.srt`) otomatis disimpan sebagai 2 berkas terpisah dalam folder tanpa pernah menimpa berkas yang sudah ada (`(1)`, `(2)`, dst.).
- **Status `Sedang dipasang` & Verifikasi Cepat:** menghitung SHA-256 langsung saat streaming unduhan baru sehingga model multi-GB tidak dibaca ulang dari disk setelah 100%, disertai indikator status `Sedang dipasang`.

### Diperbaiki
- **Kualitas Transkripsi & Translasi Bahasa Jepang (`SNOS-528`):** memakai `-mc 0 -sns` dan `prompt` UTF-8 pada Whisper bahasa Jepang, penguatan audio *noise-gated* di `SpeechEnvelope` agar jeda hening tidak ikut terangkat, pemangkasan pengulangan frasa STT di dalam satu cue, prioritas model multi-bahasa saat startup, deteksi otomatis aksara Jepang/Korea, konteks antar-batch LLM, serta deteksi & *retry* otomatis untuk bocoran karakter Kanji/Hanzi dan tag `[...]` pada hasil translasi.

## [1.2.6] - 2026-12-27

### Ditambahkan
- **Pengaturan Durasi Segmen Transkripsi Dinamis (`Segmen`):** kolom input angka pada panel `Pengaturan transkripsi` (default `90` detik, tersimpan otomatis ke pengaturan; isi `0` untuk proses utuh) dengan pembaruan status perangkat keras langsung dan pemotongan lembah hening yang menyesuaikan skala segmen.

### Diperbaiki
- **Akurasi & Timing Transkripsi Audio Dialog Pelan / Bahasa Jepang:** menambahkan filter frekuensi suara manusia (`85–7600 Hz`), pemotongan segmen di titik paling hening (`split_wav_16k_mono_chunks_smart`), penguatan volume adaptif ke `-15 dBFS` dengan soft limiter serta pemangkasan jeda hening cue (`SpeechEnvelope`), melepas `--vad` internal `whisper.cpp` yang merentangkan timestamp, meningkatkan parameter decoding `Fast`/`Accurate`, dan menyaring halusinasi Jepang/Korea.
- **Anti-Loop & Reliabilitas Terjemahan Lokal (`llama-server`):** mengaktifkan DRY sampling (`--dry-multiplier`), penalti pengulangan, `max_tokens` dinamis, batch 6 segmen agar indeks tetap sinkron, serta deteksi loop kata dan *retry* satuan untuk cue yang bermasalah atau tertinggal.

## [1.2.5] - 2026-12-26

### Ditambahkan
- **Terjemahkan Subtitle yang Sudah Ada di `Subtitle Studio`:** tombol **`Terjemahkan ke ID`** (beserta pilihan **`Gaya`**) untuk langsung menerjemahkan berkas `.srt`/`.vtt`/`.ass` yang dibuka lewat **`Buka SRT/VTT`** memakai `llama-server` + model `.gguf` tanpa video atau transkripsi Whisper ulang, dengan pratinjau *live* per batch dan output otomatis non-destruktif `<nama>.id.<ext>`.

### Diperbaiki
- **Rendering Subtitle `libmpv` pada Konteks OpenGL Windows:** memilih konteks Desktop OpenGL (`BackendSelector::new().require_opengl()`) agar `libplacebo` pada `libmpv_render` tidak terkena error `GL_INVALID_ENUM` yang membatalkan kompilasi shader overlay subtitle di `GLES 3.2`.
- **Panic `RefCell` Saat Memuat Subtitle Eksternal:** memutus pinjaman sementara `RefCell` sebelum memanggil `notify_status` di `video_settings.rs` (`add_subtitle_path` dan `send_or_warn`).

## [1.2.4] - 2026-12-26

### Ditambahkan
- **Tombol Muat Subtitle di Bar Kontrol Pemutar:** ikon `Captions` tepat di sebelah kiri dropdown kecepatan pemutaran (`1.0x`) pada bar kontrol bawah dan OSD layar penuh untuk memilih berkas subtitle dengan nama berbeda dari video.
- **Drag-and-Drop Subtitle ke Pemutar Video:** menyeret berkas `.srt`/`.vtt`/`.ass`/`.ssa`/`.sub`/`.idx` ke jendela saat video diputar langsung memuat dan mengaktifkan subtitle tersebut.

### Diperbaiki
- **Auto-Load Subtitle Lokal pada `libmpv`:** mengaktifkan `sub-auto=fuzzy`, visibilitas subtitle, reset `sid=auto` saat membuka video baru, serta pemindaian fallback subtitle sefolder agar `.srt` dengan nama sama maupun varian imbuhan selalu termuat dan tampil.

## [1.2.3] - 2026-12-26

### Ditambahkan
- **Mode `Terjemahkan ke ID` Lokal di `Subtitle Studio`:** terjemahan otomatis ke Bahasa Indonesia 100% offline memakai engine `llama-server.exe` (`ggml-org/llama.cpp` `b13718` Vulkan/CPU otomatis sesuai GPU) dan model `Qwen2.5-3B-Instruct-abliterated` (`Q4_K_M`, ~1,8 GB) di dialog **`Kelola model`** (plus impor `.gguf` lokal).
- **4 Pilihan Gaya Terjemahan (`Gaya`):** `Kasual (aku/kamu)`, `Santai (gue/lo)`, `Formal (saya/Anda)`, dan `Apa adanya (tanpa filter)` dengan eksekusi bergantian (Whisper selesai dan melepaskan VRAM sebelum `llama-server` dimuat) serta pratinjau live per batch.
- **Diagnostik `Engine Terjemahan`:** status kesiapan GPU/CPU `llama-server.exe` ditampilkan di tab `Pengaturan` → **`Tentang & Diagnostik`**.

## [1.2.2] - 2026-12-26

### Ditambahkan
- **Deteksi & Unduh Otomatis Sidecar Whisper Vulkan (`AMD / NVIDIA / Intel`):** dialog **`Unduh / Kelola Engine`** otomatis mendeteksi GPU host (memprioritaskan GPU diskrit di atas adapter virtual/iGPU), mengunduh paket `whisper-vulkan-b5907-win64.zip` (`ggml-vulkan.dll`, `whisper-cli.exe`, `whisper-server.exe`, seluruh varian CPU x64) yang dikompilasi dari `ggml-org/whisper.cpp` `b5907` untuk GPU fisik atau paket CPU-only jika tanpa GPU, mendeteksi instalasi CPU-only yang perlu upgrade ke Vulkan, membersihkan DLL lama saat ekstrak, serta langsung memperbarui banner hardware `Subtitle Studio`.
- **Fitur Update Aplikasi MPlay Otomatis:** bagian **`Tentang & Diagnostik`** di tab `Pengaturan` kini memeriksa rilis terbaru GitHub (`Periksa Update`), mengunduh installer Windows x64 dengan progres dan verifikasi SHA-256 (`Unduh Update`), serta meluncurkan installer dengan **`Pasang & Mulai Ulang`**.

## [1.2.1] - 2026-12-26

### Ditambahkan
- **Transkripsi Paralel `whisper-server` + Silero VAD + Progres per-Tab:** dukungan worker pool `whisper-server.exe`, deteksi segmen hening PCM WAV + VAD, indikator progres terpisah per tab, serta editor segmen multi-baris di `Subtitle Studio`.

## [1.2.0] - 2026-12-25

### Ditambahkan
- **Tab YouTube Explorer (`YouTube`)**: penjelajah YouTube native Slint (*Dek Studio Matte*) + sidecar `yt-dlp` + pemutar `libmpv2` tanpa `wry`, lengkap dengan pencarian bertahap (*lazy pagination*), pembacaan metadata URL/playlist, pemilih kualitas (`Otomatis 1080p` s.d. `360p` dan `Audio saja`), putar video **Mini PiP langsung di tab `YouTube`**, mode **Audio-Only** di bar transport bawah, unduhan **Video MP4 / Audio M4A / Audio MP3** ke folder lokal, langganan channel favorit lokal via Atom **RSS** (`youtube_channels` & `youtube_feed_cache` pada migrasi SQLite `v4`) dengan *lazy loading* >15 video, serta *viewport lazy loading* thumbnail paralel 4 worker + dekode PNG/WebP/JPEG RGBA8.
- **Katalog Engine `yt-dlp` di Pengaturan**: penambahan `EngineKind::YtDlp` di `Unduh Awal & Komponen Engine Runtime` (unduh otomatis terverifikasi SHA-256, pilih manual, serta tombol update mandiri) dan status diagnostik di `Pengaturan`.
- **Integrasi Klik Kanan `Open With` Windows**: asosiasi registry per-pengguna (`HKCU\Software\Classes`) untuk seluruh ekstensi media/dokumen yang didukung pada installer Inno Setup (`mplay_setup.iss`) sekaligus tombol **`Daftarkan ke Open With`** di tab `Pengaturan` (`win_open_with.rs`).

### Diperbaiki
- **Indikator Loading Stream & Thumbnail**: overlay loading di `PipOverlay`, rel atas `MiniPlayer`, status tab `YouTube`, serta perbaikan fallback/dekode thumbnail YouTube agar tampil menyeluruh.
- **Fullscreen dari Mode Maximize Windows**: melepas `WS_MAXIMIZE` sementara saat transisi ke `Fullscreen::Borderless` dan memulihkannya saat keluar fullscreen agar taskbar Windows tidak menimpa bagian bawah video.

## [1.1.0] - 2026-12-25

### Ditambahkan
- **Penampil Dokumen Markdown & Teks (`Markdown`)**: dukungan read-only untuk `.md`, `.markdown`, dan `.txt` lengkap dengan multi-tab di bagian bawah, panel Outline kiri, pencarian teks (`Ctrl+F`), zoom + `Ctrl+Scroll` dengan penyusutan margin kiri-kanan hingga batas minimal `50px`, baris jarak `1.5`, rendering tabel GFM tersambung, formula matematika LaTeX (`$...$`, `$$...$$`, `\[...\]`, ` ```math `) via SVG/Unicode pure-Rust, diagram Mermaid/SVG, gambar lokal & eksternal opt-in, serta tombol salin kode/formula/dokumen.
- **Multi-Tab Dokumen PDF (`PDF`)**: bilah tab di bawah kanvas dengan tombol tutup per tab dan pintasan perpindahan tab.
- **Picture-in-Picture (PiP) Mengambang**: overlay OpenGL FBO video/streaming yang dapat digeser saat membuka tab lain, dilengkapi pengaturan aktif/nonaktif di `Pengaturan`.
- **Dukungan Gambar `.psd`**: decoder Adobe Photoshop `.psd` pure-Rust (`zune-psd`) dengan fallback FFmpeg.
- **Unduh Awal Engine Runtime & Rilis Otomatis CI**: modal `EngineSetupDialog` dua kolom untuk mengunduh/memilih `libmpv`, `ffmpeg`, dan `whisper-cli`, ikon aplikasi Windows tersemat pada `.exe`, serta workflow GitHub Actions (`.github/workflows/release.yml`) untuk build `--release` dan packaging installer Windows x64 otomatis per tag rilis.

### Diperbaiki
- Penyesuaian label aksi tab `Pustaka` sesuai jenis media (`Putar`, `Dengarkan`, `Lihat`, `Buka`, `Baca`).

## [1.0.0] - 2026-12-24

### Ditambahkan
- **Pemutar Video (`Sedang Diputar`)**: integrasi OpenGL `libmpv2`, `hwdec` otomatis (`auto-safe`/`d3d11va`/`nvdec`/`no`), kontrol P0/P1, OSD auto-hide, penanda resume SQLite, loop A–B, penyesuaian visual (brightness/contrast/saturation/gamma), rotasi, dan screenshot `PNG`/`JPEG`.
- **Pemutar Audio, Antrian & Equalizer**: pemutaran lossless/lossy, ekstraksi metadata & cover art folder, antrian putar persisten dengan shuffle/repeat/reorder, serta equalizer grafis 10-band real-time via filter `lavfi` dengan preset.
- **Penampil Gambar (`Penampil Gambar`)**: decoding pure-Rust untuk JPG, PNG, WebP, GIF, BMP, TIFF, ICO, HDR, EXR, AVIF, JXL, dan SVG dasar; navigasi folder + filmstrip dengan tooltip; zoom/pan, rotasi 90°, balik horizontal/vertikal, slideshow, dan panel metadata EXIF.
- **Penampil Dokumen PDF (`PDF`)**: renderer pure-Rust berbasis `hayro` (tanpa sidecar biner), worker persisten dengan `RenderCache`, mode halaman tunggal & mode **Gulir** berkelanjutan (`ListView`), navigasi halaman kiri yang dapat disembunyikan, zoom `Ctrl + Scroll`, putar kiri/kanan, dukungan sandi PDF terenkripsi, panel informasi dokumen, dan resume halaman di SQLite.
- **Radio & TV Streaming + EPG (`Radio & TV`)**: parser M3U/M3U8 & XMLTV streaming, filter/pencarian untuk 5.000+ saluran (`ListView`), grup saluran, favorit, deteksi cepat status saluran berprogres (`Diperiksa n/total`) + filter status (`Aktif`/`Gagal`/`Offline`/`Belum dicek`), cache logo aman, reconnect otomatis, serta EPG Now/Next dan jadwal harian.
- **Media Converter (`Konverter`)**: batch konversi video, audio, dan gambar berbasis sidecar `ffprobe`/`ffmpeg` + decoder gambar native, split button `Tambah File` / `Tambah Folder`, preset per jenis media, pengaturan folder output, kebijakan konflik berkas (`Lewati`, `Ganti nama`, `Timpa`), penulisan `.part` + *atomic rename*, antrian persisten SQLite, serta pembatalan bersih tanpa proses yatim.
- **Subtitle Studio (`Subtitle Studio`)**: pratinjau video independen `libmpv`, ekstraksi WAV 16kHz & deteksi puncak waveform nyata, model manager Whisper dengan verifikasi SHA-256, transkripsi streaming per potongan 2 menit (CPU & fallback GPU), editor segmen + timeline visual drag/resize dengan undo/redo, serta simpan `.srt`/`.vtt`/`.ass`/`.txt`.
- **Pustaka (`Pustaka`) & Pengaturan (`Pengaturan`)**: riwayat tonton/baca lintas media (Video, Audio, Gambar, Stream, PDF), kelola playlist, tema terang/gelap/ikuti sistem dengan palet *Dek Studio Matte* (`rounded 8px` frameless window), konfigurasi `hwdec`/folder default/thread, tabel pintasan keyboard kontekstual, dan diagnostik komponen.
- **Audit QA, Lisensi & Packaging v1.0**: laporan QA & benchmark ([docs/laporan-qa-v1.md](docs/laporan-qa-v1.md)), audit kepatuhan lisensi ([docs/audit-lisensi.md](docs/audit-lisensi.md)), daftar lisensi pihak ketiga ([THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)), dan skrip packaging Windows x64 (`packaging/`).
