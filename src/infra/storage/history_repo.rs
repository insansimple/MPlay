//! Implementasi `HistoryRepository` berbasis tabel `media_history`.

use rusqlite::{OptionalExtension, params};

use crate::domain::storage::{
    HistoryRepository, MediaHistoryEntry, MediaType, StorageError, clamp_position_ms,
};

use super::Database;

impl HistoryRepository for Database {
    fn upsert_entry(&self, entry: &MediaHistoryEntry) -> Result<(), StorageError> {
        let duration_ms = entry.duration_ms.max(0);
        let position_ms = clamp_position_ms(entry.last_position_ms, duration_ms);

        self.conn()
            .execute(
                "INSERT INTO media_history
                    (path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)
                 ON CONFLICT(path_or_url) DO UPDATE SET
                    media_type = excluded.media_type,
                    title = excluded.title,
                    last_position_ms = excluded.last_position_ms,
                    duration_ms = excluded.duration_ms,
                    play_count = media_history.play_count + 1,
                    last_played_at = excluded.last_played_at",
                params![
                    entry.path_or_url,
                    entry.media_type.as_str(),
                    entry.title,
                    position_ms,
                    duration_ms,
                    entry.last_played_at,
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    fn get_resume_position(&self, path_or_url: &str) -> Result<Option<i64>, StorageError> {
        self.conn()
            .query_row(
                "SELECT last_position_ms FROM media_history WHERE path_or_url = ?1",
                params![path_or_url],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    fn list_recent(&self, limit: usize) -> Result<Vec<MediaHistoryEntry>, StorageError> {
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at
                 FROM media_history
                 ORDER BY last_played_at DESC, id DESC
                 LIMIT ?1",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let rows = stmt
            .query_map(params![limit_i64], |row| {
                let raw_type: String = row.get(1)?;
                Ok((
                    row.get::<_, String>(0)?,
                    raw_type,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (path_or_url, raw_type, title, last_position_ms, duration_ms, play_count, ts) =
                row.map_err(|err| StorageError::Database(err.to_string()))?;
            out.push(MediaHistoryEntry {
                path_or_url,
                media_type: MediaType::parse(&raw_type)?,
                title,
                last_position_ms,
                duration_ms,
                play_count,
                last_played_at: ts,
            });
        }
        Ok(out)
    }

    fn delete_entry(&self, path_or_url: &str) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute(
                "DELETE FROM media_history WHERE path_or_url = ?1",
                params![path_or_url],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    fn clear_history(&self) -> Result<(), StorageError> {
        self.conn()
            .execute("DELETE FROM media_history", [])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(path: &str, pos: i64, dur: i64, ts: i64) -> MediaHistoryEntry {
        MediaHistoryEntry {
            path_or_url: path.into(),
            media_type: MediaType::Video,
            title: path.into(),
            last_position_ms: pos,
            duration_ms: dur,
            play_count: 1,
            last_played_at: ts,
        }
    }

    #[test]
    fn upserts_clamps_position_and_orders_by_last_played() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_entry(&sample_entry("a.mp4", -100, 10_000, 100))
            .unwrap();
        db.upsert_entry(&sample_entry("b.mp4", 99_999, 10_000, 200))
            .unwrap();
        db.upsert_entry(&sample_entry("a.mp4", 4_500, 10_000, 300))
            .unwrap();

        assert_eq!(db.get_resume_position("a.mp4").unwrap(), Some(4_500));
        assert_eq!(db.get_resume_position("b.mp4").unwrap(), Some(10_000));
        assert_eq!(db.get_resume_position("missing.mp4").unwrap(), None);

        let recent = db.list_recent(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].path_or_url, "a.mp4");
        assert_eq!(recent[0].play_count, 2);
        assert_eq!(recent[1].path_or_url, "b.mp4");
    }

    #[test]
    fn deletes_single_and_clears_all() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_entry(&sample_entry("a.mp4", 1_000, 5_000, 10))
            .unwrap();
        db.upsert_entry(&sample_entry("b.mp4", 2_000, 5_000, 20))
            .unwrap();

        assert!(db.delete_entry("a.mp4").unwrap());
        assert!(!db.delete_entry("a.mp4").unwrap());
        db.clear_history().unwrap();
        assert!(db.list_recent(10).unwrap().is_empty());
    }

    #[test]
    fn upserts_image_history_entry_and_increments_play_count() {
        let db = Database::open_in_memory().unwrap();
        let img = MediaHistoryEntry {
            path_or_url: "D:\\Foto\\Sunset.png".into(),
            media_type: MediaType::Image,
            title: "Sunset.png".into(),
            last_position_ms: 0,
            duration_ms: 0,
            play_count: 1,
            last_played_at: 500,
        };
        db.upsert_entry(&img).unwrap();
        db.upsert_entry(&MediaHistoryEntry {
            last_played_at: 600,
            ..img
        })
        .unwrap();

        let recent = db.list_recent(10).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].media_type, MediaType::Image);
        assert_eq!(recent[0].play_count, 2);
        assert_eq!(recent[0].last_played_at, 600);
    }
}
