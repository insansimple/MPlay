#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod domain;
mod infra;

use anyhow::Context;
use domain::storage::SettingsRepository;
use infra::storage::{AppPaths, Database, StorageWorker};
use slint::ComponentHandle;
use tracing_subscriber::EnvFilter;

// Kode hasil generator Slint memakai unwrap/todo internal; isolasi allow hanya di modul ini
// agar lint ketat tetap aktif penuh untuk seluruh kode proyek.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::todo,
    clippy::too_many_lines
)]
mod ui {
    slint::include_modules!();
}

use ui::MainWindow;

fn main() -> anyhow::Result<()> {
    init_tracing();

    let paths = AppPaths::resolve_and_create().context("gagal menyiapkan direktori data MPlay")?;
    let db = Database::open_file(&paths.db_path).context("gagal membuka basis data SQLite")?;
    let settings = db
        .load_settings()
        .context("gagal membaca konfigurasi awal")?;
    let storage_worker =
        StorageWorker::spawn(db).context("gagal menjalankan worker penyimpanan")?;

    tracing::info!(
        db = %paths.db_path.display(),
        theme = ?settings.theme,
        volume = settings.volume,
        "Memulai MPlay"
    );

    // Minta konteks Desktop OpenGL agar `libplacebo` di `libmpv` tidak memicu bug GLES `GL_INVALID_ENUM`
    // yang membuat shader overlay subtitle gagal dikompilasi.
    if let Err(err) = slint::BackendSelector::new().require_opengl().select() {
        tracing::warn!(error = %err, "Backend Desktop OpenGL tidak tersedia, memakai bawaan Slint");
    }

    let window = MainWindow::new().context("gagal membuat jendela utama Slint")?;
    let _app_handles = app::wire(&window, settings, storage_worker, paths);
    window
        .run()
        .context("event loop Slint berakhir dengan galat")?;

    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
