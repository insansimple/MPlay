# Hasil Spike Teknis — Slint `1.19.1` + `libmpv2`

- **Tanggal:** 23 Desember 2026
- **Status:** Build, linking MSVC, dan desain lifecycle terverifikasi; **uji pemutaran interaktif 1080p/4K60 menunggu dijalankan langsung oleh pengguna** pada berkas video nyata.
- **Prototipe:** [examples/spike_mpv.rs](../examples/spike_mpv.rs)

---

## 1. Backend Grafis & Konfigurasi Terpilih

| Komponen | Pilihan | Catatan Teknis |
| --- | --- | --- |
| UI & Renderer | `slint = "1.19.1"` (fitur default: `renderer-femtovg` + OpenGL) | Memberikan `GraphicsAPI::NativeOpenGL` pada `Window::set_rendering_notifier`. |
| Wrapper `libmpv` | `libmpv2 = "7.0.1"` + `libmpv2-sys = "4.0.1"` | `libmpv2-sys` menyertakan `pregenerated_bindings.rs` sehingga **tidak membutuhkan `clang`/`llvm-config`** selama fitur `use-bindgen` tidak diaktifkan. |
| Binary Windows Dev | `shinchiro/mpv-winbuild-cmake` tag `20261210` | Disimpan di `vendor/mpv/` (gitignored). `mpv.lib` (206 export) dibuat dari `libmpv-2.dll` menggunakan `dumpbin.exe` + `lib.exe` MSVC (lihat [vendor/README.md](../vendor/README.md)). |
| Integrasi Link | `build.rs` membaca `LIBMPV_DIR` / fallback `vendor/mpv` | Emit `cargo:rustc-link-search=native=...` hanya jika `mpv.lib` atau `libmpv.dll.a` tersedia. |

---

## 2. Fakta Siklus Render (Terverifikasi dari Sumber `i-slint-renderer-femtovg-1.19.1`)

1. **`RenderingSetup`**: Slint memberikan `GraphicsAPI::NativeOpenGL { get_proc_address }` secara sinkron; aman untuk memanggil `Mpv::with_initializer` + `create_render_context`.
2. **`BeforeRendering`**: FemtoVG sudah melakukan `clear_rect` dan `flush_to_output` *sebelum* memanggil `BeforeRendering`, sehingga frame video yang digambar `libmpv` ke FBO `0` **tidak** tertimpa background jendela solid — overlay bar semi-transparan di atas video dapat terkomposisi langsung di GPU.
3. **`AfterRendering`**: cocok untuk memanggil `render_context.report_swap()` secara konsisten setelah frame selesai digambar.
4. **`RenderingTeardown`**: dipanggil sebelum konteks OpenGL dihancurkan; **wajib** men-drop `RenderContext` terlebih dulu saat konteks GL masih aktif, baru men-drop `Mpv`.
5. **Wakeup thread-safe**: `render_context.set_update_callback` memanggil `slint::invoke_from_event_loop` dengan `Weak<SpikeWindow>` → `win.window().request_redraw()`.

---

## 3. Batas `unsafe` Minimal (Perlu Persetujuan Ulang saat Masuk `src/` di Plan 06)

`Cargo.toml` tetap menegakkan `unsafe_code = "deny"` untuk seluruh `src/`. Di `examples/spike_mpv.rs`, `unsafe` diisolasi hanya di dua titik:
1. **`gl_bridge::with_gpa` & `gl_bridge::lookup`**: meneruskan `&dyn Fn(&CStr) -> *const c_void` milik Slint ke function pointer `fn(&(), &str) -> *mut c_void` milik `libmpv2::render::OpenGLInitParams` secara sinkron selama `create_render_context`. Dijamin bebas dangling pointer lewat enclosing stack frame dan `ResetGuard` (`Drop` membersihkan thread-local slot bahkan saat panic).
2. **`mpv_ref: &'static Mpv`**: meminjam `Box<Mpv>` agar `RenderContext<'static>` dapat disimpan satu struct dengan `Mpv`. Dijamin aman karena `MpvState::teardown()` dan `Drop` selalu men-drop `render_ctx` sebelum `mpv`.

---

## 4. Temuan Risiko Penting untuk Plan 06 (Distribusi Unduh Otomatis)

Karena **Keputusan #5** ([docs/keputusan-awal.md](keputusan-awal.md)) menetapkan `libmpv-2.dll` diunduh otomatis saat aplikasi pertama kali dibuka:
- Linking standar `cargo:rustc-link-lib=mpv` membuat **OS loader Windows menolak membuka `media_player.exe`** jika `libmpv-2.dll` belum ada di `PATH` atau folder aplikasi.
- **Mitigasi wajib di Plan 06** (pilih salah satu):
  1. Flag linker MSVC **`/DELAYLOAD:libmpv-2.dll`** + `delayimp.lib`, sehingga aplikasi tetap bisa terbuka, menampilkan dialog unduh awal, dan hanya memuat `libmpv-2.dll` setelah file selesai diunduh & diverifikasi.
  2. Atau memuat simbol `libmpv-2.dll` secara dinamis memakai `libloading` / wrapper tipis tanpa hard import lib.

---

## 5. Status Pengujian

