//! Primitive snapshot-based undo/redo.
//!
//! Edits are grouped: consecutive changes within `GROUP_GAP` of each other
//! form one undo step. Each step stores a full copy of the text, which is
//! simple and fine for markdown-sized files; total memory is capped.

use std::time::{Duration, Instant};

const GROUP_GAP: Duration = Duration::from_millis(700);
const MAX_STEPS: usize = 300;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub struct History {
    undo: Vec<String>,
    redo: Vec<String>,
    /// Text at the start of the current (open) edit group.
    baseline: String,
    group_open: bool,
    last_change: Option<Instant>,
}

impl History {
    pub fn new(text: &str) -> Self {
        Self { baseline: text.to_owned(), ..Default::default() }
    }

    /// Call once per frame BEFORE the editor widget may modify `text`.
    /// Returns true if a group is still open (caller should schedule a repaint
    /// so the group gets closed even if the user stops typing).
    pub fn begin_frame(&mut self, text: &str) -> bool {
        if self.group_open && self.last_change.is_some_and(|t| t.elapsed() >= GROUP_GAP) {
            self.baseline.clear();
            self.baseline.push_str(text);
            self.group_open = false;
        }
        self.group_open
    }

    /// Call after the editor changed the text.
    pub fn record_change(&mut self) {
        if !self.group_open {
            self.undo.push(std::mem::take(&mut self.baseline));
            self.group_open = true;
            self.redo.clear();
            self.trim();
        }
        self.last_change = Some(Instant::now());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Replace `text` with the previous state. Returns true if something changed.
    pub fn undo(&mut self, text: &mut String) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(text, prev));
        self.reset_baseline(text);
        true
    }

    pub fn redo(&mut self, text: &mut String) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(text, next));
        self.reset_baseline(text);
        true
    }

    fn reset_baseline(&mut self, text: &str) {
        self.baseline.clear();
        self.baseline.push_str(text);
        self.group_open = false;
        self.last_change = None;
    }

    fn trim(&mut self) {
        let mut total: usize = self.undo.iter().map(String::len).sum();
        while self.undo.len() > MAX_STEPS || (total > MAX_BYTES && self.undo.len() > 1) {
            total -= self.undo.remove(0).len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip() {
        let mut text = String::from("a");
        let mut h = History::new(&text);
        h.begin_frame(&text);
        text.push('b');
        h.record_change();
        assert!(h.undo(&mut text));
        assert_eq!(text, "a");
        assert!(h.redo(&mut text));
        assert_eq!(text, "ab");
        assert!(!h.redo(&mut text));
    }

    #[test]
    fn grouping_breaks_after_gap() {
        let mut text = String::from("");
        let mut h = History::new(&text);
        text.push('x');
        h.record_change();
        h.last_change = Some(Instant::now() - GROUP_GAP * 2);
        h.begin_frame(&text);
        text.push('y');
        h.record_change();
        h.undo(&mut text);
        assert_eq!(text, "x");
        h.undo(&mut text);
        assert_eq!(text, "");
    }
}
