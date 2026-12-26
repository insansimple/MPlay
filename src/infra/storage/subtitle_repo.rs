//! Repository SQLite untuk `local_models` dan `subtitle_jobs` (Plan 17).

use rusqlite::params;

use crate::domain::{convert::JobStatus, storage::StorageError, subtitle::SubtitleTask};

use super::{Database, now_unix_secs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLocalModel {
    pub id: String,
    pub engine: String,
    pub name: String,
    pub file_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub installed_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredSubtitleJob {
    pub id: i64,
    pub input_path: String,
    pub output_path: String,
    pub model_id: String,
    pub language: String,
    pub task: SubtitleTask,
    pub status: JobStatus,
    pub progress: f64,
    pub error_log: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewSubtitleJob<'a> {
    pub input_path: &'a str,
    pub output_path: &'a str,
    pub model_id: &'a str,
    pub language: &'a str,
    pub task: SubtitleTask,
}

impl Database {
    pub fn upsert_local_model(&self, m: &StoredLocalModel) -> Result<(), StorageError> {
        let size = i64::try_from(m.size_bytes).unwrap_or(i64::MAX);
        self.conn()
            .execute(
                "INSERT INTO local_models (id, engine, name, file_path, size_bytes, sha256, installed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                    engine = excluded.engine,
                    name = excluded.name,
                    file_path = excluded.file_path,
                    size_bytes = excluded.size_bytes,
                    sha256 = excluded.sha256,
                    installed_at = excluded.installed_at",
                params![m.id, m.engine, m.name, m.file_path, size, m.sha256, m.installed_at],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    pub fn list_local_models(&self) -> Result<Vec<StoredLocalModel>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, engine, name, file_path, size_bytes, sha256, installed_at
                 FROM local_models ORDER BY installed_at DESC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let sz: i64 = row.get(4)?;
                Ok(StoredLocalModel {
                    id: row.get(0)?,
                    engine: row.get(1)?,
                    name: row.get(2)?,
                    file_path: row.get(3)?,
                    size_bytes: u64::try_from(sz.max(0)).unwrap_or(0),
                    sha256: row.get(5)?,
                    installed_at: row.get(6)?,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn delete_local_model(&self, id: &str) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM local_models WHERE id = ?1", params![id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    pub fn insert_subtitle_job(&self, job: &NewSubtitleJob<'_>) -> Result<i64, StorageError> {
        let task_str = match job.task {
            SubtitleTask::Transcribe => "transcribe",
            SubtitleTask::TranslateToEnglish => "translate",
            SubtitleTask::TranslateToIndonesian => "translate_id",
        };
        self.conn()
            .execute(
                "INSERT INTO subtitle_jobs
                    (input_path, output_path, model_id, language, task, status, progress, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', 0.0, ?6)",
                params![
                    job.input_path,
                    job.output_path,
                    job.model_id,
                    job.language,
                    task_str,
                    now_unix_secs(),
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(self.conn().last_insert_rowid())
    }

    pub fn update_subtitle_job_state(
        &self,
        id: i64,
        status: JobStatus,
        progress: f64,
        error_log: Option<&str>,
    ) -> Result<(), StorageError> {
        self.conn()
            .execute(
                "UPDATE subtitle_jobs SET status = ?1, progress = ?2, error_log = ?3 WHERE id = ?4",
                params![
                    sub_status_str(status),
                    progress.clamp(0.0, 1.0),
                    error_log,
                    id
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    pub fn list_subtitle_jobs(&self) -> Result<Vec<StoredSubtitleJob>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, input_path, output_path, model_id, language, task, status, progress, error_log, created_at
                 FROM subtitle_jobs ORDER BY id DESC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let raw_task: String = row.get(5)?;
                let raw_status: String = row.get(6)?;
                Ok(StoredSubtitleJob {
                    id: row.get(0)?,
                    input_path: row.get(1)?,
                    output_path: row.get(2)?,
                    model_id: row.get(3)?,
                    language: row.get(4)?,
                    task: match raw_task.as_str() {
                        "translate" => SubtitleTask::TranslateToEnglish,
                        "translate_id" => SubtitleTask::TranslateToIndonesian,
                        _ => SubtitleTask::Transcribe,
                    },
                    status: parse_sub_status(&raw_status),
                    progress: row.get(7)?,
                    error_log: row.get(8)?,
                    created_at: row.get(9)?,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))
    }
}

fn sub_status_str(s: JobStatus) -> &'static str {
    match s {
        JobStatus::Queued => "queued",
        JobStatus::Running => "running",
        JobStatus::Paused => "paused",
        JobStatus::Completed => "completed",
        JobStatus::Failed => "failed",
        JobStatus::Canceled => "canceled",
    }
}

fn parse_sub_status(raw: &str) -> JobStatus {
    match raw {
        "running" => JobStatus::Running,
        "paused" => JobStatus::Paused,
        "completed" => JobStatus::Completed,
        "failed" => JobStatus::Failed,
        "canceled" => JobStatus::Canceled,
        _ => JobStatus::Queued,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_local_models_and_subtitle_jobs() {
        let db = Database::open_in_memory().unwrap();
        let model = StoredLocalModel {
            id: "tiny".into(),
            engine: "whisper".into(),
            name: "Tiny".into(),
            file_path: "models/ggml-tiny.bin".into(),
            size_bytes: 75_000_000,
            sha256: "abc123".into(),
            installed_at: 100,
        };
        db.upsert_local_model(&model).unwrap();
        assert_eq!(db.list_local_models().unwrap().len(), 1);

        let jid = db
            .insert_subtitle_job(&NewSubtitleJob {
                input_path: "video.mp4",
                output_path: "video.srt",
                model_id: "tiny",
                language: "id",
                task: SubtitleTask::Transcribe,
            })
            .unwrap();
        db.update_subtitle_job_state(jid, JobStatus::Completed, 1.0, None)
            .unwrap();
        let jobs = db.list_subtitle_jobs().unwrap();
        assert_eq!(jobs[0].status, JobStatus::Completed);
        assert!(db.delete_local_model("tiny").unwrap());
    }
}
