# Aturan Proyek (`media_player`)

Setiap AI agent yang bekerja di proyek ini WAJIB membaca dan mematuhi aturan berikut sebelum merancang, menulis, mengubah, atau memverifikasi kode:

- **Aturan Desain & UI (`design`)**: [.agents/rules/design.md](.agents/rules/design.md) — wajib untuk semua pekerjaan UI, sistem desain, ikonografi, tata letak, arsitektur Slint `1.19.x`, dan verifikasi visual/keyboard.
- **Aturan Coding (`coding`)**: [.agents/rules/coding.md](.agents/rules/coding.md) — wajib untuk ukuran file & modularitas, kualitas kode Rust + Slint, pengujian, dan penegakan lint otomatis (`Cargo.toml` & `clippy.toml`).

## Gerbang Progres Plan (Wajib)

- **Semua checklist pada plan aktif HARUS sudah terisi (`[x]`) dan benar-benar terverifikasi selesai sebelum melanjutkan ke plan berikutnya.**
- DILARANG melompat ke plan selanjutnya jika masih ada checkbox `[ ]` yang tertunda.
- DILARANG mencentang checkbox tanpa bukti eksekusi/verifikasi nyata. Jika suatu pengujian tidak dapat dijalankan otomatis oleh agent (mis. cek visual langsung, perangkat fisik, multi-monitor, atau input manual), agent HARUS menjalankannya sejauh yang dimungkinkan lalu meminta konfirmasi/bantuan pengguna hingga seluruh checklist benar-benar selesai.
- Status plan di `plans/00.plan00-indeks_roadmap.md` hanya boleh diubah menjadi `Selesai` ketika **seluruh** checkbox di file plan terkait sudah `[x]`.
