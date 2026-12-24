//! Implementasi repository SQLite untuk `stream_sources`, `channels`, dan `epg_programs` (Plan 11).

use std::collections::HashSet;

use rusqlite::params;

use crate::domain::{
    storage::StorageError,
    stream::{Channel, EpgProgram, StreamKind, StreamStatus},
};

use super::{Database, now_unix_secs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStreamSource {
    pub id: i64,
    pub name: String,
    pub source_type: String,
    pub url_or_path: String,
    pub user_agent: Option<String>,
    pub last_synced_at: Option<i64>,
    pub auto_refresh: bool,
}

#[derive(Debug, Clone)]
pub struct NewStreamSource<'a> {
    pub name: &'a str,
    pub source_type: &'a str,
    pub url_or_path: &'a str,
    pub user_agent: Option<&'a str>,
    pub auto_refresh: bool,
}

impl Database {
    pub fn upsert_stream_source(
        &self,
        src: &NewStreamSource<'_>,
    ) -> Result<StoredStreamSource, StorageError> {
        let name = src.name.trim();
        let loc = src.url_or_path.trim();
        if name.is_empty() || loc.is_empty() {
            return Err(StorageError::InvalidData(
                "nama dan URL/path sumber streaming tidak boleh kosong".into(),
            ));
        }
        let stype = match src.source_type {
            "m3u" | "epg" => src.source_type,
            other => {
                return Err(StorageError::InvalidData(format!(
                    "tipe sumber streaming tidak valid: {other}"
                )));
            }
        };
        let auto = i64::from(src.auto_refresh);
        self.conn()
            .execute(
                "INSERT INTO stream_sources (name, source_type, url_or_path, user_agent, auto_refresh)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(url_or_path) DO UPDATE SET
                    name = excluded.name,
                    source_type = excluded.source_type,
                    user_agent = excluded.user_agent,
                    auto_refresh = excluded.auto_refresh",
                params![name, stype, loc, src.user_agent, auto],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;

        self.conn()
            .query_row(
                "SELECT id, name, source_type, url_or_path, user_agent, last_synced_at, auto_refresh
                 FROM stream_sources WHERE url_or_path = ?1",
                params![loc],
                |row| {
                    let ar: i64 = row.get(6)?;
                    Ok(StoredStreamSource {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        source_type: row.get(2)?,
                        url_or_path: row.get(3)?,
                        user_agent: row.get(4)?,
                        last_synced_at: row.get(5)?,
                        auto_refresh: ar != 0,
                    })
                },
            )
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn list_stream_sources(&self) -> Result<Vec<StoredStreamSource>, StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT id, name, source_type, url_or_path, user_agent, last_synced_at, auto_refresh
                 FROM stream_sources ORDER BY id ASC",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map([], |row| {
                let ar: i64 = row.get(6)?;
                Ok(StoredStreamSource {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    source_type: row.get(2)?,
                    url_or_path: row.get(3)?,
                    user_agent: row.get(4)?,
                    last_synced_at: row.get(5)?,
                    auto_refresh: ar != 0,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn delete_stream_source(&self, source_id: i64) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute(
                "DELETE FROM stream_sources WHERE id = ?1",
                params![source_id],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    /// Sinkronisasi massal channel untuk satu sumber dalam satu transaksi SQLite
    /// sambil mempertahankan flag `is_favorite` pengguna berdasarkan `stream_url`.
    pub fn sync_channels_for_source(
        &self,
        source_id: i64,
        channels: &[Channel],
    ) -> Result<usize, StorageError> {
        let tx = self
            .conn()
            .unchecked_transaction()
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut favorites: HashSet<String> = HashSet::new();
        {
            let mut stmt = tx
                .prepare("SELECT stream_url FROM channels WHERE source_id = ?1 AND is_favorite = 1")
                .map_err(|err| StorageError::Database(err.to_string()))?;
            let rows = stmt
                .query_map(params![source_id], |row| row.get::<_, String>(0))
                .map_err(|err| StorageError::Database(err.to_string()))?;
            for url in rows {
                favorites.insert(url.map_err(|err| StorageError::Database(err.to_string()))?);
            }
        }

        tx.execute(
            "DELETE FROM channels WHERE source_id = ?1",
            params![source_id],
        )
        .map_err(|err| StorageError::Database(err.to_string()))?;

        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT INTO channels
                        (source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                )
                .map_err(|err| StorageError::Database(err.to_string()))?;
            for ch in channels {
                let fav = i64::from(ch.is_favorite || favorites.contains(&ch.stream_url));
                insert
                    .execute(params![
                        source_id,
                        ch.kind.as_str(),
                        ch.name,
                        ch.group_title,
                        ch.stream_url,
                        ch.logo_url,
                        ch.tvg_id,
                        fav,
                        status_as_str(ch.status),
                    ])
                    .map_err(|err| StorageError::Database(err.to_string()))?;
            }
        }

        tx.execute(
            "UPDATE stream_sources SET last_synced_at = ?1 WHERE id = ?2",
            params![now_unix_secs(), source_id],
        )
        .map_err(|err| StorageError::Database(err.to_string()))?;

        tx.commit()
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(channels.len())
    }

    pub fn list_channels(&self, source_id: Option<i64>) -> Result<Vec<Channel>, StorageError> {
        let sql = if source_id.is_some() {
            "SELECT id, source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status
             FROM channels WHERE source_id = ?1 ORDER BY name ASC"
        } else {
            "SELECT id, source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status
             FROM channels ORDER BY name ASC"
        };
        let mut stmt = self
            .conn()
            .prepare(sql)
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let map_row = |row: &rusqlite::Row<'_>| {
            let raw_kind: String = row.get(2)?;
            let fav: i64 = row.get(8)?;
            let raw_status: String = row.get(9)?;
            Ok(Channel {
                id: row.get(0)?,
                source_id: row.get(1)?,
                kind: if raw_kind == "radio" {
                    StreamKind::Radio
                } else {
                    StreamKind::Tv
                },
                name: row.get(3)?,
                tvg_id: row.get(7)?,
                tvg_name: None,
                group_title: row.get(4)?,
                country: None,
                logo_url: row.get(6)?,
                stream_url: row.get(5)?,
                is_favorite: fav != 0,
                status: parse_status(&raw_status),
            })
        };
        let out = match source_id {
            Some(sid) => stmt
                .query_map(params![sid], map_row)
                .map_err(|err| StorageError::Database(err.to_string()))?
                .collect::<Result<Vec<_>, _>>(),
            None => stmt
                .query_map([], map_row)
                .map_err(|err| StorageError::Database(err.to_string()))?
                .collect::<Result<Vec<_>, _>>(),
        };
        out.map_err(|err| StorageError::Database(err.to_string()))
    }

    pub fn set_channel_favorite(
        &self,
        channel_id: i64,
        favorite: bool,
    ) -> Result<(), StorageError> {
        self.conn()
            .execute(
                "UPDATE channels SET is_favorite = ?1 WHERE id = ?2",
                params![i64::from(favorite), channel_id],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    pub fn update_channel_status(
        &self,
        channel_id: i64,
        status: StreamStatus,
    ) -> Result<(), StorageError> {
        self.conn()
            .execute(
                "UPDATE channels SET status = ?1 WHERE id = ?2",
                params![status_as_str(status), channel_id],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    /// Membersihkan jadwal kedaluwarsa (`end_ts < prune_before_ts`) lalu memasukkan jadwal baru
    /// dalam satu transaksi SQLite.
    pub fn sync_epg_programs(
        &self,
        programs: &[EpgProgram],
        prune_before_ts: i64,
    ) -> Result<usize, StorageError> {
        let tx = self
            .conn()
            .unchecked_transaction()
            .map_err(|err| StorageError::Database(err.to_string()))?;
        tx.execute(
            "DELETE FROM epg_programs WHERE end_ts < ?1",
            params![prune_before_ts],
        )
        .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut inserted = 0usize;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO epg_programs (tvg_id, title, description, start_ts, end_ts)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|err| StorageError::Database(err.to_string()))?;
            for prog in programs {
                if prog.end_ts < prune_before_ts || prog.end_ts < prog.start_ts {
                    continue;
                }
                stmt.execute(params![
                    prog.channel_tvg_id,
                    prog.title,
                    prog.description.as_deref().unwrap_or(""),
                    prog.start_ts,
                    prog.end_ts,
                ])
                .map_err(|err| StorageError::Database(err.to_string()))?;
                inserted += 1;
            }
        }
        tx.commit()
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(inserted)
    }

    pub fn query_epg_now_next(
        &self,
        tvg_id: &str,
        now_ts: i64,
    ) -> Result<(Option<EpgProgram>, Option<EpgProgram>), StorageError> {
        let mut stmt = self
            .conn()
            .prepare(
                "SELECT tvg_id, title, description, start_ts, end_ts
                 FROM epg_programs
                 WHERE tvg_id = ?1 AND end_ts > ?2
                 ORDER BY start_ts ASC
                 LIMIT 2",
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        let rows = stmt
            .query_map(params![tvg_id, now_ts], |row| {
                let desc: String = row.get(2)?;
                Ok(EpgProgram {
                    channel_tvg_id: row.get(0)?,
                    title: row.get(1)?,
                    description: (!desc.is_empty()).then_some(desc),
                    start_ts: row.get(3)?,
                    end_ts: row.get(4)?,
                })
            })
            .map_err(|err| StorageError::Database(err.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let mut now_prog = None;
        let mut next_prog = None;
        for p in rows {
            if p.start_ts <= now_ts && now_ts < p.end_ts {
                now_prog = Some(p);
            } else if p.start_ts > now_ts && next_prog.is_none() {
                next_prog = Some(p);
            }
        }
        Ok((now_prog, next_prog))
    }
}

fn status_as_str(s: StreamStatus) -> &'static str {
    match s {
        StreamStatus::Unknown => "unknown",
        StreamStatus::Checking => "checking",
        StreamStatus::Live => "live",
        StreamStatus::Buffering => "buffering",
        StreamStatus::Offline => "offline",
        StreamStatus::Error => "error",
    }
}

fn parse_status(raw: &str) -> StreamStatus {
    match raw {
        "checking" => StreamStatus::Checking,
        "live" => StreamStatus::Live,
        "buffering" => StreamStatus::Buffering,
        "offline" => StreamStatus::Offline,
        "error" => StreamStatus::Error,
        _ => StreamStatus::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_five_thousand_channels_and_preserves_favorites() {
        let db = Database::open_in_memory().unwrap();
        let src = db
            .upsert_stream_source(&NewStreamSource {
                name: "IPTV Test",
                source_type: "m3u",
                url_or_path: "https://iptv.test/list.m3u",
                user_agent: Some("MPlayTest/1.0"),
                auto_refresh: true,
            })
            .unwrap();

        let batch: Vec<Channel> = (0..5_000)
            .map(|i| Channel {
                id: 0,
                source_id: Some(src.id),
                kind: if i % 4 == 0 {
                    StreamKind::Radio
                } else {
                    StreamKind::Tv
                },
                name: format!("Channel {i}"),
                tvg_id: Some(format!("ch.{i}")),
                tvg_name: None,
                group_title: "General".into(),
                country: None,
                logo_url: None,
                stream_url: format!("https://s.test/{i}.m3u8"),
                is_favorite: false,
                status: StreamStatus::Unknown,
            })
            .collect();

        assert_eq!(db.sync_channels_for_source(src.id, &batch).unwrap(), 5_000);
        let list = db.list_channels(Some(src.id)).unwrap();
        assert_eq!(list.len(), 5_000);

        let fav_url = list[0].stream_url.clone();
        db.set_channel_favorite(list[0].id, true).unwrap();
        db.update_channel_status(list[0].id, StreamStatus::Live)
            .unwrap();

        // Refresh ulang playlist: favorit harus tetap bertahan.
        db.sync_channels_for_source(src.id, &batch[..10]).unwrap();
        let after = db.list_channels(Some(src.id)).unwrap();
        assert_eq!(after.len(), 10);
        assert!(
            after
                .iter()
                .find(|c| c.stream_url == fav_url)
                .unwrap()
                .is_favorite
        );
    }

    #[test]
    fn prunes_expired_epg_and_queries_now_next() {
        let db = Database::open_in_memory().unwrap();
        let progs = vec![
            EpgProgram {
                channel_tvg_id: "tvri".into(),
                start_ts: 100,
                end_ts: 200,
                title: "Kedaluwarsa".into(),
                description: None,
            },
            EpgProgram {
                channel_tvg_id: "tvri".into(),
                start_ts: 1_000,
                end_ts: 2_000,
                title: "Sekarang".into(),
                description: Some("Detail".into()),
            },
            EpgProgram {
                channel_tvg_id: "tvri".into(),
                start_ts: 2_000,
                end_ts: 3_000,
                title: "Berikutnya".into(),
                description: None,
            },
        ];
        assert_eq!(db.sync_epg_programs(&progs, 500).unwrap(), 2);
        let (now, next) = db.query_epg_now_next("tvri", 1_500).unwrap();
        assert_eq!(now.unwrap().title, "Sekarang");
        assert_eq!(next.unwrap().title, "Berikutnya");
    }
}
