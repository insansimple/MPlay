---
description: Aturan wajib desain UI, sistem desain, ikonografi, tata letak, arsitektur Slint 1.19.x, dan verifikasi untuk proyek ini.
trigger: always_on
---

# Aturan Desain (`design`)

Aturan ini wajib untuk AI agent. "HARUS" dan "DILARANG" tidak boleh ditawar. Jika instruksi pengguna bertentangan dengan aturan desain di sini, ikuti pengguna dan sebutkan konsekuensinya.

Acuan versi: Slint 1.19.x. Periksa versi terbaru dan dokumentasi (https://docs.slint.dev) sebelum memakai API yang tidak pasti. DILARANG mengarang properti, elemen, atau crate.

## 1. Sebelum menulis kode

Tulis brief singkat dan minta persetujuan:

1. Siapa pemakainya, dan apa satu tugas yang paling sering mereka lakukan?
2. Di mana dipakai: ukuran jendela, mouse/keyboard/sentuh, ruang terang/gelap, durasi pemakaian?
3. Kepadatan: lega (dipakai sesekali) atau padat (alat kerja harian)?
4. Arah visual dalam satu kalimat yang berakar pada dunia penggunanya. Contoh: "buku kas yang rapi", "panel mixer studio". "Modern, bersih, elegan" DITOLAK karena tidak memberi arah.
5. Satu elemen ciri khas aplikasi ini. Hanya satu.
6. Sketsa ASCII layar utama.

Uji brief: jika bisa dipakai untuk aplikasi lain tanpa diubah, brief masih generik. Ulangi.

## 2. Larangan AI slop

DILARANG, kecuali diminta secara eksplisit:

- Gradien ungu-biru, gradien sebagai hiasan, teks bergradien, glow.
- Latar hampir hitam dengan satu aksen neon, atau latar krem dengan aksen terakota, sebagai pilihan bawaan.
- Semua konten dibungkus kartu; kartu di dalam kartu.
- Satu radius dan satu bayangan untuk semua elemen.
- Deretan tiga atau empat kartu statistik yang tidak membantu keputusan pengguna.
- Emoji, karakter Unicode (`✓ ✕ → ★ ⚙` dan sejenisnya), atau kaomoji sebagai ikon, hiasan, atau bagian teks antarmuka, termasuk pesan status, keadaan kosong, dan notifikasi. Ikon hanya dari library pada bagian "Ikon".
- Label HURUF KAPITAL renggang di atas setiap judul.
- Blur atau kaca di mana-mana. `backdrop-blur` hanya untuk lapisan yang memang melayang di atas konten.
- Animasi masuk pada setiap elemen.
- Data palsu ("John Doe", "Rp 1.234.567", grafik acak) di layar yang diserahkan.
- Teks pemasaran di dalam aplikasi ("Selamat datang di masa depan...").
- Tombol atau menu yang tidak berfungsi.
- Simbol peluru di antarmuka (`•`, `●`, `▪`, `‣`, `·`), baik sebagai penanda daftar, pemisah teks, maupun titik status. Pisahkan item dengan jarak dan perataan; tulis status dengan kata ("Aktif", "Gagal").
- Efek pulse: titik berdenyut, indikator "live", cincin atau elemen yang membesar-mengecil atau berkedip berulang. Untuk proses berjalan, pakai `ProgressIndicator` atau `Spinner` beserta keterangan singkat.
- Nomor hiasan seperti `001`, `01`, `#01` pada judul, menu, kartu, bagian, atau baris daftar. Jika urutan memang penting, tulis angka biasa (1, 2, 3). Nomor yang merupakan data asli (nomor faktur, kode barang) ditampilkan apa adanya.

## 3. Sistem desain

HARUS dibuat sebelum layar pertama, di `ui/theme.slint`. Komponen DILARANG menulis warna, ukuran huruf, jarak, radius, atau durasi secara langsung.

| Token | Aturan |
|---|---|
| Warna | Netral (latar, permukaan, garis, teks, teks sekunder), 1 aksen, warna status. Terang dan gelap. |
| Kontras | Teks biasa minimal 4,5:1; teks besar dan ikon penting minimal 3:1. |
| Aksen | Hanya untuk aksi utama, pilihan aktif, dan fokus. |
| Huruf | Maksimal 2 keluarga, 4 ukuran, 2-3 bobot. File font disertakan beserta lisensinya. |
| Jarak | Skala 4, 8, 12, 16, 24, 32 px. |
| Radius | 2-3 tingkat sesuai hierarki. |
| Bayangan | Hanya untuk menu, popup, dialog. |
| Gerak | 100-200 ms, hanya sebagai respons atas tindakan pengguna. |

Contoh struktur. Nilai warnanya hanya placeholder dan HARUS diganti sesuai brief:

```slint
import { Palette } from "std-widgets.slint";

export global Theme {
    out property <bool> dark: Palette.color-scheme == ColorScheme.dark;

    out property <color> surface: dark ? #1d2024 : #ffffff;
    out property <color> text: dark ? #e8eaed : #1b1f24;
    out property <color> line: dark ? #353a41 : #d5d9de;
    out property <color> accent: dark ? #6fb3a8 : #1f6f64;

    out property <length> space-s: 8px;
    out property <length> space-m: 16px;
    out property <length> radius-control: 6px;
    out property <length> font-body: 14px;
    out property <duration> quick: 120ms;
}
```

### Ikon

HARUS memakai satu library ikon yang konsisten. Bawaan: Lucide lewat crate `lucide-slint`. DILARANG mencampur library lain atau menggambar ikon sendiri tanpa izin. Logo produk dikecualikan.

```bash
cargo add lucide-slint --build
```

```rust
// build.rs
use std::{collections::HashMap, path::PathBuf};

fn main() {
    let library = HashMap::from([("lucide".to_string(), PathBuf::from(lucide_slint::lib()))]);
    let config = slint_build::CompilerConfiguration::new().with_library_paths(library);
    slint_build::compile_with_config("ui/main.slint", config).expect("kompilasi Slint gagal");
}
```

```slint
import { IconDisplay, IconSet } from "@lucide";
import { Theme } from "../theme.slint";

export component SaveIcon inherits IconDisplay {
    icon: IconSet.Save;
    size: 18px;
    stroke: Theme.text;
}
```

- Warna ikon HARUS diisi dari token; warna bawaan library ini putih, sehingga hilang di latar terang.
- Ukuran ikon maksimal 2-3 tingkat (misalnya 16, 20, 24 px) dengan tebal garis seragam.
- Ikon tanpa teks HARUS punya `accessible-label` pada tombolnya dan tooltip.
- Ikon dipakai jika membantu mengenali aksi, bukan sebagai pengisi ruang.

## 4. Tata letak

- Satu layar punya satu fokus utama dan maksimal satu tombol primer.
- Hierarki dibangun dengan urutan: posisi dan jarak, lalu ukuran dan bobot, lalu warna. Garis dan kotak paling akhir.
- HARUS memakai `VerticalLayout`, `HorizontalLayout`, `GridLayout`. Posisi `x`/`y` manual hanya untuk elemen melayang atau gambar khusus.
- Teks rata kiri. Angka dalam tabel rata kanan.
- HARUS tetap rapi pada ukuran jendela minimum, ukuran besar, skala 100%-200%, dan teks panjang berbahasa Indonesia.
- Daftar panjang memakai `ListView`.

### Jebakan Tata Letak & Stacking Slint (Wajib Dihindari)

- **Gaya desktop native, bukan halaman web:** untuk aplikasi desktop seperti MPlay (**Dek Studio Matte**), DILARANG membuat tata letak ala halaman dokumentasi/dashboard web (margin luar lega, `ScrollView` katalog, tinggi kontrol `>= 36px`, pil status pastel transparan). Utamakan panel menempel tepi (*edge-to-edge*), pemisah hairline `1px`, radius tegas (`2–4px`), kontrol rapat (`28px`), dan status teks polos berwarna.
- **Perataan vertikal toolbar/bar:** `HorizontalLayout` di dalam `Rectangle` ber-`height` tetap HARUS memiliki `padding-top` dan `padding-bottom` seimbang (mis. `toolbar-height: 44px`, `control-height: 28px`, padding atas/bawah `8px`). Tanpa itu, tombol akan menempel di tepi atas tepat di bawah title bar. Letakkan garis pemisah `1px` sebagai elemen saudara terpisah di luar area layout tombol agar tidak menumpuk.
- **Stacking context `z` untuk tooltip & overlay:** di Slint `1.19.x`, properti `z` hanya mengurutkan elemen saudara di dalam parent yang sama — `z: 100` pada tooltip di dalam `IconButton` TIDAK akan mengangkatnya di atas container saudara lain (seperti viewport setelah toolbar). Karena itu:
  - Container chrome yang memiliki tooltip/overlay meluap (toolbar, rail kiri, transport bawah) HARUS diberi `z` lebih tinggi dari container konten/viewport saudaranya.
  - Tombol yang sedang di-hover/fokus HARUS menaikkan `z`-nya (mis. `z: (touch.has-hover || focus.has-focus) ? 10 : 0;`) agar tooltip tidak tertutup tombol di sebelahnya.
- **Jangkar tooltip di tepi jendela:** DILARANG selalu memusatkan tooltip di bawah tombol. Gunakan `TooltipPlacement` eksplisit: tombol kanan atas memakai `bottom-end`, tombol bar bawah memakai `top` / `top-start` / `top-end`, dan tombol rail kiri memakai `right`, agar tidak pernah terpotong tepi jendela.
- **Konflik `height` dan `min-height`:** DILARANG menulis `height` sekaligus `min-height` pada elemen Slint yang sama (gagal kompilasi).
- **Jarak vertikal normal (`start`), DILARANG `space-between`:** pada `VerticalLayout` di dalam sidebar, panel pengaturan, form, atau `ScrollView`, DILARANG memakai `alignment: space-between` maupun membiarkan `VerticalLayout` tanpa `alignment: start` sehingga bagian-bagiannya merenggang otomatis mengikuti tinggi jendela. Selalu gunakan `alignment: start` agar jarak vertikal antar-elemen tetap rapat dan konsisten sesuai token `Theme.space-*` (bila perlu menyisakan ruang kosong di bawah atau menempelkan aksi di dasar panel, letakkan `Rectangle { vertical-stretch: 1; }` di akhir atau di luar `ScrollView`).

## 5. Komponen dan status

Pakai `std-widgets` jika cukup. Buat komponen sendiri hanya jika desain memerlukannya, dan komponen itu HARUS punya status normal, hover, ditekan, fokus, nonaktif, serta bisa dipakai dengan keyboard.

```slint
import { Theme } from "../theme.slint";

export component ActionButton inherits Rectangle {
    in property <string> label;
    in property <bool> enabled: true;
    callback clicked;

    accessible-role: button;
    accessible-label: root.label;
    accessible-enabled: root.enabled;
    accessible-action-default => { if root.enabled { root.clicked(); } }

    min-height: 36px;
    border-radius: Theme.radius-control;
    border-width: focus.has-focus ? 2px : 1px;
    border-color: focus.has-focus ? Theme.accent : Theme.line;
    background: touch.pressed ? Theme.line
        : touch.has-hover ? Theme.line.transparentize(50%)
        : Theme.surface;
    opacity: root.enabled ? 1 : 0.45;
    animate background { duration: Theme.quick; }

    HorizontalLayout {
        padding-left: Theme.space-m;
        padding-right: Theme.space-m;
        Text {
            text: root.label;
            color: Theme.text;
            font-size: Theme.font-body;
            horizontal-alignment: center;
            vertical-alignment: center;
        }
    }

    touch := TouchArea {
        enabled: root.enabled;
        clicked => { root.clicked(); }
    }

    focus := FocusScope {
        width: 0px;
        enabled: root.enabled;
        key-pressed(event) => {
            if event.text == Key.Return || event.text == " " {
                root.clicked();
                return accept;
            }
            reject
        }
    }
}
```

Setiap layar data HARUS merancang empat keadaan:

- Kosong: jelaskan apa yang bisa dilakukan dan sediakan tombolnya.
- Memuat: tampilkan progres tanpa membuat tata letak melompat.
- Gagal: sebut apa yang gagal dan cara memperbaikinya, dengan tombol coba lagi.
- Berisi: diuji dengan 0, 1, dan ribuan item.

Teks antarmuka memakai kata kerja yang jelas ("Simpan laporan", bukan "OK" atau "Submit") dan dibungkus `@tr()`.

## 6. Arsitektur

```
ui/
  main.slint        # jendela dan susunan layar
  theme.slint       # token
  components/       # komponen pakai ulang
  views/            # satu file per layar
  assets/           # font, logo, gambar
src/
  main.rs           # inisialisasi dan penyambungan
  app/              # penghubung callback UI ke domain
  domain/           # logika murni, tanpa tipe Slint
  infra/            # berkas, database, jaringan
build.rs
```

- File `.slint` hanya berisi tampilan dan status tampilan. Aturan bisnis ada di Rust.
- Gunakan `slint-build` di `build.rs`, bukan makro `slint!` yang besar.
- DILARANG memblokir thread UI. I/O dan komputasi berat dijalankan di thread atau runtime terpisah, lalu hasilnya dikirim dengan `slint::invoke_from_event_loop` atau `upgrade_in_event_loop`.
- Callback HARUS memakai `as_weak()` agar tidak terjadi siklus referensi.
- Daftar dinamis memakai `ModelRc` dan `VecModel`; perbarui baris yang berubah saja.
- DILARANG `unwrap()`/`expect()` pada input pengguna, berkas, atau jaringan. Galat diubah menjadi pesan di UI.
- Tambah dependensi hanya dengan alasan tertulis.

## 7. Verifikasi

Sesuaikan kedalaman verifikasi dengan jenis pekerjaan:

- **Perbaikan UI terfokus (`.slint` saja atau tweak tampilan):** cukup jalankan langkah 4, 5, dan (bila interaksi berubah) 6. **Jangan** menjalankan `cargo clippy --all-targets`, `cargo test` penuh, atau build `--release`/installer kecuali diminta pengguna.
- **Penutupan plan UI atau jika diminta pengguna:** seluruh daftar di bawah wajib lulus:

1. `cargo fmt --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test` (atau tes terfilter jika hanya Rust spesifik yang diminta)
4. `slint-viewer --check ui/main.slint`
5. Ambil tangkapan layar (`slint-viewer --screenshot`, lihat `--help` untuk sintaksnya) pada tema terang dan gelap serta ukuran kecil dan besar. LIHAT hasilnya, jangan hanya membuatnya.
6. Coba seluruh alur utama hanya dengan keyboard.

Saat meninjau tangkapan layar, jawab:

- Apa yang pertama terlihat? Apakah itu memang yang terpenting?
- Elemen mana yang bisa dihapus tanpa kehilangan informasi? Hapus.
- Jika nama aplikasi ditutup, apakah masih terlihat ini aplikasi untuk apa?
- Adakah teks terpotong, sejajar yang meleset, atau jarak di luar skala?

Laporkan apa yang sudah diuji dan apa yang belum. DILARANG mengklaim "sudah berjalan" tanpa menjalankannya.

## 8. Cara kerja

- Urutan: brief, token, satu layar utama sampai matang, baru layar lain.
- Perubahan kecil dan bisa ditinjau. Jangan menulis ulang file yang tidak terkait.
- Jika ragu soal API, cek dokumentasi versi yang dipakai proyek.
- Sebelum rilis, periksa lisensi Slint (GPLv3, royalty-free, atau komersial) dan penuhi syaratnya, terutama untuk produk tertutup.
