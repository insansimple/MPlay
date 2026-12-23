# Direktori `vendor/` (Development Only)

Isi direktori ini **tidak** di-commit ke Git (lihat `.gitignore`).

Pada rilis akhir v1.0, binary `ffmpeg`, `ffprobe`, dan `libmpv` akan diunduh otomatis saat aplikasi pertama kali dibuka (lihat [docs/keputusan-awal.md](../docs/keputusan-awal.md)).

## 1. Setup `libmpv` (Windows x64 — Plan 03 / Plan 06)

Unduh build dev resmi dari `shinchiro/mpv-winbuild-cmake` (contoh tag `20261210`):

```powershell
$mpvDir = "vendor\mpv"
New-Item -ItemType Directory -Force -Path $mpvDir | Out-Null
curl.exe -fL -o "$mpvDir\mpv-dev.7z" "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z"
tar.exe -xf "$mpvDir\mpv-dev.7z" -C $mpvDir
Remove-Item "$mpvDir\mpv-dev.7z" -Force
```

Karena toolchain Rust di proyek ini memakai **MSVC** (`x86_64-pc-windows-msvc`), buat `mpv.lib` dari `libmpv-2.dll` memakai `dumpbin.exe` dan `lib.exe` bawaan Visual Studio 2022:

```powershell
$vsPath = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$vcBin = (Get-ChildItem "$vsPath\VC\Tools\MSVC" -Recurse -Filter "dumpbin.exe" | Where-Object { $_.FullName -match 'Hostx64\\x64\\dumpbin.exe' } | Select-Object -First 1).DirectoryName
$exports = & "$vcBin\dumpbin.exe" /exports "$mpvDir\libmpv-2.dll" | ForEach-Object { if ($_ -match '^\s*\d+\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]+\s+(\S+)') { "    $($Matches[1])" } }
@("LIBRARY libmpv-2.dll", "EXPORTS") + $exports | Set-Content "$mpvDir\mpv.def" -Encoding ASCII
& "$vcBin\lib.exe" /nologo /machine:x64 "/def:$mpvDir\mpv.def" "/out:$mpvDir\mpv.lib"
```

Atur lokasi khusus lewat env var `LIBMPV_DIR` jika tidak ditaruh di `vendor/mpv/`. `build.rs` otomatis membaca `LIBMPV_DIR` atau fallback ke `vendor/mpv/`.

Saat menjalankan spike (`examples/spike_mpv.rs`), pastikan `vendor\mpv` ada di `PATH` agar Windows menemukan `libmpv-2.dll`:

```powershell
$env:PATH = "$PWD\vendor\mpv;$env:PATH"
cargo run --example spike_mpv -- "D:\path\ke\video.mp4"
```

## 2. Setup `ffmpeg` (Windows x64 — Plan 14 / Plan 17)

Tempatkan `ffmpeg.exe` dan `ffprobe.exe` di `vendor/ffmpeg/`.

Pastikan versi build yang dipakai mematuhi lisensi GPLv3 proyek.
