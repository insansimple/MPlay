//! Implementasi `SettingsRepository` berbasis tabel `app_settings` (JSON).

use rusqlite::{OptionalExtension, params};

use crate::domain::storage::{AppSettings, SettingsRepository, StorageError};

use super::{Database, now_unix_secs};

const SETTINGS_KEY: &str = "app_settings";

impl SettingsRepository for Database {
    fn load_settings(&self) -> Result<AppSettings, StorageError> {
        let raw: Option<String> = self
            .conn()
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = ?1",
                params![SETTINGS_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let Some(json) = raw else {
            return Ok(AppSettings::default());
        };

        match serde_json::from_str::<AppSettings>(&json) {
            Ok(settings) => Ok(settings.normalized()),
            Err(err) => {
                // Kembalikan nilai default agar JSON korup tidak membuat startup aplikasi gagal.
                tracing::warn!(%err, "konfigurasi app_settings korup; memakai nilai default");
                Ok(AppSettings::default())
            }
        }
    }

    fn save_settings(&self, settings: &AppSettings) -> Result<(), StorageError> {
        let normalized = settings.clone().normalized();
        let json = serde_json::to_string(&normalized)
            .map_err(|err| StorageError::Serialization(err.to_string()))?;

        self.conn()
            .execute(
                "INSERT INTO app_settings (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at",
                params![SETTINGS_KEY, json, now_unix_secs()],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::storage::{ActivePageKind, ThemePreference, WindowGeometry};

    #[test]
    fn loads_defaults_when_empty() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.load_settings().unwrap(), AppSettings::default());
    }

    #[test]
    fn saves_and_reloads_normalized_settings() {
        let db = Database::open_in_memory().unwrap();
        let settings = AppSettings {
            theme: ThemePreference::Light,
            volume: 140,
            active_page: ActivePageKind::Converter,
            window: WindowGeometry {
                width: 640,
                height: 400,
                x: Some(120),
                y: Some(80),
                maximized: false,
            },
            convert_output_dir: Some("D:\\Out".into()),
            cache_dir: None,
            models_dir: Some("D:\\Models".into()),
            ..AppSettings::default()
        };

        db.save_settings(&settings).unwrap();
        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded.theme, ThemePreference::Light);
        assert_eq!(loaded.volume, 100);
        assert_eq!(loaded.active_page, ActivePageKind::Converter);
        assert_eq!(loaded.window.width, 960);
        assert_eq!(loaded.window.height, 600);
        assert_eq!(loaded.convert_output_dir.as_deref(), Some("D:\\Out"));
    }

    #[test]
    fn falls_back_to_default_on_corrupt_json() {
        let db = Database::open_in_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)",
                params![SETTINGS_KEY, "{bukan-json-valid", 1_i64],
            )
            .unwrap();

        let loaded = db.load_settings().unwrap();
        assert_eq!(loaded, AppSettings::default());
    }
}
