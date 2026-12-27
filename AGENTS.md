# Aturan Proyek (`media_player`)

Setiap AI agent yang bekerja di proyek ini WAJIB membaca dan mematuhi aturan berikut sebelum merancang, menulis, mengubah, atau memverifikasi kode:

- **Aturan Desain & UI (`design`)**: [.agents/rules/design.md](.agents/rules/design.md) — wajib untuk semua pekerjaan UI, sistem desain, ikonografi, tata letak, arsitektur Slint `1.19.x`, dan verifikasi visual/keyboard.
- **Aturan Coding (`coding`)**: [.agents/rules/coding.md](.agents/rules/coding.md) — wajib untuk ukuran file & modularitas, kualitas kode Rust + Slint, pengujian, dan penegakan lint otomatis (`Cargo.toml` & `clippy.toml`).

## Gerbang Progres Plan & Pelacakan Status (Wajib)

- **Pengerjaan plan TIDAK harus berurutan:** plan boleh dikerjakan tidak berurutan sesuai prioritas atau permintaan pengguna (tidak wajib menunggu seluruh plan bernomor lebih kecil tuntas lebih dulu, sepanjang dependensi teknis plan yang dipilih sudah terpenuhi).
- **Wajib mencatat plan yang belum dikerjakan dan belum tuntas:** setiap plan yang belum dikerjakan maupun yang sudah dimulai tetapi belum tuntas WAJIB tercatat jelas statusnya di [plans/00.plan00-indeks_roadmap.md](plans/00.plan00-indeks_roadmap.md) (baik di tabel `Daftar Rencana` maupun bagian `Pelacakan Plan Belum Dikerjakan & Belum Tuntas`):
  - `Rencana` = belum dikerjakan.
  - `Sedang Dikerjakan` / `Menunggu verifikasi manual` = sudah dikerjakan sebagian tetapi belum tuntas (masih ada checkbox `[ ]`).
  - `Selesai` = **seluruh** checkbox `[x]` pada file plan terkait sudah terverifikasi selesai.
- Setiap kali menyelesaikan atau menghentikan sementara pekerjaan pada suatu plan (atau berpindah ke plan lain), agent WAJIB memperbarui checkbox yang benar-benar sudah selesai serta memperbarui daftar catatan plan yang belum dikerjakan dan belum tuntas di `plans/00.plan00-indeks_roadmap.md`.
- **DILARANG mencentang checkbox tanpa bukti eksekusi/verifikasi nyata.** Jika suatu pengujian tidak dapat dijalankan otomatis oleh agent (mis. cek visual langsung, perangkat fisik, multi-monitor, atau input manual), agent HARUS menjalankannya sejauh yang dimungkinkan lalu meminta konfirmasi/bantuan pengguna hingga seluruh checklist benar-benar selesai.
- Status plan di `plans/00.plan00-indeks_roadmap.md` hanya boleh diubah menjadi `Selesai` ketika **seluruh** checkbox di file plan terkait sudah `[x]`.

## Commit & Push per Plan (Wajib)

- Setiap kali seluruh checklist pada suatu plan sudah terisi (`[x]`) dan statusnya diubah menjadi `Selesai` di `plans/00.plan00-indeks_roadmap.md`, agent WAJIB segera melakukan **commit** dengan pesan yang jelas dan ringkas (mis. `feat(plan-10): ...`), lalu menjalankan **push** ke remote.
- Pastikan tidak ada berkas sementara, rahasia, artifact build (`/target/`), binary sidecar (`/vendor/*`), atau sampel media lokal (`/video_samples/`, `/sound_samples/`) yang ikut ter-commit.
- Jika repositori belum memiliki remote (`git remote -v` kosong), lakukan `git commit` lokal dan laporkan dengan jelas kepada pengguna bahwa `git push` menunggu konfigurasi remote.

## Verifikasi Cepat vs. Menyeluruh (Wajib)

- **Default saat perbaikan/iterasi:** jalankan **hanya** pengecekan cepat yang relevan dengan berkas yang diubah:
  - Perubahan UI (`.slint`): `slint-viewer --check ui/main.slint` + tangkapan layar komponen terdampak bila diperlukan.
  - Perubahan Rust terfokus: `cargo fmt --check`, `cargo check`, dan (jika ada logika berubah) `cargo test <nama_modul_atau_test>` yang spesifik saja.
- **DILARANG** menjalankan perintah berdurasi lama (`cargo test` penuh tanpa filter, `cargo clippy --all-targets`, `--ignored`, build `--release`, maupun skrip packaging/installer `packaging/package_windows.ps1`) setelah perbaikan biasa, **kecuali diminta secara eksplisit oleh pengguna**.
- Pengujian menyeluruh dan pengecekan penuh hanya dijalankan saat pengguna memintanya atau saat verifikasi akhir penutupan checklist plan (khusus build `--release` / installer tetap menunggu permintaan eksplisit pengguna).
