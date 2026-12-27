//! Implementasi repository SQLite untuk `stream_sources`, `channels`, dan `epg_programs` (Plan 11).

use std::collections::HashMap;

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
    /// sambil mempertahankan flag `is_favorite` dan `last_watched_at` berdasarkan `stream_url`.
    pub fn sync_channels_for_source(
        &self,
        source_id: i64,
        channels: &[Channel],
    ) -> Result<usize, StorageError> {
        let tx = self
            .conn()
            .unchecked_transaction()
            .map_err(|err| StorageError::Database(err.to_string()))?;

        let preserved = collect_preserved_channel_prefs(&tx, source_id)?;
        tx.execute(
            "DELETE FROM channels WHERE source_id = ?1",
            params![source_id],
        )
        .map_err(|err| StorageError::Database(err.to_string()))?;

        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT INTO channels
                        (source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status, last_watched_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(|err| StorageError::Database(err.to_string()))?;
            for ch in channels {
                let (prev_fav, prev_watched) =
                    preserved.get(&ch.stream_url).copied().unwrap_or((false, 0));
                let fav = i64::from(ch.is_favorite || prev_fav);
                let watched = ch.last_watched_at.unwrap_or(0).max(prev_watched);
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
                        watched,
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
            "SELECT id, source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status, last_watched_at
             FROM channels WHERE source_id = ?1 ORDER BY name ASC"
        } else {
            "SELECT id, source_id, kind, name, group_name, stream_url, logo_url, tvg_id, is_favorite, status, last_watched_at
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
            let watched: i64 = row.get(10)?;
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
                last_watched_at: (watched > 0).then_some(watched),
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

    pub fn update_channel_details(
        &self,
        channel_id: i64,
        name: &str,
        group: &str,
        kind: StreamKind,
        stream_url: &str,
    ) -> Result<(), StorageError> {
        let affected = self
            .conn()
            .execute(
                "UPDATE channels
                 SET name = ?1, group_name = ?2, kind = ?3, stream_url = ?4
                 WHERE id = ?5",
                params![
                    name.trim(),
                    group.trim(),
                    kind.as_str(),
                    stream_url.trim(),
                    channel_id
                ],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        if affected == 0 {
            return Err(StorageError::NotFound(format!(
                "saluran id={channel_id} tidak ditemukan"
            )));
        }
        Ok(())
    }

    pub fn delete_channel(&self, channel_id: i64) -> Result<bool, StorageError> {
        let affected = self
            .conn()
            .execute("DELETE FROM channels WHERE id = ?1", params![channel_id])
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(affected > 0)
    }

    pub fn touch_channel_watched(&self, channel_id: i64, ts: i64) -> Result<(), StorageError> {
        self.conn()
            .execute(
                "UPDATE channels SET last_watched_at = ?1 WHERE id = ?2",
                params![ts.max(0), channel_id],
            )
            .map_err(|err| StorageError::Database(err.to_string()))?;
        Ok(())
    }

    pub fn delete_channels_by_statuses(
        &self,
        statuses: &[StreamStatus],
    ) -> Result<usize, StorageError> {
        if statuses.is_empty() {
            return Ok(0);
        }
        let labels: Vec<&str> = statuses.iter().map(|s| status_as_str(*s)).collect();
        let placeholders = (1..=labels.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("DELETE FROM channels WHERE status IN ({placeholders})");
        self.conn()
            .execute(&sql, rusqlite::params_from_iter(labels))
            .map_err(|err| StorageError::Database(err.to_string()))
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

fn collect_preserved_channel_prefs(
    tx: &rusqlite::Transaction<'_>,
    source_id: i64,
) -> Result<HashMap<String, (bool, i64)>, StorageError> {
    let mut map = HashMap::new();
    let mut stmt = tx
        .prepare(
            "SELECT stream_url, is_favorite, last_watched_at
             FROM channels
             WHERE source_id = ?1 AND (is_favorite = 1 OR last_watched_at > 0)",
        )
        .map_err(|err| StorageError::Database(err.to_string()))?;
    let rows = stmt
        .query_map(params![source_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)? != 0,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|err| StorageError::Database(err.to_string()))?;
    for row in rows {
        let (url, fav, watched) = row.map_err(|err| StorageError::Database(err.to_string()))?;
        map.insert(url, (fav, watched));
    }
    Ok(map)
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
#[path = "stream_repo_tests.rs"]
mod tests;
