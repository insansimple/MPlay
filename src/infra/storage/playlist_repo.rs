//! Implementasi `PlaylistRepository` berbasis tabel `playlists` dan `playlist_items`.

use std::collections::HashSet;

use rusqlite::params;

use crate::domain::storage::{
    NewPlaylistItem, Playlist, PlaylistItem, PlaylistKind, PlaylistRepository, StorageError,
};

use super::{Database, now_unix_secs};

impl PlaylistRepository for Database {
    fn create_playlist(&self, name: &str, kind: PlaylistKind) -> Result<Playlist, StorageError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(StorageError::InvalidData(
                "nama playlist tidak boleh kosong".into(),
            ));
        }
        let created_at = now_unix_secs();
        self.conn()
            .execute(
                "INSERT INTO playlists (name, kind, created_at) VALUES (?1, ?2, ?3)",
                params![trimmed, kind.as_str(), created_at],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;

        Ok(Playlist {
            id: self.conn().last_insert_rowid(),
            name: trimmed.to_string(),
            kind,
            created_at,
        })
    }

    fn list_playlists(&self) -> Result<Vec<Playlist>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT id, name, kind, created_at FROM playlists ORDER BY id ASC")
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            let (id, name, raw_kind, created_at) =
                row.map_err(|err| StorageError::Database(err.to_string()))?;
            out.push(Playlist {
                id,
                name,
                kind: PlaylistKind::parse(&raw_kind)?,
                created_at,
            });
        }
        Ok(out)
    }

    fn rename_playlist(&self, id: i64, new_name: &str) -> Result<(), StorageError> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(StorageError::InvalidData(
                "nama playlist baru tidak boleh kosong".into(),
            ));
        }
        let affected = self
            .conn()
            .execute(
                "UPDATE playlists SET name = ?1 WHERE id = ?2",
                params![trimmed, id],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        if affected == 0 {
            return Err(StorageError::NotFound(format!("playlist id={id}")));
        }
        Ok(())
    }

    fn delete_playlist(&self, id: i64) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM playlists WHERE id = ?1", params![id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    fn add_item(&self, item: &NewPlaylistItem<'_>) -> Result<PlaylistItem, StorageError> {
        let next_order: i64 = self
            .conn()
            .query_row(
                "SELECT COALESCE(MAX(order_index) + 1, 0) FROM playlist_items WHERE playlist_id = ?1",
                params![item.playlist_id],
                |row| row.get(0),
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let duration_ms = item.duration_ms.max(0);

        self.conn()
            .execute(
                "INSERT INTO playlist_items (playlist_id, uri, title, order_index, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    item.playlist_id,
                    item.uri,
                    item.title,
                    next_order,
                    duration_ms
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;

        Ok(PlaylistItem {
            id: self.conn().last_insert_rowid(),
            playlist_id: item.playlist_id,
            uri: item.uri.to_string(),
            title: item.title.to_string(),
            order_index: next_order,
            duration_ms,
        })
    }

    fn list_items(&self, playlist_id: i64) -> Result<Vec<PlaylistItem>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, playlist_id, uri, title, order_index, duration_ms
                 FROM playlist_items
                 WHERE playlist_id = ?1
                 ORDER BY order_index ASC, id ASC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let rows = stmt
            .query_map(params![playlist_id], |row| {
                Ok(PlaylistItem {
                    id: row.get(0)?,
                    playlist_id: row.get(1)?,
                    uri: row.get(2)?,
                    title: row.get(3)?,
                    order_index: row.get(4)?,
                    duration_ms: row.get(5)?,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|err| StorageError::Database(err.to_string()))?);
        }
        Ok(out)
    }

    fn remove_item(&self, item_id: i64) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM playlist_items WHERE id = ?1", params![item_id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    fn reorder_items(&self, playlist_id: i64, ordered_ids: &[i64]) -> Result<(), StorageError> {
        let unique: HashSet<i64> = ordered_ids.iter().copied().collect();
        if unique.len() != ordered_ids.len() {
            return Err(StorageError::InvalidData(
                "daftar urutan item mengandung id duplikat".into(),
            ));
        }

        let tx = self
            .conn()
            .unchecked_transaction()
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let existing_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?1",
                params![playlist_id],
                |row| row.get(0),
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        if i64::try_from(ordered_ids.len()).unwrap_or(-1) != existing_count {
            return Err(StorageError::InvalidData(
                "jumlah item urutan tidak sesuai dengan isi playlist".into(),
            ));
        }

        for (idx, item_id) in ordered_ids.iter().enumerate() {
            let order_index =
                i64::try_from(idx).map_err(|err| StorageError::InvalidData(err.to_string()))?;
            let updated = tx
                .execute(
                    "UPDATE playlist_items SET order_index = ?1 WHERE id = ?2 AND playlist_id = ?3",
                    params![order_index, item_id, playlist_id],
                )
                .map_err(|err| StorageError::Database(err.to_string()))?;
            if updated != 1 {
                return Err(StorageError::InvalidData(format!(
                    "item id={item_id} bukan anggota playlist id={playlist_id}"
                )));
            }
        }

        tx.commit()
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_and_cascade_delete_work() {
        let db = Database::open_in_memory().unwrap();
        let pl = db.create_playlist("Favorit", PlaylistKind::Audio).unwrap();
        assert!(db.create_playlist("   ", PlaylistKind::Mixed).is_err());

        db.rename_playlist(pl.id, "Musik").unwrap();
        assert_eq!(db.list_playlists().unwrap()[0].name, "Musik");
        assert!(db.rename_playlist(999, "X").is_err());

        let item = db
            .add_item(&NewPlaylistItem {
                playlist_id: pl.id,
                uri: "song1.flac",
                title: "Lagu 1",
                duration_ms: 180_000,
            })
            .unwrap();
        assert_eq!(db.list_items(pl.id).unwrap().len(), 1);
        assert!(db.delete_playlist(pl.id).unwrap());
        assert!(db.list_items(pl.id).unwrap().is_empty());
        assert!(!db.remove_item(item.id).unwrap());
    }

    #[test]
    fn reorder_is_atomic_and_rolls_back_on_invalid_id() {
        let db = Database::open_in_memory().unwrap();
        let pl1 = db.create_playlist("Satu", PlaylistKind::Audio).unwrap();
        let pl2 = db.create_playlist("Dua", PlaylistKind::Audio).unwrap();

        let a = db
            .add_item(&NewPlaylistItem {
                playlist_id: pl1.id,
                uri: "a.mp3",
                title: "A",
                duration_ms: 1000,
            })
            .unwrap();
        let b = db
            .add_item(&NewPlaylistItem {
                playlist_id: pl1.id,
                uri: "b.mp3",
                title: "B",
                duration_ms: 1000,
            })
            .unwrap();
        let other = db
            .add_item(&NewPlaylistItem {
                playlist_id: pl2.id,
                uri: "c.mp3",
                title: "C",
                duration_ms: 1000,
            })
            .unwrap();

        db.reorder_items(pl1.id, &[b.id, a.id]).unwrap();
        let after_ok: Vec<i64> = db
            .list_items(pl1.id)
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(after_ok, vec![b.id, a.id]);

        // Gagal: mengandung ID milik playlist lain -> transaksi otomatis rollback.
        assert!(db.reorder_items(pl1.id, &[other.id, a.id]).is_err());
        // Gagal: duplikat.
        assert!(db.reorder_items(pl1.id, &[a.id, a.id]).is_err());
        // Urutan tetap tidak berubah.
        let after_err: Vec<i64> = db
            .list_items(pl1.id)
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(after_err, vec![b.id, a.id]);
    }
}
