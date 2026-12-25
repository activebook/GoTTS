//! Clip rows and the library query (`docs/04-data-and-storage.md` §3, §12).
//!
//! All methods are synchronous and short; async callers wrap them in `spawn_blocking`
//! (`docs/02-architecture.md` §7). Nothing here touches the filesystem — the engine owns
//! file moves and deletes, this module only owns rows.

use rusqlite::{Connection, OptionalExtension, Row, ToSql, params, params_from_iter};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::AppError;
use crate::now_ms;
use crate::store::Db;

const COLUMNS: &str = "id, title, text, provider, model, voice_id, voice_name, style, speed, \
     format, rel_path, bytes, duration_ms, sample_rate, channels, peaks, chars, created_at, \
     updated_at, source";

/// One library row. `rel_path` is relative to `clips/` and is **not** part of the IPC
/// payload — the shell turns it into an `assetUrl` (`docs/02-architecture.md` §6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub title: String,
    /// Exact text that was spoken (post-normalization).
    pub text: String,
    pub provider: String,
    pub model: Option<String>,
    pub voice_id: String,
    pub voice_name: Option<String>,
    pub style: Option<String>,
    pub speed: Option<f32>,
    /// `"wav"` or `"mp3"`.
    pub format: String,
    pub rel_path: String,
    pub bytes: i64,
    pub duration_ms: Option<i64>,
    pub sample_rate: Option<i64>,
    pub channels: Option<i64>,
    /// 96 values in `0..=100`, or `None` when peaks could not be computed.
    pub peaks: Option<Vec<u8>>,
    pub chars: i64,
    /// Unix ms, completion time.
    pub created_at: i64,
    pub updated_at: i64,
    /// `"synth"` | `"import_v1"`.
    pub source: String,
}

/// Everything [`Db::insert_clip`] needs. `id`, `created_at` and `source` are the caller's
/// decision so the row can be built before the file is moved into place.
#[derive(Debug, Clone)]
pub struct NewClip {
    pub id: String,
    pub title: String,
    pub text: String,
    pub provider: String,
    pub model: Option<String>,
    pub voice_id: String,
    pub voice_name: Option<String>,
    pub style: Option<String>,
    pub speed: Option<f32>,
    pub format: String,
    pub rel_path: String,
    pub bytes: i64,
    pub duration_ms: Option<i64>,
    pub sample_rate: Option<i64>,
    pub channels: Option<i64>,
    pub peaks: Option<Vec<u8>>,
    pub chars: i64,
    pub created_at: i64,
    pub source: String,
}

/// Library query (`docs/04-data-and-storage.md` §12). Also the wire type of `list_clips`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ClipQuery {
    /// Free-text search over title + text.
    pub text: Option<String>,
    /// Provider id, or `None`/`"all"` for every provider.
    pub provider: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

impl ClipQuery {
    pub const DEFAULT_LIMIT: i64 = 50;
    pub const MAX_LIMIT: i64 = 200;

    /// Clamp limits, trim the search text and drop empty filters.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        if self.limit <= 0 {
            self.limit = Self::DEFAULT_LIMIT;
        }
        self.limit = self.limit.min(Self::MAX_LIMIT);
        self.offset = self.offset.max(0);
        self.text = self
            .text
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        self.provider = self
            .provider
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty() && p != "all");
        self
    }
}

/// Library-wide numbers for the rail footer and the filter chips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub total: i64,
    /// Sum of `bytes` over every clip row.
    pub bytes: i64,
    /// Clips per provider, biggest first. Only providers that have clips appear.
    pub by_provider: Vec<ProviderCount>,
}

/// One row of [`LibraryStats::by_provider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCount {
    pub provider: String,
    pub count: i64,
}

/// One page of results. `total` counts every match, not just this page.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPage {
    pub clips: Vec<Clip>,
    pub total: i64,
    pub next_offset: Option<i64>,
}

