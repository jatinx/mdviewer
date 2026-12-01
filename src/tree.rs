//! Lazily-loaded file tree for the sidebar. Directories are only read when
//! expanded, so huge folders (node_modules, etc.) cost nothing until opened.

use std::path::{Path, PathBuf};

pub struct Node {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub expanded: bool,
    /// `None` = not loaded yet.
    pub children: Option<Vec<Node>>,
}

impl Node {
    pub fn new(path: PathBuf, is_dir: bool) -> Self {
        let name = crate::util::display_name(&path);
        Self { path, name, is_dir, expanded: false, children: None }
    }

    pub fn root(path: PathBuf, show_hidden: bool) -> Self {
        let mut n = Self::new(path, true);
        n.expanded = true;
        n.load(show_hidden);
        n
    }

    pub fn load(&mut self, show_hidden: bool) {
        self.children = Some(read_dir_sorted(&self.path, show_hidden));
    }

    /// Re-read every directory that is currently loaded, keeping expansion state.
    pub fn refresh(&mut self, show_hidden: bool) {
        if !self.is_dir || self.children.is_none() {
            return;
        }
        let old = self.children.take().unwrap_or_default();
        let mut fresh = read_dir_sorted(&self.path, show_hidden);
        for n in fresh.iter_mut().filter(|n| n.is_dir) {
            if let Some(o) = old.iter().find(|o| o.path == n.path)
                && o.children.is_some()
            {
                n.expanded = o.expanded;
                n.children = Some(Vec::new());
                n.refresh(show_hidden);
            }
        }
        self.children = Some(fresh);
    }

    /// Expand all ancestors of `target` (used to reveal the open file).
    pub fn reveal(&mut self, target: &Path, show_hidden: bool) {
        if !self.is_dir || !target.starts_with(&self.path) {
            return;
        }
        self.expanded = true;
        if self.children.is_none() {
            self.load(show_hidden);
        }
        if let Some(children) = &mut self.children {
            for c in children.iter_mut().filter(|c| c.is_dir) {
                c.reveal(target, show_hidden);
            }
        }
    }
}

fn read_dir_sorted(dir: &Path, show_hidden: bool) -> Vec<Node> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Node> = rd
        .filter_map(Result::ok)
        .filter(|e| show_hidden || !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| {
            // file_type() doesn't follow symlinks; metadata() does.
            let is_dir = e.metadata().map(|m| m.is_dir()).unwrap_or(false);
            Node::new(e.path(), is_dir)
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}
