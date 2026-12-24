//! Storage: SQLite metadata + migrations (`docs/04-data-and-storage.md` §2).

pub mod clips;
pub mod db;
pub mod migrations;
pub mod presets;

pub use clips::{Clip, ClipPage, ClipQuery, LibraryStats, NewClip, ProviderCount};
pub use db::Db;
pub use presets::{Preset, PresetInput};
