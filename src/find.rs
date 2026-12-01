//! Find-in-document state and the plain-text matcher used in edit mode and
//! for non-markdown files. (Rendered markdown uses egui_commonmark's own
//! search, driven from `app.rs`.)

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use std::ops::Range;

/// Stop collecting after this many matches (keeps huge files responsive).
pub const MAX_MATCHES: usize = 10_000;

#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub query: String,
    pub case_sensitive: bool,
    /// Focus (and select all in) the find field next frame.
    pub focus_request: bool,

    // --- plain-text (editor) search results ---
    pub matches: Vec<Range<usize>>,
    pub active: Option<usize>,
    /// Frames left in which to scroll the editor to the active match. More than
    /// one, because the first attempt can land before the scroll area knows its
    /// content size (e.g. right after switching tab or mode).
    pub scroll_frames: u8,
    /// Identifies the (query, options, document, mode) the matches belong to.
    pub query_key: u64,
    /// Identifies the text version the matches were computed for.
    pub text_key: u64,
    /// Same idea for the rendered-markdown search.
    pub md_key: u64,
}

impl FindState {
    /// Force matches to be recomputed next frame.
    pub fn invalidate(&mut self) {
        self.query_key = 0;
        self.text_key = 0;
        self.md_key = 0;
    }

    /// The query that should actually be highlighted (empty when closed).
    pub fn effective_query(&self) -> &str {
        if self.open { &self.query } else { "" }
    }

    pub fn step(&mut self, delta: isize) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        let cur = self.active.map_or(if delta > 0 { -1 } else { 0 }, |a| a as isize);
        self.active = Some((cur + delta).rem_euclid(n as isize) as usize);
        self.scroll_frames = 2;
    }

    /// Recompute matches. If `keep_position` the active match stays the one
    /// nearest to where it was (used when the text changes under us);
    /// otherwise we jump to the first match at/after the previous one.
    pub fn recompute(&mut self, text: &str, keep_position: bool) {
        let anchor = self.active.and_then(|a| self.matches.get(a)).map_or(0, |r| r.start);
        self.matches = find_matches(text, self.effective_query(), self.case_sensitive);
        self.active = if self.matches.is_empty() {
            None
        } else {
            Some(self.matches.iter().position(|r| r.start >= anchor).unwrap_or(0))
        };
        self.scroll_frames = if !keep_position && self.active.is_some() { 2 } else { 0 };
    }
}

/// All non-overlapping occurrences of `query` in `text` (byte ranges).
pub fn find_matches(text: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        return text
            .match_indices(query)
            .take(MAX_MATCHES)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    if query.is_ascii() {
        // ASCII lowercasing keeps byte offsets identical.
        let hay = text.to_ascii_lowercase();
        let needle = query.to_ascii_lowercase();
        return hay
            .match_indices(&needle)
            .take(MAX_MATCHES)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    // Unicode, case-insensitive: compare char by char.
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let mut out = Vec::new();
    let mut starts = text.char_indices().peekable();
    while let Some((start, _)) = starts.next() {
        let mut it = text[start..].char_indices().flat_map(|(i, c)| c.to_lowercase().map(move |l| (i, c, l)));
        let mut end = None;
        let mut ok = true;
        for &n in &needle {
            match it.next() {
                Some((i, c, l)) if l == n => end = Some(start + i + c.len_utf8()),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && let Some(end) = end {
            out.push(start..end);
            if out.len() >= MAX_MATCHES {
                break;
            }
            // Skip to the end of this match (non-overlapping).
            while starts.peek().is_some_and(|&(i, _)| i < end) {
                starts.next();
            }
        }
    }
    out
}

/// Layout job for the editor with match highlighting.
#[allow(clippy::too_many_arguments)]
pub fn highlight_job(
    text: &str,
    matches: &[Range<usize>],
    active: Option<usize>,
    font: FontId,
    color: Color32,
    match_bg: Color32,
    active_bg: Color32,
    wrap_width: f32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let plain = TextFormat { font_id: font.clone(), color, ..Default::default() };
    let mut pos = 0;
    for (i, r) in matches.iter().enumerate() {
        // Ranges can be stale for one frame: the editor may have changed the
        // text after matches were computed. Skip anything that no longer
        // lands on valid char boundaries rather than panicking on the slice.
        if r.start < pos || r.end > text.len() || !text.is_char_boundary(r.start) || !text.is_char_boundary(r.end) {
            continue;
        }
        job.append(&text[pos..r.start], 0.0, plain.clone());
        let bg = if Some(i) == active { active_bg } else { match_bg };
        job.append(&text[r.clone()], 0.0, TextFormat { background: bg, ..plain.clone() });
        pos = r.end;
    }
    job.append(&text[pos..], 0.0, plain);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_ascii() {
        assert_eq!(find_matches("Foo foo FOO", "foo", false), vec![0..3, 4..7, 8..11]);
        assert_eq!(find_matches("Foo foo FOO", "foo", true), vec![4..7]);
    }

    #[test]
    fn non_overlapping() {
        assert_eq!(find_matches("aaaa", "aa", false), vec![0..2, 2..4]);
        assert_eq!(find_matches("ÄÄÄÄ", "ää", false), vec![0..4, 4..8]);
    }

    #[test]
    fn unicode_case_insensitive() {
        let t = "Grüße, GRÜSSE und grüße";
        let m = find_matches(t, "GRÜẞE", false);
        // ẞ lowercases to ß, so "Grüße" and "grüße" match; "GRÜSSE" doesn't.
        assert_eq!(m.len(), 2);
        assert_eq!(&t[m[0].clone()], "Grüße");
        assert_eq!(&t[m[1].clone()], "grüße");
    }

    #[test]
    fn highlight_job_survives_stale_ranges() {
        // Matches computed for "aé" but text has since changed: 1..2 is now
        // inside the 2-byte "é" and must be skipped, not sliced.
        let job = highlight_job("éa", &[1..2, 0..9], Some(0), FontId::monospace(12.0), Color32::WHITE, Color32::RED, Color32::BLUE, 100.0);
        assert_eq!(job.text, "éa");
    }

    #[test]
    fn empty_query() {
        assert!(find_matches("abc", "", false).is_empty());
    }

    #[test]
    fn step_wraps() {
        let mut f = FindState { open: true, query: "a".into(), ..Default::default() };
        f.recompute("a a a", false);
        assert_eq!(f.active, Some(0));
        f.step(-1);
        assert_eq!(f.active, Some(2));
        f.step(1);
        assert_eq!(f.active, Some(0));
    }
}
