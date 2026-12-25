//! Text pipeline (`docs/05-algorithms.md` §1, §2, §11).
//!
//! Order of operations for one job: [`normalize_for_tts`] → [`split_chunks`] →
//! [`derive_title`] / [`build_filename`]. Everything here is pure: no I/O except
//! [`unique_filename`], which only probes a directory.

use std::path::Path;

use chrono::{DateTime, Local};
use serde::Serialize;
use specta::Type;

use crate::error::AppError;

/// Hard cap for the text of a single job (`docs/05` §1.3).
pub const MAX_TEXT_CHARS: usize = 50_000;

/// Lower bound for a chunk. A provider that reports a smaller `max_chars` is clamped to
/// this — chunking at 50 chars would make one sentence per request.
pub const MIN_CHUNK_CHARS: usize = 500;

/// Sentence-ish boundaries, ASCII + CJK (`docs/05` §2.2).
const SENTENCE_ENDERS: [char; 9] = ['.', '!', '?', '。', '！', '？', '；', ';', '…'];
/// Quotes/brackets that may sit between the terminator and the whitespace.
const CLOSING_MARKS: [char; 11] = ['"', '\'', '”', '’', ')', ']', '}', '»', '」', '』', '】'];
/// Terminators that end a title (`docs/05` §11.1).
const TITLE_ENDERS: [char; 7] = ['.', '!', '?', '。', '！', '？', '…'];
/// Punctuation stripped from the end of a title (`docs/05` §11.1 step 4).
const TITLE_TRAILING_PUNCT: &str = ".,;:!?，。；：！？";

/// One request-sized piece of the normalized text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    /// 0-based position in the job.
    pub index: usize,
    /// Trimmed text sent to the provider.
    pub text: String,
    /// Char offset (into the normalized text) of the first char of `text`.
    pub char_start: usize,
    /// Exclusive char offset of the end of `text`.
    pub char_end: usize,
}

/// Make text safe to speak: unify newlines, optionally strip Markdown, collapse
/// whitespace, trim, and enforce the length limits (`docs/05` §1).
///
/// `<...>` angle-bracket tokens are never touched — Gemini style tags such as `<sigh>`
/// must survive (`docs/03-providers.md` §5.3).
pub fn normalize_for_tts(input: &str, clean_markdown: bool) -> Result<String, AppError> {
    let unified = input.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned = if clean_markdown {
        strip_markdown(&unified)
    } else {
        unified
    };
    let out = collapse_whitespace(&cleaned).trim().to_string();

    if out.is_empty() {
        return Err(AppError::empty_text());
    }
    if out.chars().count() > MAX_TEXT_CHARS {
        return Err(AppError::text_too_long());
    }
    Ok(out)
}

/// Split normalized text into provider-sized chunks (`docs/05` §2).
///
/// Invariants (asserted in tests):
/// - every chunk is non-empty and at most `max_chars` chars (clamped to [`MIN_CHUNK_CHARS`]);
/// - a text of at most `max_chars` chars yields exactly one chunk;
/// - chunks are in input order and never overlap.
pub fn split_chunks(text: &str, max_chars: usize) -> Vec<Chunk> {
    let max_chars = max_chars.max(MIN_CHUNK_CHARS);
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();

    if n == 0 {
        return Vec::new();
    }
    if n <= max_chars {
        return vec![make_chunk(0, &chars, 0, n)];
    }

    let mut pieces: Vec<(usize, usize)> = Vec::new();
    let mut current: Option<(usize, usize)> = None;

    for (start, end) in sentence_spans(&chars) {
        if end - start > max_chars {
            // An oversized sentence becomes its own run of hard-split pieces.
            if let Some(span) = current.take() {
                pieces.push(span);
            }
            pieces.extend(split_long(&chars, start, end, max_chars));
            continue;
        }
        match current {
            None => current = Some((start, end)),
            Some((cur_start, _)) if end - cur_start <= max_chars => {
                current = Some((cur_start, end));
            }
            Some(span) => {
                pieces.push(span);
                current = Some((start, end));
            }
        }
    }
    if let Some(span) = current {
        pieces.push(span);
    }

    pieces
        .into_iter()
        .filter(|(start, end)| chars[*start..*end].iter().any(|c| !c.is_whitespace()))
        .enumerate()
        .map(|(index, (start, end))| make_chunk(index, &chars, start, end))
        .collect()
}

