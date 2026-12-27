//! Skema migrasi berversi SQLite untuk seluruh 11 tabel PRD §8.

use rusqlite::Connection;

use crate::domain::storage::StorageError;

struct Migration {
    version: i64,
    name: &'static str,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: r#"
        CREATE TABLE IF NOT EXISTS media_history (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            path_or_url      TEXT NOT NULL UNIQUE,
            media_type       TEXT NOT NULL CHECK (media_type IN ('video', 'audio', 'image', 'stream')),
            title            TEXT NOT NULL,
            last_position_ms INTEGER NOT NULL DEFAULT 0 CHECK (last_position_ms >= 0),
            duration_ms      INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
            play_count       INTEGER NOT NULL DEFAULT 1 CHECK (play_count >= 1),
            last_played_at   INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS playlists (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            name       TEXT NOT NULL,
            kind       TEXT NOT NULL CHECK (kind IN ('video', 'audio', 'mixed')),
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS playlist_items (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            uri         TEXT NOT NULL,
            title       TEXT NOT NULL,
            order_index INTEGER NOT NULL CHECK (order_index >= 0),
            duration_ms INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0)
        );

        CREATE TABLE IF NOT EXISTS stream_sources (
            id             INTEGER PRIMARY KEY AUTOINCREMENT,
            name           TEXT NOT NULL,
            source_type    TEXT NOT NULL CHECK (source_type IN ('m3u', 'epg')),
            url_or_path    TEXT NOT NULL UNIQUE,
            user_agent     TEXT,
            last_synced_at INTEGER,
            auto_refresh   INTEGER NOT NULL DEFAULT 0 CHECK (auto_refresh IN (0, 1))
        );

        CREATE TABLE IF NOT EXISTS channels (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            source_id   INTEGER REFERENCES stream_sources(id) ON DELETE CASCADE,
            kind        TEXT NOT NULL CHECK (kind IN ('tv', 'radio')),
            name        TEXT NOT NULL,
            group_name  TEXT NOT NULL DEFAULT '',
            stream_url  TEXT NOT NULL,
            logo_url    TEXT,
            tvg_id      TEXT,
            is_favorite INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
            status      TEXT NOT NULL DEFAULT 'unknown'
        );

        CREATE TABLE IF NOT EXISTS epg_programs (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            tvg_id      TEXT NOT NULL,
            title       TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            start_ts    INTEGER NOT NULL,
            end_ts      INTEGER NOT NULL CHECK (end_ts >= start_ts)
        );

        CREATE TABLE IF NOT EXISTS convert_jobs (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            input_path       TEXT NOT NULL,
            output_path      TEXT NOT NULL,
            preset_id        TEXT,
            ffmpeg_args_json TEXT NOT NULL,
            status           TEXT NOT NULL,
            progress         REAL NOT NULL DEFAULT 0.0 CHECK (progress >= 0.0 AND progress <= 1.0),
            error_log        TEXT,
            created_at       INTEGER NOT NULL,
            finished_at      INTEGER
        );

        CREATE TABLE IF NOT EXISTS convert_presets (
            id          TEXT PRIMARY KEY,
            name        TEXT NOT NULL,
            category    TEXT NOT NULL CHECK (category IN ('video', 'audio', 'image')),
            params_json TEXT NOT NULL,
            is_builtin  INTEGER NOT NULL DEFAULT 0 CHECK (is_builtin IN (0, 1))
        );

        CREATE TABLE IF NOT EXISTS subtitle_jobs (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            input_path  TEXT NOT NULL,
            output_path TEXT NOT NULL,
            model_id    TEXT NOT NULL,
            language    TEXT NOT NULL,
            task        TEXT NOT NULL CHECK (task IN ('transcribe', 'translate')),
            status      TEXT NOT NULL,
            progress    REAL NOT NULL DEFAULT 0.0 CHECK (progress >= 0.0 AND progress <= 1.0),
            error_log   TEXT,
            created_at  INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS local_models (
            id           TEXT PRIMARY KEY,
            engine       TEXT NOT NULL,
            name         TEXT NOT NULL,
            file_path    TEXT NOT NULL,
            size_bytes   INTEGER NOT NULL CHECK (size_bytes >= 0),
            sha256       TEXT NOT NULL,
            installed_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS app_settings (
            key        TEXT PRIMARY KEY,
            value_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_media_history_last_played
            ON media_history(last_played_at DESC);
        CREATE INDEX IF NOT EXISTS idx_playlist_items_playlist_order
            ON playlist_items(playlist_id, order_index);
        CREATE INDEX IF NOT EXISTS idx_channels_source
            ON channels(source_id);
        CREATE INDEX IF NOT EXISTS idx_channels_tvg_id
            ON channels(tvg_id);
        CREATE INDEX IF NOT EXISTS idx_channels_group
            ON channels(group_name);
        CREATE INDEX IF NOT EXISTS idx_epg_tvg_start
            ON epg_programs(tvg_id, start_ts);
    "#,
    },
    Migration {
        version: 2,
        name: "allow_document_media_type",
        sql: r#"
        CREATE TABLE media_history_v2 (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            path_or_url      TEXT NOT NULL UNIQUE,
            media_type       TEXT NOT NULL CHECK (media_type IN ('video', 'audio', 'image', 'stream', 'document')),
            title            TEXT NOT NULL,
            last_position_ms INTEGER NOT NULL DEFAULT 0 CHECK (last_position_ms >= 0),
            duration_ms      INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
            play_count       INTEGER NOT NULL DEFAULT 1 CHECK (play_count >= 1),
            last_played_at   INTEGER NOT NULL
        );
        INSERT INTO media_history_v2
            (id, path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at)
        SELECT id, path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at
        FROM media_history;
        DROP TABLE media_history;
        ALTER TABLE media_history_v2 RENAME TO media_history;
        CREATE INDEX IF NOT EXISTS idx_media_history_last_played
            ON media_history(last_played_at DESC);
    "#,
    },
    Migration {
        version: 3,
        name: "allow_markdown_media_type",
        sql: r#"
        CREATE TABLE media_history_v3 (
            id               INTEGER PRIMARY KEY AUTOINCREMENT,
            path_or_url      TEXT NOT NULL UNIQUE,
            media_type       TEXT NOT NULL CHECK (media_type IN ('video', 'audio', 'image', 'stream', 'document', 'markdown')),
            title            TEXT NOT NULL,
            last_position_ms INTEGER NOT NULL DEFAULT 0 CHECK (last_position_ms >= 0),
            duration_ms      INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
            play_count       INTEGER NOT NULL DEFAULT 1 CHECK (play_count >= 1),
            last_played_at   INTEGER NOT NULL
        );
        INSERT INTO media_history_v3
            (id, path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at)
        SELECT id, path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at
        FROM media_history;
        DROP TABLE media_history;
        ALTER TABLE media_history_v3 RENAME TO media_history;
        CREATE INDEX IF NOT EXISTS idx_media_history_last_played
            ON media_history(last_played_at DESC);
    "#,
    },
    Migration {
        version: 4,
        name: "create_youtube_tables",
        sql: r#"
        CREATE TABLE IF NOT EXISTS youtube_channels (
            channel_id        TEXT PRIMARY KEY,
            channel_name      TEXT NOT NULL,
            channel_url       TEXT NOT NULL,
            feed_url          TEXT NOT NULL,
            added_at          INTEGER NOT NULL,
            last_refreshed_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS youtube_feed_cache (
            video_id         TEXT PRIMARY KEY,
            channel_id       TEXT NOT NULL,
            channel_name     TEXT NOT NULL,
            title            TEXT NOT NULL,
            watch_url        TEXT NOT NULL,
            duration_secs    INTEGER NOT NULL DEFAULT 0,
            duration_label   TEXT NOT NULL DEFAULT '',
            published_label  TEXT NOT NULL DEFAULT '',
            view_count_label TEXT NOT NULL DEFAULT '',
            thumbnail_url    TEXT NOT NULL DEFAULT '',
            is_live          INTEGER NOT NULL DEFAULT 0 CHECK (is_live IN (0, 1)),
            cached_at        INTEGER NOT NULL,
            FOREIGN KEY (channel_id) REFERENCES youtube_channels(channel_id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_yt_feed_channel
            ON youtube_feed_cache(channel_id, cached_at DESC);
    "#,
    },
    Migration {
        version: 5,
        name: "add_channels_last_watched_at",
        sql: r#"
        ALTER TABLE channels ADD COLUMN last_watched_at INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX IF NOT EXISTS idx_channels_last_watched
            ON channels(last_watched_at DESC);
    "#,
    },
    Migration {
        version: 6,
        name: "download_manager",
        sql: r#"
        CREATE TABLE IF NOT EXISTS download_tasks (
            id                  INTEGER PRIMARY KEY AUTOINCREMENT,
            url                 TEXT NOT NULL,
            title               TEXT NOT NULL,
            filename            TEXT NOT NULL,
            target_dir          TEXT NOT NULL,
            category            TEXT NOT NULL,
            engine_kind         TEXT NOT NULL,
            status              TEXT NOT NULL,
            total_bytes         INTEGER NOT NULL DEFAULT 0 CHECK (total_bytes >= 0),
            downloaded_bytes    INTEGER NOT NULL DEFAULT 0 CHECK (downloaded_bytes >= 0),
            supports_range      INTEGER NOT NULL DEFAULT 0 CHECK (supports_range IN (0, 1)),
            etag                TEXT,
            referer             TEXT,
            user_agent          TEXT,
            custom_headers_json TEXT,
            quality_preset      TEXT,
            error_message       TEXT,
            created_at          INTEGER NOT NULL,
            completed_at        INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_download_tasks_created
            ON download_tasks(created_at DESC);

        CREATE TABLE IF NOT EXISTS download_segments (
            task_id          INTEGER NOT NULL REFERENCES download_tasks(id) ON DELETE CASCADE,
            seg_index        INTEGER NOT NULL,
            start_byte       INTEGER NOT NULL,
            end_byte         INTEGER NOT NULL,
            downloaded_bytes INTEGER NOT NULL DEFAULT 0,
            done             INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0, 1)),
            PRIMARY KEY (task_id, seg_index)
        );
    "#,
    },
];

pub(super) fn run_migrations(conn: &mut Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        );",
    )
    .map_err(|err| StorageError::Migration(err.to_string()))?;

    let applied_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|err| StorageError::Migration(err.to_string()))?;

    for migration in MIGRATIONS {
        if migration.version <= applied_version {
            continue;
        }
        let tx = conn
            .transaction()
            .map_err(|err| StorageError::Migration(err.to_string()))?;
        tx.execute_batch(migration.sql)
            .map_err(|err| StorageError::Migration(err.to_string()))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![migration.version, migration.name, super::now_unix_secs()],
        )
        .map_err(|err| StorageError::Migration(err.to_string()))?;
        tx.commit()
            .map_err(|err| StorageError::Migration(err.to_string()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::storage::Database;

    const EXPECTED_TABLES: &[&str] = &[
        "media_history",
        "playlists",
        "playlist_items",
        "stream_sources",
        "channels",
        "epg_programs",
        "convert_jobs",
        "convert_presets",
        "subtitle_jobs",
        "local_models",
        "app_settings",
        "youtube_channels",
        "youtube_feed_cache",
        "download_tasks",
        "download_segments",
    ];

    #[test]
    fn creates_all_prd_tables_and_is_idempotent() {
        let mut db = Database::open_in_memory().unwrap();
        // Jalankan ulang migrasi untuk memastikan sifat idempotent.
        run_migrations(db.conn_mut()).unwrap();

        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap();
        let tables: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        for expected in EXPECTED_TABLES {
            assert!(
                tables.iter().any(|t| t == expected),
                "tabel {expected} tidak ditemukan"
            );
        }
    }

    #[test]
    fn enforces_foreign_keys_and_rolls_back_failed_transaction() {
        let mut db = Database::open_in_memory().unwrap();
        let fk_err = db.conn().execute(
            "INSERT INTO playlist_items (playlist_id, uri, title, order_index) VALUES (999, 'a.mp3', 'A', 0)",
            [],
        );
        assert!(fk_err.is_err());

        {
            let tx = db.conn_mut().transaction().unwrap();
            tx.execute(
                "INSERT INTO playlists (name, kind, created_at) VALUES ('Temp', 'audio', 1)",
                [],
            )
            .unwrap();
            tx.rollback().unwrap();
        }
        let count: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM playlists", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn allows_document_media_type_in_history() {
        let db = Database::open_in_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO media_history (path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at)
                 VALUES ('doc.pdf', 'document', 'Doc', 4, 12, 1, 100)",
                [],
            )
            .unwrap();
        let saved: String = db
            .conn()
            .query_row(
                "SELECT media_type FROM media_history WHERE path_or_url = 'doc.pdf'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(saved, "document");

        db.conn()
            .execute(
                "INSERT INTO media_history (path_or_url, media_type, title, last_position_ms, duration_ms, play_count, last_played_at)
                 VALUES ('README.md', 'markdown', 'Readme', 10, 50, 1, 200)",
                [],
            )
            .unwrap();
        let md_saved: String = db
            .conn()
            .query_row(
                "SELECT media_type FROM media_history WHERE path_or_url = 'README.md'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(md_saved, "markdown");
    }
}
