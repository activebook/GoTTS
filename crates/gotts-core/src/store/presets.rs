//! Presets: named style / speed / voice bundles (`docs/01-product-ux.md` §3.2,
//! `docs/04-data-and-storage.md` §2).
//!
//! Three built-ins are seeded once when the schema is created (`migrations.rs`); from
//! then on they are ordinary rows — the user may edit or delete any of them.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::AppError;
use crate::now_ms;
use crate::store::Db;

const COLUMNS: &str = "id, name, provider, model, voice_id, voice_name, style, speed, \
     is_builtin, sort_order, created_at, updated_at";

/// Speed bounds accepted for a preset — the widest range any adapter clamps to.
const SPEED_MIN: f32 = 0.5;
const SPEED_MAX: f32 = 2.0;

/// One saved preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// `None` = the preset does not switch provider/voice; it only carries style/speed.
    pub provider: Option<String>,
    pub model: Option<String>,
    pub voice_id: Option<String>,
    pub voice_name: Option<String>,
    pub style: Option<String>,
    pub speed: Option<f32>,
    /// Seeded on first run. Informational only — built-ins are editable and deletable.
    pub is_builtin: bool,
    pub sort_order: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Create (`id: None`) or update (`id: Some`) payload for `save_preset`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PresetInput {
    pub id: Option<String>,
    pub name: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub voice_id: Option<String>,
    pub voice_name: Option<String>,
    pub style: Option<String>,
    pub speed: Option<f32>,
    pub sort_order: Option<i64>,
}

impl PresetInput {
    /// Trim, drop empty optionals and reject values the UI should never send.
    fn normalized(&self) -> Result<PresetInput, AppError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(AppError::unsupported("A preset needs a name."));
        }
        if name.chars().count() > 60 {
            return Err(AppError::unsupported(
                "Preset names are limited to 60 characters.",
            ));
        }
        if let Some(speed) = self.speed
            && (!speed.is_finite() || !(SPEED_MIN..=SPEED_MAX).contains(&speed))
        {
            return Err(AppError::unsupported(format!(
                "Speed must be between {SPEED_MIN}× and {SPEED_MAX}×."
            )));
        }
        Ok(PresetInput {
            id: clean(self.id.as_deref()),
            name: name.to_string(),
            provider: clean(self.provider.as_deref()),
            model: clean(self.model.as_deref()),
            voice_id: clean(self.voice_id.as_deref()),
            voice_name: clean(self.voice_name.as_deref()),
            style: clean(self.style.as_deref()),
            speed: self.speed,
            sort_order: self.sort_order,
        })
    }
}

fn clean(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

impl Db {
    /// Every preset in display order.
    pub fn list_presets(&self) -> Result<Vec<Preset>, AppError> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM presets ORDER BY sort_order ASC, created_at ASC"
            ))?;
            let rows = stmt.query_map([], row_to_preset)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Insert a new preset or update an existing one; returns the stored row.
    pub fn save_preset(&self, input: &PresetInput) -> Result<Preset, AppError> {
        let input = input.normalized()?;
        let now = now_ms();
        self.with(|conn| match input.id.as_deref() {
            Some(id) => {
                let changed = conn.execute(
                    "UPDATE presets SET name = ?2, provider = ?3, model = ?4, voice_id = ?5, \
                     voice_name = ?6, style = ?7, speed = ?8, updated_at = ?9 WHERE id = ?1",
                    params![
                        id,
                        input.name,
                        input.provider,
                        input.model,
                        input.voice_id,
                        input.voice_name,
                        input.style,
                        input.speed.map(f64::from),
                        now,
                    ],
                )?;
                if changed == 0 {
                    return Err(AppError::unsupported("That preset no longer exists."));
                }
                let preset = conn.query_row(
                    &format!("SELECT {COLUMNS} FROM presets WHERE id = ?1"),
                    params![id],
                    row_to_preset,
                )?;
                Ok(preset)
            }
            None => {
                let id = ulid::Ulid::new().to_string();
                let sort_order = input.sort_order.unwrap_or(100);
                conn.execute(
                    "INSERT INTO presets (id, name, provider, model, voice_id, voice_name, style, \
                     speed, is_builtin, sort_order, created_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?10, ?10)",
                    params![
                        id,
                        input.name,
                        input.provider,
                        input.model,
                        input.voice_id,
                        input.voice_name,
                        input.style,
                        input.speed.map(f64::from),
                        sort_order,
                        now,
                    ],
                )?;
                let preset = conn.query_row(
                    &format!("SELECT {COLUMNS} FROM presets WHERE id = ?1"),
                    params![id],
                    row_to_preset,
                )?;
                Ok(preset)
            }
        })
    }

    /// Delete a preset. `false` when there was no such preset (idempotent).
    pub fn delete_preset(&self, id: &str) -> Result<bool, AppError> {
        self.with(|conn| {
            let changed = conn.execute("DELETE FROM presets WHERE id = ?1", params![id])?;
            Ok(changed > 0)
        })
    }

    /// The stored preset with this id, if any.
    pub fn get_preset(&self, id: &str) -> Result<Option<Preset>, AppError> {
        self.with(|conn| {
            let preset = conn
                .query_row(
                    &format!("SELECT {COLUMNS} FROM presets WHERE id = ?1"),
                    params![id],
                    row_to_preset,
                )
                .optional()?;
            Ok(preset)
        })
    }
}

