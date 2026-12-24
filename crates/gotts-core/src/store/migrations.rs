//! Schema migrations. `PRAGMA user_version` is the schema version
//! (`docs/04-data-and-storage.md` §2).
//!
//! Rules:
//! - Never edit a shipped migration — append a new one.
//! - Each migration runs inside its own transaction together with the
//!   `user_version` bump, so a crash leaves the DB at the previous version.

use std::fs;
use std::path::Path;

use rusqlite::Connection;

use crate::error::AppError;
use crate::now_ms;

/// Schema v1 — clips, presets, FTS index and the v1-import ledger.
pub const SCHEMA_V1: &str = r#"
CREATE TABLE clips (
  id          TEXT PRIMARY KEY,            -- ULID (26 chars), time-sortable
  title       TEXT NOT NULL,
  text        TEXT NOT NULL,               -- exact text that was spoken (post-normalization)
  provider    TEXT NOT NULL,               -- 'edge' | 'gemini' | 'openrouter' | 'openai_compat' | …
  model       TEXT,                        -- NULL for edge
  voice_id    TEXT NOT NULL,
  voice_name  TEXT,                        -- denormalized for display ('Aria', 'Kore', …)
  style       TEXT,
  speed       REAL,                        -- NULL = default
  format      TEXT NOT NULL,               -- 'wav' | 'mp3'
  rel_path    TEXT NOT NULL,               -- relative to clips_dir
  bytes       INTEGER NOT NULL,
  duration_ms INTEGER,
  sample_rate INTEGER,
  channels    INTEGER,
  peaks       BLOB,                        -- 96 bytes, 0..=100 (docs/05 §5); NULL until computed
  chars       INTEGER NOT NULL,
  created_at  INTEGER NOT NULL,            -- unix ms (completion time)
  updated_at  INTEGER NOT NULL,
  source      TEXT NOT NULL DEFAULT 'synth' -- 'synth' | 'import_v1'
);
CREATE INDEX idx_clips_created  ON clips(created_at DESC);
CREATE INDEX idx_clips_provider ON clips(provider);

CREATE VIRTUAL TABLE clips_fts USING fts5(
  title, text,
  content='clips', content_rowid='rowid',
  tokenize='trigram'                        -- substring search works for CJK + Latin
);

CREATE TRIGGER clips_ai AFTER INSERT ON clips BEGIN
  INSERT INTO clips_fts(rowid, title, text) VALUES (new.rowid, new.title, new.text);
END;
CREATE TRIGGER clips_ad AFTER DELETE ON clips BEGIN
  INSERT INTO clips_fts(clips_fts, rowid, title, text) VALUES('delete', old.rowid, old.title, old.text);
END;
CREATE TRIGGER clips_au AFTER UPDATE OF title, text ON clips BEGIN
  INSERT INTO clips_fts(clips_fts, rowid, title, text) VALUES('delete', old.rowid, old.title, old.text);
  INSERT INTO clips_fts(rowid, title, text) VALUES (new.rowid, new.title, new.text);
END;

CREATE TABLE presets (
  id         TEXT PRIMARY KEY,             -- ULID
  name       TEXT NOT NULL,
  provider   TEXT,                         -- NULL = preset does not switch provider/voice
  model      TEXT,
  voice_id   TEXT,
  voice_name TEXT,
  style      TEXT,
  speed      REAL,
  is_builtin INTEGER NOT NULL DEFAULT 0,   -- informational; builtins are deletable too
  sort_order INTEGER NOT NULL DEFAULT 100,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

-- Idempotency ledger for the one-time v1 import (docs/04 §6).
CREATE TABLE legacy_import (
  source_name TEXT PRIMARY KEY,            -- 'gvoice-output/250901-221133_foo.wav'
  clip_id     TEXT NOT NULL,
  imported_at INTEGER NOT NULL
);
"#;

/// Migration list; index = schema version it produces (index 0 → version 1).
pub const MIGRATIONS: &[&str] = &[SCHEMA_V1];

/// Target schema version.
pub fn target_version() -> u32 {
    MIGRATIONS.len() as u32
}

/// Current `PRAGMA user_version`.
pub fn user_version(conn: &Connection) -> Result<u32, AppError> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(u32::try_from(version).unwrap_or(0))
}

