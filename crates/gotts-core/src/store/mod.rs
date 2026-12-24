//! Storage: SQLite metadata + migrations (`docs/04-data-and-storage.md` §2).

pub mod clips;
pub mod db;
pub mod migrations;

pub use clips::{Clip, ClipPage, ClipQuery, NewClip};
pub use db::Db;