fn row_to_preset(row: &Row<'_>) -> rusqlite::Result<Preset> {
    Ok(Preset {
        id: row.get(0)?,
        name: row.get(1)?,
        provider: row.get(2)?,
        model: row.get(3)?,
        voice_id: row.get(4)?,
        voice_name: row.get(5)?,
        style: row.get(6)?,
        speed: row.get::<_, Option<f64>>(7)?.map(|value| value as f32),
        is_builtin: row.get::<_, i64>(8)? != 0,
        sort_order: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str) -> PresetInput {
        PresetInput {
            name: name.into(),
            ..PresetInput::default()
        }
    }

    #[test]
    fn builtins_are_listed_in_seed_order() {
        let db = Db::open_in_memory().unwrap();
        let presets = db.list_presets().unwrap();
        assert_eq!(presets.len(), 3);
        assert_eq!(presets[0].name, "News host · 1.5×");
        assert!(presets[0].is_builtin);
        assert_eq!(presets[0].speed, Some(1.5));
        assert_eq!(presets[1].name, "Calm narrator");
        assert_eq!(presets[2].name, "Podcast");
    }

    #[test]
    fn create_then_update_keeps_the_same_row() {
        let db = Db::open_in_memory().unwrap();
        let created = db
            .save_preset(&PresetInput {
                name: "  My preset  ".into(),
                provider: Some("gemini".into()),
                voice_id: Some("Kore".into()),
                voice_name: Some("Kore".into()),
                style: Some("  brisk  ".into()),
                speed: Some(1.25),
                ..PresetInput::default()
            })
            .unwrap();
        assert_eq!(created.name, "My preset");
        assert_eq!(created.style.as_deref(), Some("brisk"));
        assert!(!created.is_builtin);
        assert_eq!(created.sort_order, 100);

        let updated = db
            .save_preset(&PresetInput {
                id: Some(created.id.clone()),
                name: "Renamed".into(),
                speed: Some(0.75),
                ..PresetInput::default()
            })
            .unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.name, "Renamed");
        assert_eq!(updated.speed, Some(0.75));
        assert_eq!(updated.provider, None, "fields not sent are cleared");
        assert_eq!(updated.created_at, created.created_at);
        assert_eq!(db.list_presets().unwrap().len(), 4);
    }

    #[test]
    fn a_builtin_can_be_edited_and_deleted() {
        let db = Db::open_in_memory().unwrap();
        let builtin = db.list_presets().unwrap().remove(0);
        let edited = db
            .save_preset(&PresetInput {
                id: Some(builtin.id.clone()),
                name: "News host".into(),
                speed: Some(1.5),
                ..PresetInput::default()
            })
            .unwrap();
        assert!(edited.is_builtin, "editing keeps the seeded flag");
        assert!(db.delete_preset(&builtin.id).unwrap());
        assert!(!db.delete_preset(&builtin.id).unwrap(), "idempotent");
        assert_eq!(db.list_presets().unwrap().len(), 2);
    }

    #[test]
    fn invalid_input_is_rejected() {
        let db = Db::open_in_memory().unwrap();
        assert!(db.save_preset(&input("   ")).is_err());
        assert!(db.save_preset(&input(&"x".repeat(61))).is_err());
        let fast = PresetInput {
            speed: Some(3.0),
            ..input("Too fast")
        };
        assert!(db.save_preset(&fast).is_err());
        let missing = PresetInput {
            id: Some("01NOPE".into()),
            ..input("Ghost")
        };
        let err = db.save_preset(&missing).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);
    }

    #[test]
    fn empty_optional_fields_are_stored_as_null() {
        let db = Db::open_in_memory().unwrap();
        let saved = db
            .save_preset(&PresetInput {
                provider: Some("   ".into()),
                style: Some("".into()),
                ..input("Plain")
            })
            .unwrap();
        assert_eq!(saved.provider, None);
        assert_eq!(saved.style, None);
        assert_eq!(saved.speed, None);
    }
}
