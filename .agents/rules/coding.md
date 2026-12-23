---
description: Aturan wajib coding Rust + Slint (ukuran & modularitas, kualitas, tes, dan penegakan lint otomatis) untuk proyek ini.
trigger: always_on
---

# Aturan Coding Rust + Slint (`coding`)

Aturan ini wajib untuk AI agent. "HARUS" dan "DILARANG" tidak boleh ditawar. Aturan tampilan dan verifikasi UI ada di `AGENTS.md`.

## Ukuran dan modularitas

- Satu file maksimal 500 baris (`.rs` dan `.slint`), termasuk komentar dan tes. Mulai pertimbangkan memecah di 350 baris. Jika benar-benar tidak bisa dipecah (tabel data, kode hasil generator), tulis alasannya di baris pertama file.
- Fungsi idealnya di bawah 50 baris dan melakukan satu hal. Lebih dari 4 parameter: pertimbangkan `struct`. Sarang blok maksimal 3 tingkat; gunakan early return, `?`, atau `let else`.
- Pecah berdasarkan fitur dan tanggung jawab, bukan sekadar memotong baris. DILARANG membuat file `part1.rs`, `utils.rs`, atau `helpers.rs` sebagai tempat buangan.
- Ketergantungan satu arah: `app` memakai `domain`; `infra` mengimplementasikan trait milik `domain`; `domain` tidak mengenal `app`, `infra`, atau Slint.
- Item bersifat privat secara bawaan. Buka dengan `pub(crate)` atau `pub` hanya jika perlu.
- Komponen Slint menerima data lewat `in property` dan melaporkan aksi lewat `callback`. Komponen dasar tidak membaca state global aplikasi.

## Kualitas

- Nama menjelaskan maksud. Kode dan komentar memakai satu bahasa secara konsisten; istilah domain mengikuti istilah pengguna.
- Komentar menjelaskan alasan, bukan mengulang kode. DILARANG meninggalkan kode mati yang dikomentari, `todo!()`, `dbg!`, atau `println!` untuk debugging.
- Galat domain memakai tipe `enum` (misalnya dengan `thiserror`). `anyhow` hanya di lapisan aplikasi. Galat DILARANG diabaikan dengan `let _ =` tanpa alasan.
- Jadikan keadaan tidak valid mustahil lewat `enum` dan newtype, bukan kumpulan `bool` atau `String`.
- Hindari `clone()` hanya untuk meredam borrow checker.
- `unsafe` DILARANG tanpa persetujuan dan komentar `// SAFETY:`.
- Angka dan teks ajaib dijadikan konstanta bernama atau konfigurasi.
- DILARANG menulis rahasia (kunci API, kata sandi) di kode, log, atau repositori.
- Catat kejadian penting dengan `tracing`, tanpa data pribadi.
- Jangan membuat abstraksi untuk kebutuhan yang belum ada. Trait dibuat jika ada lebih dari satu implementasi atau diperlukan untuk batas modul dan tes.
- Sebelum menulis fungsi atau komponen baru, cari yang sudah ada.

## Tes

- Logika `domain` HARUS punya unit test, termasuk kasus gagal dan batas.
- Perbaikan bug disertai tes yang gagal sebelum diperbaiki.
- Tes tidak bergantung pada urutan, jaringan nyata, atau data pengguna.
- DILARANG menghapus atau melemahkan tes agar lulus.

## Penegakan otomatis

Tambahkan di `Cargo.toml`:

```toml
[lints.rust]
unsafe_code = "deny"

[lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
todo = "deny"
dbg_macro = "deny"
print_stdout = "deny"
too_many_lines = "warn"
```

Di `clippy.toml`:

```toml
too-many-lines-threshold = 80
allow-unwrap-in-tests = true
allow-expect-in-tests = true
```

`expect` di `build.rs` atau saat inisialisasi boleh diberi `#[allow(clippy::expect_used)]` disertai alasan.

Periksa batas 500 baris (perintah ini harus tidak menghasilkan keluaran):

```bash
find src ui -type f \( -name '*.rs' -o -name '*.slint' \) -exec awk 'END { if (NR > 500) print FILENAME ": " NR }' {} \;
```
