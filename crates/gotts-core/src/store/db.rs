//! The SQLite handle (`docs/04-data-and-storage.md` §2).
//!
//! One connection behind a `Mutex`. All methods are **synchronous and short**; async
//! callers must wrap them in `spawn_blocking` (`docs/02-architecture.md` §7).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;

use crate::error::AppError;
use crate::store::migrations;

/// Handle to `gotts.db`.
#[derive(Debug)]
pub struct Db {
    path: Option<PathBuf>,
    conn: Mutex<Connection>,
}

impl Db {
    /// Open (creating if needed), apply pragmas, migrate and seed built-in presets.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AppError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        Self::prepare(&conn, Some(&path))?;
        Ok(Self {
            path: Some(path),
            conn: Mutex::new(conn),
        })
    }

    /// In-memory database (tests only — no WAL, no backup).
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()?;
        Self::prepare(&conn, None)?;
        Ok(Self {
            path: None,
            conn: Mutex::new(conn),
        })
    }

    fn prepare(conn: &Connection, path: Option<&Path>) -> Result<(), AppError> {
        // WAL keeps reads fast while a job writes; NORMAL fsync is the usual desktop trade-off.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        // Creating the schema also seeds the built-in presets (see `migrations::migrate`).
        migrations::migrate(conn, path)?;
        Ok(())
    }

    /// Path of the database file, if any.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Run a closure with the locked connection.
    pub fn with<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let guard = self.lock();
        f(&guard)
    }

    /// Schema version currently stored in the file.
    pub fn user_version(&self) -> Result<u32, AppError> {
        self.with(migrations::user_version)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A poisoned mutex means a previous closure panicked; the connection is still
        // usable for the next statement, so recover rather than propagate.
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_creates_wal_database_and_seeds_presets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/gotts.db");
        let db = Db::open(&path).unwrap();

        assert_eq!(db.user_version().unwrap(), migrations::target_version());
        assert_eq!(db.path(), Some(path.as_path()));

        let journal: String = db
            .with(|conn| {
                conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))
                    .map_err(AppError::from)
            })
            .unwrap();
        assert_eq!(journal.to_lowercase(), "wal");

        let presets: i64 = db
            .with(|conn| {
                conn.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))
                    .map_err(AppError::from)
            })
            .unwrap();
        assert_eq!(presets, 3);
    }

    #[test]
    fn reopening_does_not_reseed_or_remigrate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gotts.db");

        {
            let db = Db::open(&path).unwrap();
            db.with(|conn| {
                conn.execute("DELETE FROM presets", [])?;
                Ok(())
            })
            .unwrap();
        }

        let db = Db::open(&path).unwrap();
        let presets: i64 = db
            .with(|conn| {
                conn.query_row("SELECT COUNT(*) FROM presets", [], |row| row.get(0))
                    .map_err(AppError::from)
            })
            .unwrap();
        assert_eq!(
            presets, 0,
            "seeding only happens when the table is empty at first run"
        );
        assert_eq!(db.user_version().unwrap(), 1);
    }

    #[test]
    fn in_memory_database_is_usable() {
        let db = Db::open_in_memory().unwrap();
        let clips: i64 = db
            .with(|conn| {
                conn.query_row("SELECT COUNT(*) FROM clips", [], |row| row.get(0))
                    .map_err(AppError::from)
            })
            .unwrap();
        assert_eq!(clips, 0);
        assert!(db.path().is_none());
    }

    #[test]
    fn sqlite_errors_become_io_errors() {
        let db = Db::open_in_memory().unwrap();
        let err = db
            .with(|conn| {
                conn.query_row("SELECT * FROM does_not_exist", [], |_| Ok(()))
                    .map_err(AppError::from)
            })
            .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Io);
        assert!(err.detail.is_some());
    }
}
