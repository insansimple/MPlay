#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod domain;
mod infra;

use crate::{
    domain::desktop_integration::parse_launch_args,
    domain::storage::SettingsRepository,
    infra::{
        chrome_bridge,
        storage::{AppPaths, Database, StorageWorker},
        win_single_instance::{self, InstanceStartup},
        win_taskbar,
    },
};
use anyhow::Context;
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
    let paths = AppPaths::resolve_and_create().context("gagal menyiapkan direktori data MPlay")?;
    if chrome_bridge::is_native_host_launch() {
        // Hindari init_tracing() ke stdout karena stdout eksklusif untuk framing Native Messaging Chrome.
        return chrome_bridge::run_native_messaging_host(&paths.data_dir)
            .map_err(|e| anyhow::anyhow!(e.to_string()));
    }

    init_tracing();
    win_taskbar::init_process_app_id();

    if std::env::args_os()
        .skip(1)
        .any(|a| a == "--register-chrome-host")
    {
        let _ = infra::chrome_host_reg::ensure_extension_folder_ready(&paths.data_dir);
        infra::chrome_host_reg::register_native_messaging_host(&paths.data_dir, "")
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        return Ok(());
    }
    let launch_req =
        parse_launch_args(std::env::args_os().map(|a| a.to_string_lossy().into_owned()));
    let db = Database::open_file(&paths.db_path).context("gagal membuka basis data SQLite")?;
    let settings = db
        .load_settings()
        .context("gagal membaca konfigurasi awal")?;

    let instance_host = match win_single_instance::acquire_or_forward(
        &paths.data_dir,
        &launch_req,
        settings.desktop.single_instance,
    ) {
        InstanceStartup::Forwarded => {
            tracing::info!("Argumen peluncuran diteruskan ke jendela MPlay yang sedang aktif");
            return Ok(());
        }
        InstanceStartup::Primary(host) => host,
    };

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
    let startup_lang = domain::i18n::UiLanguage::from_code(&settings.ui_language);
    domain::i18n::set_active_language(startup_lang);
    if let Err(err) = slint::select_bundled_translation(startup_lang.slint_code()) {
        tracing::warn!(error = %err, lang = %settings.ui_language, "gagal memilih bahasa antarmuka awal");
    }
    let _app_handles = app::wire(
        &window,
        settings,
        storage_worker,
        paths,
        launch_req,
        instance_host,
    );
    window
        .show()
        .context("gagal menampilkan jendela utama MPlay")?;
    slint::run_event_loop_until_quit().context("event loop Slint berakhir dengan galat")?;

    Ok(())
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
