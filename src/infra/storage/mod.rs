//! Koneksi SQLite, direktori data standar OS, dan worker non-blocking untuk thread UI.

pub mod convert_repo;
pub mod download_repo;
mod history_repo;
mod migrations;
mod playlist_repo;
mod settings_repo;
pub mod stream_repo;
pub mod subtitle_repo;
pub mod youtube_repo;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use directories::ProjectDirs;
use rusqlite::Connection;

use crate::domain::storage::StorageError;

const BUSY_TIMEOUT_MS: u64 = 5_000;
const DB_FILENAME: &str = "mplay.db";

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open_file(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            ensure_dir(parent)?;
        }
        let mut conn =
            Connection::open(path).map_err(|err| StorageError::Database(err.to_string()))?;
        configure_connection(&conn, true)?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, StorageError> {
        let mut conn =
            Connection::open_in_memory().map_err(|err| StorageError::Database(err.to_string()))?;
        configure_connection(&conn, false)?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self { conn })
    }

    pub(super) fn conn(&self) -> &Connection {
        &self.conn
    }

    #[cfg(test)]
    pub(super) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

fn configure_connection(conn: &Connection, enable_wal: bool) -> Result<(), StorageError> {
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(|err| StorageError::Database(err.to_string()))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|err| StorageError::Database(err.to_string()))?;
    if enable_wal {
        conn.execute_batch("PRAGMA journal_mode = WAL;")
            .map_err(|err| StorageError::Database(err.to_string()))?;
    }
    Ok(())
}

pub(super) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub models_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub convert_output_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve_and_create() -> Result<Self, StorageError> {
        let dirs = ProjectDirs::from("io", "mplay", "MPlay").ok_or_else(|| {
            StorageError::Io("gagal menentukan direktori data pengguna sistem operasi".into())
        })?;
        let data_dir = dirs.data_local_dir().to_path_buf();
        let cache_dir = dirs.cache_dir().to_path_buf();
        Self::from_roots(data_dir, cache_dir)
    }

    pub fn from_roots(data_dir: PathBuf, cache_dir: PathBuf) -> Result<Self, StorageError> {
        let models_dir = data_dir.join("models");
        let bin_dir = data_dir.join("bin");
        let convert_output_dir = data_dir.join("converted");
        let db_path = data_dir.join(DB_FILENAME);

        for dir in [
            &data_dir,
            &cache_dir,
            &models_dir,
            &bin_dir,
            &convert_output_dir,
        ] {
            ensure_dir(dir)?;
        }

        Ok(Self {
            data_dir,
            cache_dir,
            db_path,
            models_dir,
            bin_dir,
            convert_output_dir,
        })
    }
}

pub fn ensure_dir(path: &Path) -> Result<(), StorageError> {
    fs::create_dir_all(path).map_err(|err| {
        StorageError::Io(format!(
            "gagal membuat direktori '{}': {err}",
            path.display()
        ))
    })
}

pub type StorageJob = Box<dyn FnOnce(&Database) + Send + 'static>;

/// Worker thread tunggal agar seluruh I/O SQLite tidak pernah memblokir thread UI Slint.
pub struct StorageWorker {
    tx: Option<mpsc::Sender<StorageJob>>,
    handle: Option<JoinHandle<()>>,
}

impl StorageWorker {
    pub fn spawn(db: Database) -> Result<Self, StorageError> {
        let (tx, rx) = mpsc::channel::<StorageJob>();
        let handle = thread::Builder::new()
            .name("mplay-storage".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&db);
                }
            })
            .map_err(|err| StorageError::Io(format!("gagal menjalankan worker storage: {err}")))?;
        Ok(Self {
            tx: Some(tx),
            handle: Some(handle),
        })
    }

    pub fn submit(&self, job: StorageJob) -> Result<(), StorageError> {
        let Some(tx) = self.tx.as_ref() else {
            return Err(StorageError::Database(
                "worker storage sudah berhenti".into(),
            ));
        };
        tx.send(job)
            .map_err(|_| StorageError::Database("worker storage sudah berhenti".into()))
    }

    #[must_use]
    pub fn sender(&self) -> Option<mpsc::Sender<StorageJob>> {
        self.tx.clone()
    }
}

impl Drop for StorageWorker {
    fn drop(&mut self) {
        // Tutup sender terlebih dulu agar loop recv() berhenti lalu tunggu seluruh job selesai.
        drop(self.tx.take());
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::warn!("thread worker storage berakhir dengan panic");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::storage::{AppSettings, SettingsRepository, ThemePreference};

    #[test]
    fn creates_app_paths_and_runs_worker_job() {
        let root = std::env::temp_dir().join(format!("mplay_storage_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        let paths = AppPaths::from_roots(root.join("data"), root.join("cache")).unwrap();
        assert!(paths.data_dir.is_dir());
        assert!(paths.cache_dir.is_dir());
        assert!(paths.models_dir.is_dir());
        assert!(paths.bin_dir.is_dir());
        assert!(paths.convert_output_dir.is_dir());

        let db = Database::open_file(&paths.db_path).unwrap();
        assert!(paths.db_path.is_file());

        let worker = StorageWorker::spawn(db).unwrap();
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        worker
            .submit(Box::new(move |db| {
                let settings = AppSettings {
                    theme: ThemePreference::Light,
                    ..AppSettings::default()
                };
                db.save_settings(&settings).unwrap();
                let loaded = db.load_settings().unwrap();
                reply_tx.send(loaded).unwrap();
            }))
            .unwrap();

        let loaded = reply_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(loaded.theme, ThemePreference::Light);

        drop(worker);
        let _ = fs::remove_dir_all(&root);
    }
}