/// First sentence (or the first ~60 chars) of the text, for the library row and the file
/// name (`docs/05` §11.1).
pub fn derive_title(text: &str) -> String {
    let collapsed = collapse_spaces(text);
    let chars: Vec<char> = collapsed.chars().collect();

    // Cut at the first sentence end that leaves a usable amount of text.
    let mut cut = chars.len();
    for (i, c) in chars.iter().enumerate() {
        if TITLE_ENDERS.contains(c) && i >= 10 {
            cut = i;
            break;
        }
    }

    let truncated = truncate_title(&chars[..cut]);
    let trimmed =
        truncated.trim_end_matches(|c: char| c.is_whitespace() || TITLE_TRAILING_PUNCT.contains(c));

    if trimmed.is_empty() {
        "Untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Lowercase, ASCII/CJK-safe, hyphenated slug of at most 40 chars (`docs/05` §11.2).
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_dash = false;
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(c);
        } else {
            pending_dash = true;
        }
    }

    let mut slug: String = out.chars().take(40).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "clip".to_string()
    } else {
        slug
    }
}

/// `YYYYMMDD-HHMMSS_slug.ext` in the user's local time (`docs/05` §11.3).
pub fn build_filename(text_or_title: &str, created_local: DateTime<Local>, ext: &str) -> String {
    format!(
        "{}_{}.{}",
        created_local.format("%Y%m%d-%H%M%S"),
        slugify(text_or_title),
        ext
    )
}

/// Resolve a name collision inside `dir` by appending `-2`, `-3`, … before the extension.
///
/// Callers use this instead of letting the filesystem decide: two clips generated in the
/// same second must not overwrite each other.
pub fn unique_filename(dir: &Path, filename: &str) -> String {
    if !dir.join(filename).exists() {
        return filename.to_string();
    }
    let (stem, ext) = match filename.rsplit_once('.') {
        Some((stem, ext)) => (stem, ext),
        None => (filename, ""),
    };
    for n in 2..=9999 {
        let candidate = if ext.is_empty() {
            format!("{stem}-{n}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    filename.to_string()
}

// ── Markdown ──────────────────────────────────────────────────────────────────

fn strip_markdown(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_fence = false;

    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            // Fence markers are dropped; the code inside is kept verbatim.
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            lines.push(line.to_string());
            continue;
        }
        if is_horizontal_rule(line) {
            lines.push(String::new());
            continue;
        }
        lines.push(clean_line(line));
    }

    lines.join("\n")
}

fn is_horizontal_rule(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.chars().count() >= 3 && trimmed.chars().all(|c| matches!(c, '-' | '*' | '_'))
}

fn clean_line(line: &str) -> String {
    let s = line.trim_start();
    let s = strip_heading(s);
    let s = strip_blockquote(s);
    let s = strip_list_marker(s);
    let s = strip_inline_code(s);
    let s = strip_links(&s);
    strip_emphasis(&s)
}

fn strip_heading(s: &str) -> &str {
    let hashes = s.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &s[hashes..];
        if rest.starts_with(char::is_whitespace) {
            return rest.trim_start();
        }
    }
    s
}

fn strip_blockquote(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start();
        let Some(rest) = trimmed.strip_prefix('>') else {
            return trimmed;
        };
        s = rest.strip_prefix(' ').unwrap_or(rest);
    }
}

fn strip_list_marker(s: &str) -> &str {
    let trimmed = s.trim_start();

    let bullet = trimmed
        .strip_prefix('-')
        .or_else(|| trimmed.strip_prefix('*'))
        .or_else(|| trimmed.strip_prefix('+'));
    if let Some(rest) = bullet
        && rest.starts_with(char::is_whitespace)
    {
        return rest.trim_start();
    }

    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = trimmed[digits..].strip_prefix('.')
        && rest.starts_with(char::is_whitespace)
    {
        return rest.trim_start();
    }

    trimmed
}

