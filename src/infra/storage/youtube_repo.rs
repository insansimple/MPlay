//! Penyimpanan SQLite untuk langganan channel YouTube favorit lokal dan cache feed RSS.

use rusqlite::{OptionalExtension, params};

use crate::domain::{
    storage::StorageError,
    youtube::{YoutubeChannelSub, YoutubeVideoItem},
};

use super::{Database, now_unix_secs};

impl Database {
    /// Menyimpan atau memperbarui satu langganan channel YouTube favorit.
    pub fn upsert_youtube_channel(&self, sub: &YoutubeChannelSub) -> Result<(), StorageError> {
        let now = now_unix_secs();
        let added = if sub.added_at > 0 { sub.added_at } else { now };
        self.conn()
            .execute(
                "INSERT INTO youtube_channels
                    (channel_id, channel_name, channel_url, feed_url, added_at, last_refreshed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(channel_id) DO UPDATE SET
                    channel_name = excluded.channel_name,
                    channel_url = excluded.channel_url,
                    feed_url = excluded.feed_url,
                    last_refreshed_at = MAX(youtube_channels.last_refreshed_at, excluded.last_refreshed_at)",
                params![
                    sub.channel_id,
                    sub.channel_name,
                    sub.channel_url,
                    sub.feed_url,
                    added,
                    sub.last_refreshed_at
                ],
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(())
    }

    /// Menghapus langganan channel beserta cache feed-nya (lewat `ON DELETE CASCADE`).
    pub fn remove_youtube_channel(&self, channel_id: &str) -> Result<(), StorageError> {
        self.conn()
            .execute(
                "DELETE FROM youtube_channels WHERE channel_id = ?1",
                params![channel_id],
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(())
    }

    /// Mengambil seluruh langganan channel YouTube tersimpan berurutan berdasarkan nama.
    pub fn list_youtube_channels(&self) -> Result<Vec<YoutubeChannelSub>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT channel_id, channel_name, channel_url, feed_url, added_at, last_refreshed_at
                 FROM youtube_channels
                 ORDER BY LOWER(channel_name) ASC",
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(YoutubeChannelSub {
                    channel_id: r.get(0)?,
                    channel_name: r.get(1)?,
                    channel_url: r.get(2)?,
                    feed_url: r.get(3)?,
                    added_at: r.get(4)?,
                    last_refreshed_at: r.get(5)?,
                })
            })
            .map_err(|e| StorageError::Database(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| StorageError::Database(e.to_string()))
    }

    /// Mengecek apakah suatu `channel_id` sudah masuk daftar favorit lokal.
    pub fn is_youtube_channel_subscribed(&self, channel_id: &str) -> Result<bool, StorageError> {
        let hit: Option<String> = self
            .conn()
            .query_row(
                "SELECT channel_id FROM youtube_channels WHERE channel_id = ?1",
                params![channel_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(hit.is_some())
    }

    /// Mengganti cache item feed RSS untuk satu `channel_id` secara atomik dalam transaksi.
    pub fn replace_youtube_feed_cache(
        &self,
        channel_id: &str,
        items: &[YoutubeVideoItem],
    ) -> Result<(), StorageError> {
        let now = now_unix_secs();
        let conn = self.conn();
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let res = (|| -> Result<(), StorageError> {
            for item in items {
                conn.execute(
                    "INSERT INTO youtube_feed_cache
                        (video_id, channel_id, channel_name, title, watch_url, duration_secs,
                         duration_label, published_label, view_count_label, thumbnail_url, is_live, cached_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                     ON CONFLICT(video_id) DO UPDATE SET
                        channel_name = excluded.channel_name,
                        title = excluded.title,
                        watch_url = excluded.watch_url,
                        duration_secs = CASE WHEN excluded.duration_secs > 0 THEN excluded.duration_secs ELSE youtube_feed_cache.duration_secs END,
                        duration_label = CASE WHEN excluded.duration_label != '' THEN excluded.duration_label ELSE youtube_feed_cache.duration_label END,
                        published_label = CASE WHEN excluded.published_label != '' THEN excluded.published_label ELSE youtube_feed_cache.published_label END,
                        view_count_label = CASE WHEN excluded.view_count_label != '' THEN excluded.view_count_label ELSE youtube_feed_cache.view_count_label END,
                        thumbnail_url = CASE WHEN excluded.thumbnail_url != '' THEN excluded.thumbnail_url ELSE youtube_feed_cache.thumbnail_url END,
                        is_live = excluded.is_live,
                        cached_at = excluded.cached_at",
                    params![
                        item.video_id,
                        channel_id,
                        item.channel_name,
                        item.title,
                        item.watch_url,
                        i64::try_from(item.duration_secs).unwrap_or(0),
                        item.duration_label,
                        item.published_label,
                        item.view_count_label,
                        item.thumbnail_url,
                        i64::from(item.is_live),
                        now
                    ],
                )
                .map_err(|e| StorageError::Database(e.to_string()))?;
            }
            conn.execute(
                "UPDATE youtube_channels SET last_refreshed_at = ?1 WHERE channel_id = ?2",
                params![now, channel_id],
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                conn.execute_batch("COMMIT;")
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                Ok(())
            }
            Err(err) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(err)
            }
        }
    }

    /// Membaca daftar video feed RSS tersimpan (semua channel atau difilter per `channel_id`).
    pub fn list_youtube_feed_cache(
        &self,
        channel_id: Option<&str>,
    ) -> Result<Vec<YoutubeVideoItem>, StorageError> {
        let mut items = Vec::new();
        let sql = if channel_id.is_some() {
            "SELECT video_id, channel_id, channel_name, title, watch_url, duration_secs,
                    duration_label, published_label, view_count_label, thumbnail_url, is_live
             FROM youtube_feed_cache
             WHERE channel_id = ?1
             ORDER BY published_label DESC, cached_at DESC"
        } else {
            "SELECT video_id, channel_id, channel_name, title, watch_url, duration_secs,
                    duration_label, published_label, view_count_label, thumbnail_url, is_live
             FROM youtube_feed_cache
             ORDER BY published_label DESC, cached_at DESC"
        };
        let mut stmt = self
            .conn()
            .prepare(sql)
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let map_row = |r: &rusqlite::Row<'_>| {
            let dur: i64 = r.get(5)?;
            let live: i64 = r.get(10)?;
            Ok(YoutubeVideoItem {
                video_id: r.get(0)?,
                channel_id: r.get(1)?,
                channel_name: r.get(2)?,
                title: r.get(3)?,
                watch_url: r.get(4)?,
                duration_secs: u64::try_from(dur.max(0)).unwrap_or(0),
                duration_label: r.get(6)?,
                published_label: r.get(7)?,
                view_count_label: r.get(8)?,
                thumbnail_url: r.get(9)?,
                is_live: live != 0,
            })
        };
        let rows = if let Some(cid) = channel_id {
            stmt.query_map(params![cid], map_row)
        } else {
            stmt.query_map([], map_row)
        }
        .map_err(|e| StorageError::Database(e.to_string()))?;
        for row in rows {
            items.push(row.map_err(|e| StorageError::Database(e.to_string()))?);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_youtube_channels_and_feed_cache_with_cascade_delete() {
        let db = Database::open_in_memory().unwrap();
        let sub = YoutubeChannelSub {
            channel_id: "UC_x5XG1OV2P6uZZ5FSM9Ttw".into(),
            channel_name: "Google Dev".into(),
            channel_url: "https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw".into(),
            feed_url:
                "https://www.youtube.com/feeds/videos.xml?channel_id=UC_x5XG1OV2P6uZZ5FSM9Ttw"
                    .into(),
            added_at: 100,
            last_refreshed_at: 0,
        };
        db.upsert_youtube_channel(&sub).unwrap();
        assert!(db.is_youtube_channel_subscribed(&sub.channel_id).unwrap());

        let video = YoutubeVideoItem {
            video_id: "dQw4w9WgXcQ".into(),
            title: "Test Feed Video".into(),
            watch_url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            channel_id: sub.channel_id.clone(),
            channel_name: sub.channel_name.clone(),
            duration_secs: 90,
            duration_label: "01:30".into(),
            published_label: "2026-12-25".into(),
            view_count_label: "1.0 rb x ditonton".into(),
            thumbnail_url: "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into(),
            is_live: false,
        };
        db.replace_youtube_feed_cache(&sub.channel_id, &[video])
            .unwrap();
        let cached = db.list_youtube_feed_cache(None).unwrap();
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].title, "Test Feed Video");

        db.remove_youtube_channel(&sub.channel_id).unwrap();
        assert!(!db.is_youtube_channel_subscribed(&sub.channel_id).unwrap());
        assert!(db.list_youtube_feed_cache(None).unwrap().is_empty());
    }
}
