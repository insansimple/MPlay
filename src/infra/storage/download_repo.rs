//! Repository SQLite persisten untuk tugas Download Manager dan segmen HTTP Range (Plan 29).

use std::path::PathBuf;

use rusqlite::{OptionalExtension, params};

use crate::domain::{
    downloader::{
        DownloadCategory, DownloadEngineKind, DownloadSegment, DownloadStatus, DownloadTask,
    },
    storage::StorageError,
};

use super::Database;

impl Database {
    pub fn insert_download_task(&self, task: &DownloadTask) -> Result<i64, StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        tx.execute(
            "INSERT INTO download_tasks (
                url, title, filename, target_dir, category, engine_kind, status,
                total_bytes, downloaded_bytes, supports_range, etag, referer, user_agent,
                custom_headers_json, quality_preset, error_message, created_at, completed_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                task.url,
                task.title,
                task.filename,
                task.target_dir.to_string_lossy().as_ref(),
                task.category.as_str(),
                task.engine_kind.as_str(),
                task.status.as_str(),
                i64::try_from(task.total_bytes).unwrap_or(i64::MAX),
                i64::try_from(task.downloaded_bytes).unwrap_or(i64::MAX),
                i64::from(task.supports_range),
                task.etag,
                task.referer,
                task.user_agent,
                task.custom_headers_json,
                task.quality_preset,
                task.error_message,
                task.created_at,
                task.completed_at,
            ],
        )
        .map_err(|e| StorageError::Database(e.to_string()))?;
        let id = tx.last_insert_rowid();
        save_segments_tx(&tx, id, &task.segments)?;
        tx.commit()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(id)
    }

    pub fn list_download_tasks(&self) -> Result<Vec<DownloadTask>, StorageError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, url, title, filename, target_dir, category, engine_kind, status,
                        total_bytes, downloaded_bytes, supports_range, etag, referer, user_agent,
                        custom_headers_json, quality_preset, error_message, created_at, completed_at
                 FROM download_tasks
                 ORDER BY created_at DESC, id DESC",
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let rows = stmt
            .query_map([], |row| {
                Ok(DownloadTask {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    filename: row.get(3)?,
                    target_dir: PathBuf::from(row.get::<_, String>(4)?),
                    category: DownloadCategory::parse(&row.get::<_, String>(5)?),
                    engine_kind: DownloadEngineKind::parse(&row.get::<_, String>(6)?),
                    status: DownloadStatus::parse(&row.get::<_, String>(7)?),
                    total_bytes: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
                    downloaded_bytes: u64::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
                    speed_bps: 0,
                    eta_secs: 0,
                    active_connections: 0,
                    supports_range: row.get::<_, i64>(10)? != 0,
                    etag: row.get(11)?,
                    referer: row.get(12)?,
                    user_agent: row.get(13)?,
                    custom_headers_json: row.get(14)?,
                    quality_preset: row.get(15)?,
                    error_message: row.get(16)?,
                    created_at: row.get(17)?,
                    completed_at: row.get(18)?,
                    segments: Vec::new(),
                })
            })
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let mut tasks = Vec::new();
        for r in rows {
            let mut task = r.map_err(|e| StorageError::Database(e.to_string()))?;
            task.segments = self.load_download_segments(task.id)?;
            tasks.push(task);
        }
        Ok(tasks)
    }

    pub fn load_download_segments(
        &self,
        task_id: i64,
    ) -> Result<Vec<DownloadSegment>, StorageError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seg_index, start_byte, end_byte, downloaded_bytes, done
                 FROM download_segments
                 WHERE task_id = ?1
                 ORDER BY seg_index ASC",
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let rows = stmt
            .query_map([task_id], |row| {
                Ok(DownloadSegment {
                    index: u8::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    start_byte: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    end_byte: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    downloaded_bytes: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                    done: row.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| StorageError::Database(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn save_download_task_state(&self, task: &DownloadTask) -> Result<(), StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        tx.execute(
            "UPDATE download_tasks
             SET filename = ?1, category = ?2, engine_kind = ?3, status = ?4,
                 total_bytes = ?5, downloaded_bytes = ?6, supports_range = ?7,
                 etag = ?8, error_message = ?9, completed_at = ?10
             WHERE id = ?11",
            params![
                task.filename,
                task.category.as_str(),
                task.engine_kind.as_str(),
                task.status.as_str(),
                i64::try_from(task.total_bytes).unwrap_or(i64::MAX),
                i64::try_from(task.downloaded_bytes).unwrap_or(i64::MAX),
                i64::from(task.supports_range),
                task.etag,
                task.error_message,
                task.completed_at,
                task.id,
            ],
        )
        .map_err(|e| StorageError::Database(e.to_string()))?;
        save_segments_tx(&tx, task.id, &task.segments)?;
        tx.commit()
            .map_err(|e| StorageError::Database(e.to_string()))
    }

    pub fn recover_interrupted_downloads(&self) -> Result<usize, StorageError> {
        let changed = self
            .conn
            .execute(
                "UPDATE download_tasks SET status = 'paused'
                 WHERE status IN ('probing', 'downloading', 'merging')",
                [],
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(changed)
    }

    pub fn delete_download_task(&self, id: i64) -> Result<(), StorageError> {
        let _ = self
            .conn
            .execute("DELETE FROM download_tasks WHERE id = ?1", [id])
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn clear_finished_downloads(&self) -> Result<usize, StorageError> {
        self.conn
            .execute(
                "DELETE FROM download_tasks WHERE status IN ('completed', 'canceled')",
                [],
            )
            .map_err(|e| StorageError::Database(e.to_string()))
    }

    #[allow(dead_code)]
    pub fn find_download_task(&self, id: i64) -> Result<Option<DownloadTask>, StorageError> {
        let list = self.list_download_tasks()?;
        Ok(list.into_iter().find(|t| t.id == id))
    }

    #[allow(dead_code)]
    pub fn latest_download_status(&self, id: i64) -> Result<Option<DownloadStatus>, StorageError> {
        self.conn
            .query_row(
                "SELECT status FROM download_tasks WHERE id = ?1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map(|opt| opt.map(|s| DownloadStatus::parse(&s)))
            .map_err(|e| StorageError::Database(e.to_string()))
    }
}

fn save_segments_tx(
    tx: &rusqlite::Transaction<'_>,
    task_id: i64,
    segments: &[DownloadSegment],
) -> Result<(), StorageError> {
    tx.execute(
        "DELETE FROM download_segments WHERE task_id = ?1",
        [task_id],
    )
    .map_err(|e| StorageError::Database(e.to_string()))?;
    if segments.is_empty() {
        return Ok(());
    }
    let mut stmt = tx
        .prepare(
            "INSERT INTO download_segments (task_id, seg_index, start_byte, end_byte, downloaded_bytes, done)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(|e| StorageError::Database(e.to_string()))?;
    for seg in segments {
        stmt.execute(params![
            task_id,
            i64::from(seg.index),
            i64::try_from(seg.start_byte).unwrap_or(i64::MAX),
            i64::try_from(seg.end_byte).unwrap_or(i64::MAX),
            i64::try_from(seg.downloaded_bytes).unwrap_or(i64::MAX),
            i64::from(seg.done),
        ])
        .map_err(|e| StorageError::Database(e.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_segments_and_startup_recovery_work() {
        let db = Database::open_in_memory().unwrap();
        let mut task = DownloadTask {
            id: 0,
            url: "https://cdn.example.com/movie.mp4".into(),
            title: "Movie".into(),
            filename: "movie.mp4".into(),
            target_dir: PathBuf::from("D:\\Downloads"),
            category: DownloadCategory::Video,
            engine_kind: DownloadEngineKind::HttpMulti,
            status: DownloadStatus::Downloading,
            total_bytes: 1000,
            downloaded_bytes: 250,
            speed_bps: 0,
            eta_secs: 0,
            active_connections: 2,
            supports_range: true,
            etag: Some("\"abc\"".into()),
            referer: None,
            user_agent: None,
            custom_headers_json: None,
            quality_preset: None,
            error_message: None,
            created_at: 100,
            completed_at: None,
            segments: vec![
                DownloadSegment {
                    index: 0,
                    start_byte: 0,
                    end_byte: 499,
                    downloaded_bytes: 250,
                    done: false,
                },
                DownloadSegment {
                    index: 1,
                    start_byte: 500,
                    end_byte: 999,
                    downloaded_bytes: 0,
                    done: false,
                },
            ],
        };

        let id = db.insert_download_task(&task).unwrap();
        task.id = id;
        assert_eq!(db.recover_interrupted_downloads().unwrap(), 1);
        let loaded = db.list_download_tasks().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].status, DownloadStatus::Paused);
        assert_eq!(loaded[0].segments.len(), 2);

        task.status = DownloadStatus::Completed;
        task.downloaded_bytes = 1000;
        db.save_download_task_state(&task).unwrap();
        assert_eq!(db.clear_finished_downloads().unwrap(), 1);
        assert!(db.list_download_tasks().unwrap().is_empty());
    }
}