/// Bring `conn` up to [`target_version`]. `db_path` is only used to write a
/// `.bak-v<old>` copy before upgrading an existing database (pass `None` for
/// in-memory databases).
///
/// Built-in presets are seeded **only when the schema is created** (version 0 → 1), never
/// on every open: a user who deletes every preset must not get them back on next launch.
pub fn migrate(conn: &Connection, db_path: Option<&Path>) -> Result<(), AppError> {
    let current = user_version(conn)?;
    let target = target_version();
    if current >= target {
        return Ok(());
    }

    if current > 0
        && let Some(path) = db_path
    {
        backup(path, current)?;
    }

    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        let version = u32::try_from(index + 1).unwrap_or(target);
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!(from = current, to = version, "applied database migration");
    }

    if current == 0 {
        seed_default_presets(conn)?;
    }
    Ok(())
}

fn backup(db_path: &Path, version: u32) -> Result<(), AppError> {
    let backup_path = db_path.with_extension(format!("db.bak-v{version}"));
    if backup_path.exists() {
        return Ok(());
    }
    fs::copy(db_path, &backup_path)?;
    tracing::info!(path = %backup_path.display(), "backed up database before migrating");
    Ok(())
}

/// Built-in presets, seeded only when the table is empty (`docs/01-product-ux.md` §3.2).
const BUILTIN_PRESETS: &[(&str, &str, f64)] = &[
    ("News host · 1.5×", "Fast, clear news anchor tone", 1.5),
    ("Calm narrator", "Calm, warm narrator", 1.0),
    (
        "Podcast",
        "Conversational podcast host, relaxed pacing",
        1.0,
    ),
];

