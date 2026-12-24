//! Repository SQLite untuk antrian `convert_jobs` dan `convert_presets` kustom (Plan 14).

use rusqlite::params;

use crate::domain::{
    convert::{
        JobStatus, PresetCategory,
        preset::{ConvertParams, ConvertPreset},
    },
    storage::StorageError,
};

use super::{Database, now_unix_secs};

#[derive(Debug, Clone, PartialEq)]
pub struct StoredConvertJob {
    pub id: i64,
    pub input_path: String,
    pub output_path: String,
    pub preset_id: Option<String>,
    pub ffmpeg_args: Vec<String>,
    pub status: JobStatus,
    pub progress: f64,
    pub error_log: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct NewConvertJob<'a> {
    pub input_path: &'a str,
    pub output_path: &'a str,
    pub preset_id: Option<&'a str>,
    pub ffmpeg_args: &'a [String],
}

impl Database {
    pub fn insert_convert_job(&self, job: &NewConvertJob<'_>) -> Result<i64, StorageError> {
        let args_json = serde_json::to_string(job.ffmpeg_args)
            .map_err(|err| StorageError::InvalidData(err.to_string()))?;
        self.conn()
            .execute(
                "INSERT INTO convert_jobs
                    (input_path, output_path, preset_id, ffmpeg_args_json, status, progress, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0.0, ?6)",
                params![
                    job.input_path,
                    job.output_path,
                    job.preset_id,
                    args_json,
                    status_as_str(JobStatus::Queued),
                    now_unix_secs(),
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(self.conn().last_insert_rowid())
    }

    pub fn list_convert_jobs(&self) -> Result<Vec<StoredConvertJob>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, input_path, output_path, preset_id, ffmpeg_args_json,
                        status, progress, error_log, created_at, finished_at
                 FROM convert_jobs ORDER BY id ASC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let raw_args: String = row.get(4)?;
                let raw_status: String = row.get(5)?;
                Ok(StoredConvertJob {
                    id: row.get(0)?,
                    input_path: row.get(1)?,
                    output_path: row.get(2)?,
                    preset_id: row.get(3)?,
                    ffmpeg_args: serde_json::from_str(&raw_args).unwrap_or_default(),
                    status: parse_job_status(&raw_status),
                    progress: row.get(6)?,
                    error_log: row.get(7)?,
                    created_at: row.get(8)?,
                    finished_at: row.get(9)?,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn update_convert_job_state(
        &self,
        id: i64,
        status: JobStatus,
        progress: f64,
        error_log: Option<&str>,
    ) -> Result<(), StorageError> {
        let finished_at = matches!(
            status,
            JobStatus::Completed | JobStatus::Failed | JobStatus::Canceled
        )
        .then(now_unix_secs);
        self.conn()
            .execute(
                "UPDATE convert_jobs
                 SET status = ?1, progress = ?2, error_log = ?3, finished_at = COALESCE(?4, finished_at)
                 WHERE id = ?5",
                params![
                    status_as_str(status),
                    progress.clamp(0.0, 1.0),
                    error_log,
                    finished_at,
                    id,
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    /// Mengembalikan semua job yang macet di status `Running` menjadi `Queued` saat aplikasi dimulai ulang.
    pub fn recover_interrupted_convert_jobs(&self) -> Result<usize, StorageError> {
        let affected = self
            .conn()
            .execute(
                "UPDATE convert_jobs SET status = ?1 WHERE status = ?2",
                params![
                    status_as_str(JobStatus::Queued),
                    status_as_str(JobStatus::Running),
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected)
    }

    pub fn delete_convert_job(&self, id: i64) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM convert_jobs WHERE id = ?1", params![id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    pub fn upsert_convert_preset(&self, preset: &ConvertPreset) -> Result<(), StorageError> {
        let params_json = serde_json::to_string(&preset.params)
            .map_err(|err| StorageError::InvalidData(err.to_string()))?;
        self.conn()
            .execute(
                "INSERT INTO convert_presets (id, name, category, params_json, is_builtin)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    category = excluded.category,
                    params_json = excluded.params_json,
                    is_builtin = excluded.is_builtin",
                params![
                    preset.id,
                    preset.name,
                    category_as_str(preset.category),
                    params_json,
                    i64::from(preset.is_builtin),
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    pub fn list_convert_presets(&self) -> Result<Vec<ConvertPreset>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, name, category, params_json, is_builtin
                 FROM convert_presets ORDER BY is_builtin DESC, name ASC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let raw_cat: String = row.get(2)?;
                let raw_params: String = row.get(3)?;
                let builtin: i64 = row.get(4)?;
                let params: ConvertParams = serde_json::from_str(&raw_params).unwrap_or_default();
                Ok(ConvertPreset {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    category: parse_category(&raw_cat),
                    params,
                    is_builtin: builtin != 0,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn delete_convert_preset(&self, id: &str) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM convert_presets WHERE id = ?1", params![id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }
}

fn status_as_str(s: JobStatus) -> &'static str {
    match s {
        JobStatus::Queued => "queued",
        JobStatus::Running => "running",
        JobStatus::Paused => "paused",
        JobStatus::Completed => "completed",
        JobStatus::Failed => "failed",
        JobStatus::Canceled => "canceled",
    }
}

fn parse_job_status(raw: &str) -> JobStatus {
    match raw {
        "running" => JobStatus::Running,
        "paused" => JobStatus::Paused,
        "completed" => JobStatus::Completed,
        "failed" => JobStatus::Failed,
        "canceled" => JobStatus::Canceled,
        _ => JobStatus::Queued,
    }
}

fn category_as_str(c: PresetCategory) -> &'static str {
    match c {
        PresetCategory::Video => "video",
        PresetCategory::Audio => "audio",
        PresetCategory::Image => "image",
    }
}

fn parse_category(raw: &str) -> PresetCategory {
    match raw {
        "audio" => PresetCategory::Audio,
        "image" => PresetCategory::Image,
        _ => PresetCategory::Video,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::preset::builtin_presets;

    #[test]
    fn persists_jobs_recovers_running_and_manages_custom_presets() {
        let db = Database::open_in_memory().unwrap();
        let args = vec!["-i".into(), "in.mkv".into(), "out.mp4.part".into()];
        let id = db
            .insert_convert_job(&NewConvertJob {
                input_path: "in.mkv",
                output_path: "out.mp4",
                preset_id: Some("video-remux-mp4"),
                ffmpeg_args: &args,
            })
            .unwrap();

        db.update_convert_job_state(id, JobStatus::Running, 0.42, None)
            .unwrap();
        let recovered = db.recover_interrupted_convert_jobs().unwrap();
        assert_eq!(recovered, 1);

        let jobs = db.list_convert_jobs().unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, JobStatus::Queued);
        assert_eq!(jobs[0].ffmpeg_args, args);

        db.update_convert_job_state(id, JobStatus::Failed, 0.5, Some("codec error"))
            .unwrap();
        assert_eq!(
            db.list_convert_jobs().unwrap()[0].error_log.as_deref(),
            Some("codec error")
        );
        assert!(db.delete_convert_job(id).unwrap());

        let mut custom = builtin_presets().remove(0);
        custom.id = "custom-hd".into();
        custom.name = "Custom HD".into();
        custom.is_builtin = false;
        db.upsert_convert_preset(&custom).unwrap();
        let presets = db.list_convert_presets().unwrap();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].id, "custom-hd");
        assert!(db.delete_convert_preset("custom-hd").unwrap());
    }
}
