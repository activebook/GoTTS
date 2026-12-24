//! Storage: SQLite metadata + migrations (`docs/04-data-and-storage.md` §2).

pub mod db;
pub mod migrations;

pub use db::Db;