/// Insert the built-in presets if `presets` is empty. Returns how many were inserted.
pub fn seed_default_presets(conn: &Connection) -> Result<usize, AppError> {
    let existing: i64 = conn.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))?;
    if existing > 0 {
        return Ok(0);
    }

    let now = now_ms();
    let tx = conn.unchecked_transaction()?;
    for (order, (name, style, speed)) in BUILTIN_PRESETS.iter().enumerate() {
        tx.execute(
            "INSERT INTO presets (id, name, provider, model, voice_id, voice_name, style, speed,
                                 is_builtin, sort_order, created_at, updated_at)
             VALUES (?1, ?2, NULL, NULL, NULL, NULL, ?3, ?4, 1, ?5, ?6, ?6)",
            rusqlite::params![
                ulid::Ulid::new().to_string(),
                name,
                style,
                speed,
                i64::try_from(order).unwrap_or(0) * 10,
                now,
            ],
        )?;
    }
    tx.commit()?;
    Ok(BUILTIN_PRESETS.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_temp() -> (tempfile::TempDir, Connection, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gotts.db");
        let conn = Connection::open(&path).unwrap();
        (dir, conn, path)
    }

    #[test]
    fn migrate_creates_schema_v1() {
        let (_dir, conn, path) = open_temp();
        migrate(&conn, Some(&path)).unwrap();

        assert_eq!(user_version(&conn).unwrap(), 1);
        assert_eq!(target_version(), 1);

        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type IN ('table','trigger') ORDER BY name",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for expected in [
            "clips",
            "clips_ai",
            "clips_ad",
            "clips_au",
            "clips_fts",
            "legacy_import",
            "presets",
        ] {
            assert!(tables.iter().any(|t| t == expected), "missing {expected}");
        }
    }

    #[test]
    fn migrate_is_idempotent() {
        let (_dir, conn, path) = open_temp();
        migrate(&conn, Some(&path)).unwrap();
        migrate(&conn, Some(&path)).unwrap();
        migrate(&conn, Some(&path)).unwrap();
        assert_eq!(user_version(&conn).unwrap(), 1);
    }

    #[test]
    fn fts5_trigram_supports_substring_and_cjk() {
        let (_dir, conn, path) = open_temp();
        migrate(&conn, Some(&path)).unwrap();

        conn.execute(
            "INSERT INTO clips (id, title, text, provider, voice_id, format, rel_path, bytes, chars,
                                created_at, updated_at)
             VALUES ('01A', 'Building better habits', 'small daily improvements compound', 'edge',
                     'en-US-AriaNeural', 'mp3', '2026/12/a.mp3', 10, 38, 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO clips (id, title, text, provider, voice_id, format, rel_path, bytes, chars,
                                created_at, updated_at)
             VALUES ('01B', '习惯的力量', '每天进步一点点', 'gemini', 'Kore', 'wav',
                     '2026/12/b.wav', 10, 8, 2, 2)",
            [],
        )
        .unwrap();

        let hits = |query: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM clips_fts WHERE clips_fts MATCH ?1",
                [query],
                |row| row.get(0),
            )
            .unwrap()
        };

        assert_eq!(hits("\"habits\""), 1);
        assert_eq!(hits("\"bit\""), 1, "trigram matches substrings");
        assert_eq!(hits("\"每天进\""), 1, "trigram works for CJK (3 chars)");
        assert_eq!(hits("\"nothing\""), 0);
        // Trigram cannot index 1-2 char terms; library search must use the LIKE fallback
        // for those (docs/04 §2, docs/05 §12).
        assert_eq!(hits("\"进步\""), 0, "2-char terms need the LIKE fallback");
    }

    #[test]
    fn rename_and_delete_keep_fts_in_sync() {
        let (_dir, conn, path) = open_temp();
        migrate(&conn, Some(&path)).unwrap();
        conn.execute(
            "INSERT INTO clips (id, title, text, provider, voice_id, format, rel_path, bytes, chars,
                                created_at, updated_at)
             VALUES ('01A', 'Old title', 'body text here', 'edge', 'v', 'mp3', 'a.mp3', 1, 1, 1, 1)",
            [],
        )
        .unwrap();

        conn.execute(
            "UPDATE clips SET title = 'Fresh headline' WHERE id = '01A'",
            [],
        )
        .unwrap();
        let fresh: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clips_fts WHERE clips_fts MATCH '\"Fresh\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(fresh, 1);

        conn.execute("DELETE FROM clips WHERE id = '01A'", [])
            .unwrap();
        let left: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clips_fts WHERE clips_fts MATCH '\"Fresh\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0, "delete trigger clears the index");
    }

    #[test]
    fn presets_are_seeded_only_when_the_schema_is_created() {
        let (_dir, conn, path) = open_temp();
        migrate(&conn, Some(&path)).unwrap();

        let count = |conn: &Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))
                .unwrap()
        };
        let names: Vec<String> = conn
            .prepare("SELECT name FROM presets ORDER BY sort_order")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();

        assert_eq!(count(&conn), 3);
        assert_eq!(names, ["News host · 1.5×", "Calm narrator", "Podcast"]);

        // Re-running the migration must not duplicate them…
        migrate(&conn, Some(&path)).unwrap();
        assert_eq!(count(&conn), 3);
        assert_eq!(seed_default_presets(&conn).unwrap(), 0);

        // …and a user who deletes every preset must not get them back on the next open.
        conn.execute("DELETE FROM presets", []).unwrap();
        migrate(&conn, Some(&path)).unwrap();
        assert_eq!(count(&conn), 0);
    }

    #[test]
    fn fresh_database_gets_no_backup() {
        // The `.bak-v<old>` copy is only written when an existing database (version > 0)
        // is upgraded. With a single migration that path cannot trigger yet; it activates
        // as soon as MIGRATIONS gains a second entry.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gotts.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE placeholder (id INTEGER)")
                .unwrap();
        }

        let conn = Connection::open(&path).unwrap();
        migrate(&conn, Some(&path)).unwrap();
        assert!(!dir.path().join("gotts.db.bak-v0").exists());
        assert_eq!(user_version(&conn).unwrap(), 1);
    }
}
