# Brief Desain — MPlay

- **Status:** Disetujui dan disetel ulang ke arah **Dek Studio Matte** (23 Desember 2026) agar terasa seperti perangkat desktop native, bukan halaman web/dashboard.
- **Nama Aplikasi:** MPlay
- **Tanggal:** 23 Desember 2026

---

## 1. Enam Jawaban Brief

1. **Siapa pemakainya, dan apa satu tugas yang paling sering mereka lakukan?**
   Pengguna desktop Windows (penonton film/TV harian dan pengolah arsip media lokal seperti kreator/mahasiswa) yang paling sering **menjatuhkan atau memilih berkas/siaran untuk langsung diputar**, lalu sesekali beralih cepat ke pembuatan subtitle lokal atau konversi batch tanpa menutup pemutar.

2. **Di mana dipakai: ukuran jendela, input, pencahayaan, durasi pemakaian?**
   Desktop Windows 10/11 dengan jendela minimum `960 × 600` dan ukuran kerja umum `1280 × 720` hingga `1920 × 1080` (skala DPI `100%–200%`). Input utama **mouse dan keyboard** (pintasan cepat seperti `Space`, `F`, `M`, panah). Dipakai di **ruang gelap** saat menonton film (tema gelap default) dan **ruang terang** saat mengurus antrian konversi atau subtitle (tema terang), dengan durasi **panjang (30 menit hingga beberapa jam)**.

3. **Kepadatan?**
   **Padat terkendali ala alat desktop studio:** bilah kontrol tipis menempel ke tepi jendela (*edge-to-edge*) dengan pemisah `1px` tanpa margin luar ala web. Area video/gambar tetap lapang tanpa kartu bersarang.

4. **Arah visual (satu kalimat berakar pada dunia pengguna)?**
   *"Dek pemutar pita & monitor siaran studio matte: arang netral tanpa semburat biru dashboard, kontrol rapat bersudut tegas, garis pemisah tipis menempel tepi, dan satu aksen teal-petrol redup."*

5. **Satu elemen ciri khas aplikasi ini (hanya satu)?**
   **Strip kontrol pita terpadu (transport bawah yang menyatu dengan mini-player lintas tab):** satu bilah tipis dengan rel seek dan timestamp monospace rata kanan yang menjadi kontrol utama saat menonton dan menyusut menjadi *mini-player* persisten saat pengguna pindah ke `Radio & TV`, `Converter`, atau `Auto Subtitle`.

6. **Sketsa ASCII layar utama (`Now Playing` & shell):**

```text
+------------------------------------------------------------------------+
| MPlay   Belum ada media        [Buka media] [Buat subtitle] [Konversi] |
+----+-------------------------------------------------------------------+
| [P]|                                                                   |
| [L]|                                                                   |
| [I]|                     AREA RENDER VIDEO                             |
| [T]|                    (matte tanpa kartu                             |
| [C]|                       atau margin)                                |
| [S]|                                                                   |
|    |                                                                   |
| [G]|                                                                   |
+----+-------------------------------------------------------------------+
| ========================                                               |
| [|<][>][■][>|]  00:00:00 / 00:00:00         1.0x  Vol  [Sub]  [Full]   |
+------------------------------------------------------------------------+
| Siap                    Kosong | Memuat | Gagal        hwdec: Otomatis |
+------------------------------------------------------------------------+
```

---

## 2. Uji Anti-Generik

- Jika nama **MPlay** ditutup, tampilannya tetap langsung terbaca sebagai pemutar media & alat siaran desktop (rel ikon kiri tipis, panggung video gelap penuh, strip transport + timestamp mono di bawah, dan status bar `24px`), bukan halaman web atau dashboard SaaS.

---

## 3. Token Warna **Dek Studio Matte** & Verifikasi Kontras (WCAG 2.1)

Semua nilai telah dihitung matematis (target teks biasa `>= 4,5:1`, teks besar & ikon penting `>= 3,0:1`).

| Peran Token | Gelap (Default) | Rasio Kontras | Terang | Rasio Kontras |
| --- | --- | --- | --- | --- |
| `viewport-bg` (panggung video) | `#0E0E0E` | — | `#DCDCDC` | — |
| `bg` (latar dasar) | `#161616` | — | `#E6E6E6` | — |
| `chrome` (rail / toolbar / transport) | `#1F1F1F` | — | `#F2F2F2` | — |
| `surface` (tombol / input) | `#262626` | — | `#FFFFFF` | — |
| `surface-raised` (popup / dialog / tooltip) | `#2F2F2F` | — | `#EAEAEA` | — |
| `line` (garis pemisah 1px) | `#363636` | — | `#CCCCCC` | — |
| `text` (teks utama) | `#E6E6E6` | `14.50:1` (bg) / `13.21:1` (chrome) / `12.13:1` (surface) | `#1C1C1C` | `13.65:1` (bg) / `15.22:1` (chrome) / `17.04:1` (surface) |
| `text-muted` (teks sekunder) | `#A3A3A3` | `7.17:1` (bg) / `6.53:1` (chrome) / `6.00:1` (surface) | `#545454` | `6.76:1` (chrome) / `7.57:1` (surface) |
| `accent` (teal-petrol redup) | `#55B4A3` | `6.63:1` (chrome) / `6.08:1` (surface) | `#136B5E` | `5.70:1` (chrome) / `6.38:1` (surface) |
| `text-on-accent` | `#101F1C` | `6.84:1` (accent) | `#FFFFFF` | `6.38:1` (accent) |
| `status-ok` | `#6CC085` | `7.47:1` (chrome) | `#1C6B3F` | `5.82:1` (chrome) |
| `status-warn` | `#DFB05A` | `8.24:1` (chrome) | `#855600` | `5.64:1` (chrome) |
| `status-error` | `#E57A76` | `5.79:1` (chrome) | `#A32926` | `6.46:1` (chrome) |
| `status-info` | `#7CB0DE` | `7.16:1` (chrome) | `#1C578F` | `6.68:1` (chrome) |

### Skala Desktop Rapat
- **Huruf (SIL OFL 1.1, dibundel di `ui/assets/fonts/`):** **IBM Plex Sans** (`400`, `500`, `600`) dan **IBM Plex Mono** (`400`, `500` untuk timestamp/codec/log). 4 ukuran desktop rapat: `11px` (caption/status bar), `12px` (body/kontrol), `14px` (section), `18px` (judul).
- **Jarak:** `4px`, `8px`, `12px`, `16px`, `24px`, `32px`.
- **Radius tegas:** `2px` (badge/item kecil), `3px` (tombol/input/kontrol), `4px` (popup/dialog).
- **Dimensi shell:** tinggi kontrol `28px`, tinggi toolbar atas `44px`, lebar rail ikon `48px`, tinggi status bar `24px`.
- **Bayangan:** hanya untuk menu, popup, tooltip, dan dialog.
- **Gerak:** `120ms` (interaksi kontrol), `160ms` (panel/sidebar).
- **Status:** teks polos berwarna tanpa kotak pil, tanpa simbol peluru, dan tanpa efek pulse.
- **Ikon (`@lucide`):** `16px`, `20px`, `24px` dengan `absolute-stroke-width: true` (`stroke-width: 1.75`) dan warna selalu dari token `Theme`.