impl Db {
    /// Insert a finished clip and return the stored row.
    pub fn insert_clip(&self, new: &NewClip) -> Result<Clip, AppError> {
        self.with(|conn| {
            conn.execute(
                "INSERT INTO clips (id, title, text, provider, model, voice_id, voice_name, \
                 style, speed, format, rel_path, bytes, duration_ms, sample_rate, channels, \
                 peaks, chars, created_at, updated_at, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
                 ?17, ?18, ?18, ?19)",
                params![
                    new.id,
                    new.title,
                    new.text,
                    new.provider,
                    new.model,
                    new.voice_id,
                    new.voice_name,
                    new.style,
                    new.speed.map(f64::from),
                    new.format,
                    new.rel_path,
                    new.bytes,
                    new.duration_ms,
                    new.sample_rate,
                    new.channels,
                    new.peaks.as_deref(),
                    new.chars,
                    new.created_at,
                    new.source,
                ],
            )?;
            let clip = conn.query_row(
                &format!("SELECT {COLUMNS} FROM clips WHERE id = ?1"),
                params![new.id],
                row_to_clip,
            )?;
            Ok(clip)
        })
    }

    pub fn get_clip(&self, id: &str) -> Result<Option<Clip>, AppError> {
        self.with(|conn| {
            let clip = conn
                .query_row(
                    &format!("SELECT {COLUMNS} FROM clips WHERE id = ?1"),
                    params![id],
                    row_to_clip,
                )
                .optional()?;
            Ok(clip)
        })
    }

    /// Newest first, `created_at DESC, id DESC` so the order is stable within a millisecond.
    pub fn list_clips(&self, query: &ClipQuery) -> Result<ClipPage, AppError> {
        let query = query.clone().normalized();
        self.with(|conn| list_with(conn, &query))
    }

    /// Delete the row and hand the removed clip back so the caller can delete its file.
    pub fn delete_clip(&self, id: &str) -> Result<Option<Clip>, AppError> {
        self.with(|conn| {
            let existing = conn
                .query_row(
                    &format!("SELECT {COLUMNS} FROM clips WHERE id = ?1"),
                    params![id],
                    row_to_clip,
                )
                .optional()?;
            if existing.is_some() {
                conn.execute("DELETE FROM clips WHERE id = ?1", params![id])?;
            }
            Ok(existing)
        })
    }

    /// Rename a clip. Returns `None` when the id is unknown.
    pub fn rename_clip(&self, id: &str, title: &str) -> Result<Option<Clip>, AppError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(AppError::unsupported("A clip title can't be empty."));
        }
        if title.chars().count() > 200 {
            return Err(AppError::unsupported(
                "Clip titles are limited to 200 characters.",
            ));
        }

        self.with(|conn| {
            let changed = conn.execute(
                "UPDATE clips SET title = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, title, now_ms()],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            let clip = conn.query_row(
                &format!("SELECT {COLUMNS} FROM clips WHERE id = ?1"),
                params![id],
                row_to_clip,
            )?;
            Ok(Some(clip))
        })
    }

    pub fn count_clips(&self) -> Result<i64, AppError> {
        self.with(|conn| {
            let count = conn.query_row("SELECT COUNT(*) FROM clips", [], |row| row.get(0))?;
            Ok(count)
        })
    }

    /// Totals for the rail footer and the filter chips (`docs/01-product-ux.md` §3.1).
    pub fn library_stats(&self) -> Result<LibraryStats, AppError> {
        self.with(|conn| {
            let (total, bytes): (i64, i64) = conn.query_row(
                "SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM clips",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let mut stmt = conn.prepare(
                "SELECT provider, COUNT(*) FROM clips GROUP BY provider \
                 ORDER BY COUNT(*) DESC, provider ASC",
            )?;
            let by_provider = stmt
                .query_map([], |row| {
                    Ok(ProviderCount {
                        provider: row.get(0)?,
                        count: row.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(LibraryStats {
                total,
                bytes,
                by_provider,
            })
        })
    }

    /// Delete every clip row (the FTS index follows via trigger). Returns rows removed;
    /// the caller is responsible for unlinking the audio files.
    pub fn clear_clips(&self) -> Result<i64, AppError> {
        self.with(|conn| {
            let removed = conn.execute("DELETE FROM clips", [])?;
            Ok(i64::try_from(removed).unwrap_or(i64::MAX))
        })
    }
}

fn list_with(conn: &Connection, query: &ClipQuery) -> Result<ClipPage, AppError> {
    let mut clauses: Vec<String> = Vec::new();
    let mut args: Vec<Box<dyn ToSql>> = Vec::new();

    if let Some(text) = query.text.as_deref() {
        // The trigram index only helps for terms of 3+ chars; shorter queries (and mixed
        // ones) fall back to LIKE so a 2-char search is not silently empty.
        let terms: Vec<&str> = text.split_whitespace().collect();
        let fts = fts_match_query(&terms);
        if fts.is_empty() {
            // LIKE fallback: every term must appear in the title or the text, same AND
            // semantics as the FTS phrase query.
            for term in &terms {
                clauses.push("(title LIKE ? ESCAPE '\\' OR text LIKE ? ESCAPE '\\')".to_string());
                let like = format!("%{}%", escape_like(term));
                args.push(Box::new(like.clone()));
                args.push(Box::new(like));
            }
        } else {
            // `id` is the TEXT ULID, so the FTS rowid has to be matched against clips.rowid.
            clauses
                .push("rowid IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?)".to_string());
            args.push(Box::new(fts));
        }
    }

    if let Some(provider) = query.provider.as_deref() {
        clauses.push("provider = ?".to_string());
        args.push(Box::new(provider.to_string()));
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };

    let total: i64 = {
        let sql = format!("SELECT COUNT(*) FROM clips {where_sql}");
        let mut stmt = conn.prepare(&sql)?;
        stmt.query_row(
            params_from_iter(args.iter().map(|a| a.as_ref() as &dyn ToSql)),
            |row| row.get(0),
        )?
    };

    let mut page_args = args;
    page_args.push(Box::new(query.limit + 1));
    page_args.push(Box::new(query.offset));

    let sql = format!(
        "SELECT {COLUMNS} FROM clips {where_sql} ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        params_from_iter(page_args.iter().map(|a| a.as_ref() as &dyn ToSql)),
        row_to_clip,
    )?;
    let mut clips: Vec<Clip> = rows.collect::<rusqlite::Result<Vec<_>>>()?;

    let next_offset = if clips.len() as i64 > query.limit {
        clips.truncate(usize::try_from(query.limit).unwrap_or(usize::MAX));
        Some(query.offset + query.limit)
    } else {
        None
    };

    Ok(ClipPage {
        clips,
        total,
        next_offset,
    })
}

/// `"foo bar"` → `"foo" "bar"` (FTS5 phrase syntax; `"` is escaped by doubling).
fn fts_match_query(terms: &[&str]) -> String {
    let usable: Vec<String> = terms
        .iter()
        .filter(|t| t.chars().count() >= 3)
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    // Every term must be indexed, otherwise a 2-char term would silently drop results.
    if usable.len() != terms.len() {
        return String::new();
    }
    usable.join(" ")
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn row_to_clip(row: &Row<'_>) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: row.get("id")?,
        title: row.get("title")?,
        text: row.get("text")?,
        provider: row.get("provider")?,
        model: row.get("model")?,
        voice_id: row.get("voice_id")?,
        voice_name: row.get("voice_name")?,
        style: row.get("style")?,
        speed: row.get::<_, Option<f64>>("speed")?.map(|v| v as f32),
        format: row.get("format")?,
        rel_path: row.get("rel_path")?,
        bytes: row.get("bytes")?,
        duration_ms: row.get("duration_ms")?,
        sample_rate: row.get("sample_rate")?,
        channels: row.get("channels")?,
        peaks: row.get("peaks")?,
        chars: row.get("chars")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        source: row.get("source")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_clip(id: &str, title: &str, text: &str, provider: &str, created_at: i64) -> NewClip {
        NewClip {
            id: id.to_string(),
            title: title.to_string(),
            text: text.to_string(),
            provider: provider.to_string(),
            model: None,
            voice_id: "en-US-AriaNeural".to_string(),
            voice_name: Some("Aria".to_string()),
            style: None,
            speed: Some(1.0),
            format: "mp3".to_string(),
            rel_path: format!("2026/01/{id}.mp3"),
            bytes: 1234,
            duration_ms: Some(2000),
            sample_rate: Some(24_000),
            channels: Some(1),
            peaks: Some((0..96).map(|i| (i % 101) as u8).collect()),
            chars: text.chars().count() as i64,
            created_at,
            source: "synth".to_string(),
        }
    }

    fn seeded() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.insert_clip(&new_clip(
            "01A",
            "Economist weekly",
            "The world economy is slowing down again.",
            "edge",
            1_000,
        ))
        .unwrap();
        db.insert_clip(&new_clip(
            "01B",
            "Podcast intro",
            "Welcome back to the show about markets.",
            "gemini",
            2_000,
        ))
        .unwrap();
        db.insert_clip(&new_clip(
            "01C",
            "中文 标题",
            "这是一段中文文本，用于测试搜索。",
            "edge",
            3_000,
        ))
        .unwrap();
        db
    }

    #[test]
    fn insert_and_get_round_trip() {
        let db = seeded();
        let clip = db.get_clip("01A").unwrap().unwrap();
        assert_eq!(clip.title, "Economist weekly");
        assert_eq!(clip.provider, "edge");
        assert_eq!(clip.speed, Some(1.0));
        assert_eq!(clip.peaks.as_ref().unwrap().len(), 96);
        assert_eq!(clip.created_at, clip.updated_at);
        assert!(db.get_clip("missing").unwrap().is_none());
    }

    #[test]
    fn list_is_newest_first_and_paginates() {
        let db = seeded();
        let page = db.list_clips(&ClipQuery::default()).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(
            page.clips.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["01C", "01B", "01A"]
        );
        assert!(page.next_offset.is_none());

        let page = db
            .list_clips(&ClipQuery {
                limit: 2,
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.clips.len(), 2);
        assert_eq!(page.total, 3);
        assert_eq!(page.next_offset, Some(2));

        let page = db
            .list_clips(&ClipQuery {
                limit: 2,
                offset: 2,
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.clips.len(), 1);
        assert_eq!(page.clips[0].id, "01A");
        assert!(page.next_offset.is_none());
    }

    #[test]
    fn provider_filter_narrows_results() {
        let db = seeded();
        let page = db
            .list_clips(&ClipQuery {
                provider: Some("edge".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 2);
        assert!(page.clips.iter().all(|c| c.provider == "edge"));

        // "all" and blank are not filters.
        for provider in ["all", "  "] {
            let page = db
                .list_clips(&ClipQuery {
                    provider: Some(provider.into()),
                    ..ClipQuery::default()
                })
                .unwrap();
            assert_eq!(page.total, 3);
        }
    }

    #[test]
    fn long_search_terms_use_the_fts_index() {
        let db = seeded();
        let page = db
            .list_clips(&ClipQuery {
                text: Some("economy".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.clips[0].id, "01A");

        let page = db
            .list_clips(&ClipQuery {
                text: Some("markets show".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.clips[0].id, "01B");
    }

    #[test]
    fn short_search_terms_fall_back_to_like() {
        let db = seeded();
        let page = db
            .list_clips(&ClipQuery {
                text: Some("ec".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(
            page.total, 1,
            "2-char search must not silently return nothing"
        );

        // A mixed query with one short term also uses LIKE.
        let page = db
            .list_clips(&ClipQuery {
                text: Some("to show".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
    }

    #[test]
    fn search_matches_cjk_substrings() {
        let db = seeded();
        let page = db
            .list_clips(&ClipQuery {
                text: Some("中文文本".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.clips[0].id, "01C");
    }

    #[test]
    fn like_wildcards_are_escaped() {
        let db = seeded();
        let page = db
            .list_clips(&ClipQuery {
                text: Some("%".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 0, "a literal % must not match everything");
    }

    #[test]
    fn rename_updates_the_row_and_the_search_index() {
        let db = seeded();
        let renamed = db.rename_clip("01A", "  New title  ").unwrap().unwrap();
        assert_eq!(renamed.title, "New title");
        assert!(renamed.updated_at >= renamed.created_at);

        let page = db
            .list_clips(&ClipQuery {
                text: Some("New title".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);

        let page = db
            .list_clips(&ClipQuery {
                text: Some("Economist weekly".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 0, "the old title must leave the index");

        assert!(db.rename_clip("missing", "x").unwrap().is_none());
    }

    #[test]
    fn rename_rejects_empty_and_oversized_titles() {
        let db = seeded();
        assert!(db.rename_clip("01A", "   ").is_err());
        assert!(db.rename_clip("01A", &"x".repeat(201)).is_err());
    }

    #[test]
    fn delete_returns_the_removed_row() {
        let db = seeded();
        let removed = db.delete_clip("01B").unwrap().unwrap();
        assert_eq!(removed.id, "01B");
        assert!(db.get_clip("01B").unwrap().is_none());
        assert_eq!(db.count_clips().unwrap(), 2);
        assert!(db.delete_clip("01B").unwrap().is_none());

        let page = db
            .list_clips(&ClipQuery {
                text: Some("markets".into()),
                ..ClipQuery::default()
            })
            .unwrap();
        assert_eq!(page.total, 0, "deleting a row must clear its FTS entry");
    }

    #[test]
    fn limits_are_clamped() {
        let query = ClipQuery {
            limit: 10_000,
            offset: -5,
            ..ClipQuery::default()
        }
        .normalized();
        assert_eq!(query.limit, ClipQuery::MAX_LIMIT);
        assert_eq!(query.offset, 0);

        let query = ClipQuery {
            limit: 0,
            ..ClipQuery::default()
        }
        .normalized();
        assert_eq!(query.limit, ClipQuery::DEFAULT_LIMIT);
    }
}