### Sudah Terverifikasi Otomatis
- Download & ekstraksi `mpv-dev-x86_64-20261210-git-afd386480c.7z` (`30,66 MB`) ke `vendor/mpv/`.
- Pembuatan `vendor/mpv/mpv.lib` (`206` export, `53.680` byte) via MSVC `dumpbin.exe` + `lib.exe`.
- Reproduksi instruksi [vendor/README.md](../vendor/README.md) dari awal di folder temp: lulus (`206` export, `53.680` byte).
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo build --example spike_mpv` (debug & `--release`, 0 warning).
- `examples/spike_mpv.rs` memakai `#[edition = "1.19"]` pada `slint::slint!`.
- **Lingkungan uji:** Windows x64, **Intel(R) UHD Graphics 620** (driver `30.0.101.1122`), 2 monitor (`1920×1080` primer & `1536×864`), DPI `100%`.

#### Benchmark Nyata `video_samples/4k Video.mp4` (`3840×2160 59.94fps H.264`, `--release`, 9s)

| Mode `SPIKE_HWDEC` | `hwdec-current` | Peak RAM | CPU (`9s`) | Laju Drop Frame |
| --- | --- | --- | --- | --- |
| `auto-safe` (default PRD) | `d3d11va-copy` | `361,8 MB` | `4,58s` | **~51 fps dropped** (283 di `5,5s`) |
| `dxva2-copy` | `dxva2-copy` | `570,3 MB` | `10,09s` | **~28 fps dropped** (166 di `5,6s`) |
| `d3d11va` | `no` (fallback SW) | `471,6 MB` | `19,69s` | **~0,5–1 fps dropped** (8 di `3,7s`) |
| `dxva2` | `no` (fallback SW) | `471,4 MB` | `28,59s` | **~1 fps dropped** (16 di `5,9s`) |
| `no` | `no` (SW murni) | `470,9 MB` | `27,66s` | **~0,6 fps dropped** (11 di `5,8s`) |

#### Benchmark Nyata `video_samples/Video.mp4` (`854×480 24fps AV1`, debug, 10s)
- `hwdec-current=no` (Intel UHD 620 belum memiliki decoder HW AV1), **Peak RAM `144,5 MB`**, **CPU `3,14s/10s`**, **`dropped=1` konstan** (`CloseMainWindow=True`, `ExitCode=0`).

#### Kasus Error & Penutupan Bersih
- Path tidak ditemukan (`tidak_ada_xyz.mp4`, 3s): **RAM `101,7 MB`**, tanpa crash, `ExitCode=0`.
- Berkas korup (64 byte acak, 3s): **RAM `103,0 MB`**, tanpa crash, `ExitCode=0`.

### Temuan Kritis `hwdec` & Fullscreen untuk Plan 06/07
- Renderer Slint FemtoVG di Windows memakai **WGL OpenGL** (bukan D3D11/ANGLE EGL), sehingga `d3d11va` / `dxva2` zero-copy tidak aktif di Intel UHD 620 dan fallback `d3d11va-copy` / `dxva2-copy` mengalami bottleneck besar pada 4K 60fps.
- **Implikasi Plan 06:** Jangan hanya mengandalkan `hwdec=auto-safe`; wajib menyediakan opsi `Off (Software)` & peringatan/deteksi drop-rate, serta mengevaluasi opsi zero-copy D3D11/ANGLE atau fallback otomatis ke software saat copy-back drop tinggi di iGPU.
- **Temuan visual fullscreen (terkonfirmasi pengguna):** saat toggle fullscreen, jendela sempat berubah warna menyerupai frame Windows 7/10 klasik selama transisi singkat. Penyebabnya ada di `winit-0.30.13` (`window_state.rs`): `set_fullscreen` mencabut/memasang ulang `WS_OVERLAPPEDWINDOW` / `WS_CAPTION` / `WS_SIZEBOX` lalu memanggil `SetWindowPos(..., SWP_FRAMECHANGED)`, sehingga selama 1–2 frame DWM & swapchain OpenGL sempat merender *non-client area* klasik sebelum frame gelap berikutnya di-swap.
- **Mitigasi Plan 07:** terapkan *dark mode* DWM (`DWMWA_USE_IMMERSIVE_DARK_MODE`) & brush latar gelap pada jendela, pertimbangkan `DWMWA_TRANSITIONS_FORCEDISABLED` sementara saat toggle fullscreen, atau transisi borderless terkendali yang memicu `request_redraw()` segera.

### Perlu Pengujian / Konfirmasi Visual Pengguna (Windows 10/11)
Jalankan dari PowerShell root proyek (coba dengan `$env:SPIKE_HWDEC="no"` vs `"auto-safe"` untuk merasakan perbedaannya):
```powershell
$env:PATH = "$PWD\vendor\mpv;$env:PATH"
$env:SPIKE_HWDEC = "no"
cargo run --release --example spike_mpv -- "$PWD\video_samples\4k Video.mp4"
```
Daftar cek yang masih perlu dikonfirmasi sebelum seluruh checkbox Plan 03 ditutup (sesuai aturan **Gerbang Progres Plan** di [AGENTS.md](../AGENTS.md)):
- [ ] Pemutaran visual **`4k Video.mp4`** (`3840×2160 59.94fps H.264`) dan **`Video.mp4`** (AV1) tanpa *screen tearing*/*flicker*/freeze; konfirmasi apakah ada sampel **HEVC** & cek angka GPU % di Task Manager.
- [ ] Toggle Play/Pause (`Space`) & Seek ±10s (`Left`/`Right`) saat frame terus dirender.
- [ ] Resize jendela terus-menerus & fullscreen toggle (`F`) ≥ 10x bolak-balik.
- [ ] Skala DPI Windows `100%`, `125%`, `150%`, `200%` dan perpindahan jendela antara monitor `1920×1080` & `1536×864`.