/// Inline code: `` `x` `` → `x`. Backticks carry no meaning for a voice, so they are simply
/// removed (the content stays, including anything that looks like a link).
fn strip_inline_code(s: &str) -> String {
    s.replace('`', "")
}

/// `![alt](url)` → `alt` and `[text](url)` → `text`.
fn strip_links(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;

    while i < chars.len() {
        let bracket = if chars[i] == '!' && chars.get(i + 1) == Some(&'[') {
            Some(i + 1)
        } else if chars[i] == '[' {
            Some(i)
        } else {
            None
        };

        if let Some(open) = bracket
            && let Some((text, next)) = parse_link(&chars, open)
        {
            out.push_str(&text);
            i = next;
            continue;
        }

        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Parse `[text](url)` starting at the `[`; returns the label and the index after `)`.
fn parse_link(chars: &[char], open: usize) -> Option<(String, usize)> {
    let mut depth = 1usize;
    let mut label = String::new();
    let mut i = open + 1;
    while i < chars.len() {
        match chars[i] {
            '[' => {
                depth += 1;
                label.push('[');
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                label.push(']');
            }
            c => label.push(c),
        }
        i += 1;
    }
    if i >= chars.len() || chars.get(i + 1) != Some(&'(') {
        return None;
    }

    let mut parens = 1usize;
    let mut j = i + 2;
    while j < chars.len() {
        match chars[j] {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    return Some((label, j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// `**x**`, `__x__`, `*x*` → `x`; `_x_` → `x` only when both markers sit next to
/// whitespace, punctuation or the string edge — that is what keeps `snake_case` intact.
fn strip_emphasis(s: &str) -> String {
    let s = strip_paired(s, "**", false);
    let s = strip_paired(&s, "__", false);
    let s = strip_paired(&s, "*", false);
    strip_paired(&s, "_", true)
}

fn strip_paired(s: &str, marker: &str, require_edge: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let marker: Vec<char> = marker.chars().collect();
    let mlen = marker.len();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;

    while i < chars.len() {
        if !starts_with_at(&chars, i, &marker) {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        let inner_start = i + mlen;
        let mut close = None;
        let mut j = inner_start;
        while j < chars.len() {
            if starts_with_at(&chars, j, &marker) {
                close = Some(j);
                break;
            }
            j += 1;
        }

        let Some(close) = close else {
            out.push(chars[i]);
            i += 1;
            continue;
        };

        let open_ok = !require_edge || boundary_ok(if i == 0 { None } else { Some(chars[i - 1]) });
        let close_ok = !require_edge || boundary_ok(chars.get(close + mlen).copied());
        let inner: String = chars[inner_start..close].iter().collect();

        if open_ok && close_ok && !inner.is_empty() {
            out.push_str(&inner);
            i = close + mlen;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }

    out
}

fn starts_with_at(chars: &[char], at: usize, needle: &[char]) -> bool {
    chars.len() >= at + needle.len() && chars[at..at + needle.len()] == *needle
}

/// Edge, whitespace or punctuation — i.e. "not part of a word".
fn boundary_ok(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => c.is_whitespace() || !c.is_alphanumeric(),
    }
}

// ── Whitespace ────────────────────────────────────────────────────────────────

/// Strip trailing spaces per line, collapse runs of spaces/tabs, and cap blank runs at one
/// blank line (`docs/05` §1.2).
fn collapse_whitespace(s: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in s.split('\n') {
        let mut out = String::with_capacity(line.len());
        let mut prev_space = false;
        for c in line.chars() {
            if c == ' ' || c == '\t' {
                if !prev_space {
                    out.push(' ');
                }
                prev_space = true;
            } else {
                out.push(c);
                prev_space = false;
            }
        }
        while out.ends_with(' ') {
            out.pop();
        }
        lines.push(out);
    }

    let joined = lines.join("\n");
    let mut out = String::with_capacity(joined.len());
    let mut newline_run = 0usize;
    for c in joined.chars() {
        if c == '\n' {
            newline_run += 1;
            if newline_run <= 2 {
                out.push('\n');
            }
        } else {
            newline_run = 0;
            out.push(c);
        }
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

// ── Chunking ──────────────────────────────────────────────────────────────────

/// Non-overlapping spans covering the whole text, each ending at a sentence or newline
/// boundary (`docs/05` §2.2).
fn sentence_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let n = chars.len();
    let mut spans = Vec::new();
    let mut start = 0usize;

    for i in 0..n {
        let c = chars[i];
        let is_boundary = if c == '\n' {
            true
        } else if SENTENCE_ENDERS.contains(&c) {
            let mut j = i + 1;
            while j < n && CLOSING_MARKS.contains(&chars[j]) {
                j += 1;
            }
            j >= n || chars[j].is_whitespace()
        } else {
            false
        };

        if is_boundary {
            spans.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < n {
        spans.push((start, n));
    }
    spans
}

/// Hard-split a span that is longer than `max_chars`, preferring a word boundary
/// (`docs/05` §2.3).
fn split_long(chars: &[char], start: usize, end: usize, max_chars: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = start;

    while end - from > max_chars {
        let limit = from + max_chars;
        let whitespace = (from..limit).rev().find(|i| chars[*i].is_whitespace());
        let piece_end = match whitespace {
            Some(p) if p > from + max_chars / 3 => p + 1,
            _ => limit,
        };
        out.push((from, piece_end));
        from = piece_end;
    }
    if from < end {
        out.push((from, end));
    }
    out
}

fn make_chunk(index: usize, chars: &[char], start: usize, end: usize) -> Chunk {
    let mut s = start;
    let mut e = end;
    while s < e && chars[s].is_whitespace() {
        s += 1;
    }
    while e > s && chars[e - 1].is_whitespace() {
        e -= 1;
    }
    Chunk {
        index,
        text: chars[s..e].iter().collect(),
        char_start: s,
        char_end: e,
    }
}

// ── Titles ────────────────────────────────────────────────────────────────────

fn truncate_title(chars: &[char]) -> String {
    let limit = if is_mostly_cjk(chars) { 24 } else { 60 };
    if chars.len() <= limit {
        return chars.iter().collect();
    }

    let mut cut = limit;
    let word = |c: char| c.is_alphanumeric();
    if cut > 0
        && cut < chars.len()
        && word(chars[cut - 1])
        && word(chars[cut])
        && let Some(p) = chars[..cut].iter().rposition(|c| c.is_whitespace())
        && p >= limit / 2
    {
        cut = p;
    }

    let mut out: String = chars[..cut].iter().collect();
    while out.ends_with(char::is_whitespace) {
        out.pop();
    }
    out.push('…');
    out
}

fn is_mostly_cjk(chars: &[char]) -> bool {
    if chars.is_empty() {
        return false;
    }
    let cjk = chars.iter().filter(|c| is_cjk(**c)).count();
    cjk * 10 >= chars.len() * 3
}

fn is_cjk(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3040..=0x30FF // kana
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF // han
            | 0xAC00..=0xD7AF // hangul
            | 0xF900..=0xFAFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(input: &str) -> String {
        normalize_for_tts(input, true).unwrap()
    }

    #[test]
    fn strips_the_documented_markdown() {
        assert_eq!(norm("# Heading"), "Heading");
        assert_eq!(norm("## Heading"), "Heading");
        assert_eq!(norm("**bold** and *italic*"), "bold and italic");
        assert_eq!(norm("__bold__ and _italic_"), "bold and italic");
        assert_eq!(norm("[link](https://x.y)"), "link");
        assert_eq!(norm("![alt](https://x.y/a.png)"), "alt");
        assert_eq!(norm("> quoted"), "quoted");
        assert_eq!(norm("- item"), "item");
        assert_eq!(norm("1. item"), "item");
        assert_eq!(norm("`code`"), "code");
        assert_eq!(norm("a\n---\nb"), "a\n\nb");
        assert_eq!(norm("```rust\nlet x = 1;\n```"), "let x = 1;");
    }

    #[test]
    fn a_horizontal_rule_alone_is_empty_text() {
        assert_eq!(
            normalize_for_tts("---", true).unwrap_err().code,
            crate::error::ErrorCode::EmptyText
        );
    }

    #[test]
    fn leaves_non_markdown_text_alone() {
        assert_eq!(norm("snake_case_name stays"), "snake_case_name stays");
        assert_eq!(norm("2 * 3 = 6"), "2 * 3 = 6");
        assert_eq!(norm("#hashtag"), "#hashtag");
        assert_eq!(norm("a_b_c"), "a_b_c");
    }

    #[test]
    fn keeps_angle_bracket_tags() {
        assert_eq!(norm("Hello <sigh> world"), "Hello <sigh> world");
        assert_eq!(
            norm("[link](https://x.y) and <emphasis>tag</emphasis>"),
            "link and <emphasis>tag</emphasis>"
        );
    }

    #[test]
    fn clean_markdown_can_be_disabled() {
        let raw = "# Heading\n**bold**";
        assert_eq!(
            normalize_for_tts(raw, false).unwrap(),
            "# Heading\n**bold**"
        );
    }

    #[test]
    fn collapses_whitespace_and_blank_runs() {
        assert_eq!(norm("a   b\tc  "), "a b c");
        assert_eq!(norm("a\n\n\n\nb"), "a\n\nb");
        assert_eq!(norm("a\r\nb\rc"), "a\nb\nc");
    }

    #[test]
    fn rejects_empty_and_oversized_text() {
        assert_eq!(
            normalize_for_tts("   \n\t ", true).unwrap_err().code,
            crate::error::ErrorCode::EmptyText
        );
        let long = "a".repeat(MAX_TEXT_CHARS + 1);
        assert_eq!(
            normalize_for_tts(&long, false).unwrap_err().code,
            crate::error::ErrorCode::TextTooLong
        );
        let at_limit = "a".repeat(MAX_TEXT_CHARS);
        assert!(normalize_for_tts(&at_limit, false).is_ok());
    }

    #[test]
    fn short_text_is_a_single_chunk() {
        let chunks = split_chunks("Hello world.", 1000);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].text, "Hello world.");
        assert_eq!((chunks[0].char_start, chunks[0].char_end), (0, 12));
    }

    #[test]
    fn empty_text_yields_no_chunks() {
        assert!(split_chunks("", 1000).is_empty());
    }

    #[test]
    fn packs_sentences_up_to_the_limit() {
        let text = "One. Two. Three. Four.";
        let chunks = split_chunks(text, MIN_CHUNK_CHARS);
        assert_eq!(chunks.len(), 1);

        // Force a small limit by using a text long enough to need several chunks.
        let sentence = "Sentence number one is here. ";
        let text = sentence.repeat(60);
        let chunks = split_chunks(&text, MIN_CHUNK_CHARS);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.text.chars().count() <= MIN_CHUNK_CHARS);
            assert!(!chunk.text.is_empty());
        }
        assert_eq!(
            chunks.iter().map(|c| c.index).collect::<Vec<_>>(),
            (0..chunks.len()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn chunk_offsets_stay_inside_the_input_and_do_not_overlap() {
        let text = format!("{}. ", "word ".repeat(80)).repeat(6);
        let chunks = split_chunks(&text, MIN_CHUNK_CHARS);
        let mut previous_end = 0usize;
        for chunk in &chunks {
            assert!(chunk.char_start >= previous_end, "chunks must not overlap");
            assert!(chunk.char_end > chunk.char_start);
            assert!(chunk.char_end <= text.chars().count());
            previous_end = chunk.char_end;
        }
    }

    #[test]
    fn an_oversized_sentence_is_hard_split() {
        let text = "x".repeat(4000);
        let chunks = split_chunks(&text, MIN_CHUNK_CHARS);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.text.chars().count() <= MIN_CHUNK_CHARS);
        }
        let rebuilt: String = chunks.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(rebuilt, text);
    }

    #[test]
    fn hard_split_prefers_a_word_boundary() {
        let mut text = "word ".repeat(400);
        text.push_str("end");
        let chunks = split_chunks(&text, MIN_CHUNK_CHARS);
        for chunk in &chunks[..chunks.len() - 1] {
            assert!(
                chunk.text.ends_with(' ') || chunk.text.ends_with("word"),
                "unexpected cut: {:?}",
                &chunk.text[chunk.text.len().saturating_sub(12)..]
            );
        }
    }

    #[test]
    fn cjk_text_without_spaces_is_split_on_char_boundaries() {
        let text = "这是一个很长的句子。".repeat(200);
        let chunks = split_chunks(&text, MIN_CHUNK_CHARS);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.text.chars().count() <= MIN_CHUNK_CHARS);
        }
    }

    #[test]
    fn max_chars_is_clamped_to_the_minimum() {
        let text = "a".repeat(2000);
        let chunks = split_chunks(&text, 10);
        for chunk in &chunks {
            assert!(chunk.text.chars().count() <= MIN_CHUNK_CHARS);
        }
    }

    #[test]
    fn derives_titles_from_the_first_sentence() {
        assert_eq!(
            derive_title("Building better habits takes time. Here's how."),
            "Building better habits takes time"
        );
        // A terminator before 10 chars is skipped, so the title keeps going to the next one.
        assert_eq!(
            derive_title("Short. Next one is longer."),
            "Short. Next one is longer"
        );
        assert_eq!(
            derive_title("No terminator here at all"),
            "No terminator here at all"
        );
        assert_eq!(derive_title("   "), "Untitled");
        assert_eq!(derive_title("!!!"), "Untitled");
    }

    #[test]
    fn long_titles_are_truncated_with_an_ellipsis() {
        let title = derive_title(&"word ".repeat(40));
        assert!(title.chars().count() <= 61, "{title}");
        assert!(title.ends_with('…'));

        let cjk = derive_title(&"这是一个很长的中文标题".repeat(10));
        assert!(cjk.chars().count() <= 25, "{cjk}");
    }

    #[test]
    fn title_strips_trailing_punctuation() {
        assert_eq!(
            derive_title("A perfectly fine title, indeed!"),
            "A perfectly fine title, indeed"
        );
        assert_eq!(derive_title("标题，后面还有"), "标题，后面还有");
    }

    #[test]
    fn slugify_is_lowercase_hyphenated_and_bounded() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  --Mixed__Case--  "), "mixed-case");
        assert_eq!(slugify("!!!"), "clip");
        assert_eq!(slugify(""), "clip");
        assert!(slugify(&"word ".repeat(40)).chars().count() <= 40);
        assert_eq!(slugify("标题 Test"), "标题-test");
    }

    #[test]
    fn filename_uses_local_timestamp_and_slug() {
        let created = chrono::Local::now();
        let name = build_filename("Hello, World!", created, "mp3");
        let expected = format!("{}_hello-world.mp3", created.format("%Y%m%d-%H%M%S"));
        assert_eq!(name, expected);
    }

    #[test]
    fn unique_filename_appends_a_counter() {
        let dir = tempfile::tempdir().unwrap();
        let first = "20260101-000000_clip.mp3";
        assert_eq!(unique_filename(dir.path(), first), first);

        std::fs::write(dir.path().join(first), b"x").unwrap();
        assert_eq!(
            unique_filename(dir.path(), first),
            "20260101-000000_clip-2.mp3"
        );

        std::fs::write(dir.path().join("20260101-000000_clip-2.mp3"), b"x").unwrap();
        assert_eq!(
            unique_filename(dir.path(), first),
            "20260101-000000_clip-3.mp3"
        );
    }
}
