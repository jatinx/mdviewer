use crate::config::{Config, DEFAULT_FONT_SIZE, FontChoice, MAX_FONT_SIZE, MIN_FONT_SIZE, ThemeChoice};
use crate::find::{self, FindState};
use crate::fonts::{self, FontScan, SystemFonts};
use crate::history::History;
use crate::tree::Node;
use crate::util;
use egui::{Id, Key, KeyboardShortcut, Modifiers, RichText, TextStyle, ViewportCommand};
use egui_commonmark::{CommonMarkCache, CommonMarkScrollOptions, CommonMarkViewer, SearchOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const TOAST_TIME: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mode {
    View,
    Edit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DocKind {
    Markdown,
    Plain,
    Image,
}

/// One open tab.
struct Doc {
    path: Option<PathBuf>,
    kind: DocKind,
    mode: Mode,
    text: String,
    saved_hash: u64,
    dirty: bool,
    /// Bumped on every text change (used to know when find results are stale).
    version: u64,
    /// File used CRLF line endings; we edit with LF and convert back on save.
    crlf: bool,
    mtime: Option<SystemTime>,
    history: History,
    /// Unique per tab; salts widget ids so scroll position, cursor and
    /// viewer caches don't leak between tabs.
    generation: u64,
    /// Local link destinations found in the markdown (registered as link hooks).
    links: Vec<String>,
    links_stale: bool,
}

impl Doc {
    fn new(path: Option<PathBuf>, kind: DocKind, mode: Mode, text: String, crlf: bool, mtime: Option<SystemTime>, generation: u64) -> Self {
        Self {
            path,
            kind,
            mode,
            saved_hash: hash_str(&text),
            history: History::new(&text),
            text,
            dirty: false,
            version: 1,
            crlf,
            mtime,
            generation,
            links: Vec::new(),
            links_stale: true,
        }
    }

    fn title(&self) -> String {
        self.path.as_deref().map(util::display_name).unwrap_or_else(|| "Untitled".into())
    }

    fn base_dir(&self) -> Option<PathBuf> {
        self.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf))
    }

    fn text_changed(&mut self) {
        self.dirty = hash_str(&self.text) != self.saved_hash;
        self.links_stale = true;
        self.version += 1;
    }

    fn md_id(&self) -> Id {
        md_id(self.generation)
    }
}

fn md_id(generation: u64) -> Id {
    Id::unique(("md", generation))
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn hash_of(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish() | 1 // never 0, which means "invalid"
}

/// Actions that may discard unsaved changes go through `App::request`.
#[derive(Clone)]
enum Action {
    PickFile,
    NewFile,
    /// Close the tab with this generation.
    CloseTab(u64),
    Quit,
}

pub struct App {
    cfg: Config,
    root: Option<Node>,
    docs: Vec<Doc>,
    active: usize,
    md_cache: Option<CommonMarkCache>,
    /// Generation of the tab whose links are registered as hooks in `md_cache`.
    hooks_for: u64,
    find: FindState,
    pending: Option<Action>,
    show_settings: bool,
    show_shortcuts: bool,
    show_about: bool,
    font_scan: Option<FontScan>,
    sys_fonts: Option<SystemFonts>,
    font_filter: String,
    toast: Option<(String, Instant)>,
    next_generation: u64,
    focus_editor: bool,
    /// Cursor (char index) to place in the editor next frame (after undo/redo).
    set_cursor: Option<usize>,
    last_title: String,
    allow_close: bool,
    reveal_in_tree: bool,
    scroll_tab_into_view: bool,
    /// Tab (generation) whose save was stopped because the file changed on disk.
    conflict: Option<u64>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Vec<PathBuf>) -> Self {
        let ctx = &cc.egui_ctx;
        egui_extras::install_image_loaders(ctx);
        // Cmd +/- are used for document text size instead of UI zoom.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.global_style_mut(|s| s.url_in_tooltip = true);

        let (cfg, load_warning) = Config::load();
        let mut app = Self {
            cfg,
            root: None,
            docs: Vec::new(),
            active: 0,
            md_cache: None,
            hooks_for: 0,
            find: FindState::default(),
            pending: None,
            show_settings: false,
            show_shortcuts: false,
            show_about: false,
            font_scan: None,
            sys_fonts: None,
            font_filter: String::new(),
            toast: None,
            next_generation: 1,
            focus_editor: false,
            set_cursor: None,
            last_title: String::new(),
            allow_close: false,
            reveal_in_tree: false,
            scroll_tab_into_view: false,
            conflict: None,
        };
        if let Some(warning) = load_warning {
            app.notify(warning);
        }
        app.apply_theme(ctx);
        app.apply_fonts(ctx);

        for p in initial {
            if p.is_dir() {
                app.open_folder(p);
            } else if !p.exists() {
                app.new_file_at(p);
            } else {
                app.open_file(p);
            }
        }
        app
    }

    // ------------------------------------------------------------- accessors

    fn doc(&self) -> Option<&Doc> {
        self.docs.get(self.active)
    }

    fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    fn index_of(&self, generation: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.generation == generation)
    }

    fn any_dirty(&self) -> bool {
        self.docs.iter().any(|d| d.dirty)
    }

    fn find_field_id() -> Id {
        Id::unique("find-field")
    }

    fn find_focused(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(Self::find_field_id()))
    }

    // ---------------------------------------------------------------- settings

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.cfg.theme {
            ThemeChoice::Dark => egui::ThemePreference::Dark,
            ThemeChoice::Light => egui::ThemePreference::Light,
        });
    }

    fn apply_fonts(&mut self, ctx: &egui::Context) {
        let errs = fonts::apply(ctx, self.cfg.body_font.as_ref(), self.cfg.mono_font.as_ref());
        if let Some(e) = errs.into_iter().next() {
            self.notify(e);
        }
    }

    fn set_font_size(&mut self, size: f32) {
        self.cfg.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE).round();
        self.cfg.save();
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    // ------------------------------------------------------------ file actions

    /// Run an action, first asking about unsaved changes if needed.
    fn request(&mut self, ctx: &egui::Context, action: Action) {
        let needs_confirm = match &action {
            Action::CloseTab(g) => self.index_of(*g).is_some_and(|i| self.docs[i].dirty),
            Action::Quit => self.any_dirty(),
            _ => false,
        };
        if needs_confirm {
            self.pending = Some(action);
        } else {
            self.perform(ctx, action);
        }
    }

    fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::PickFile => {
                let mut dlg = rfd::FileDialog::new()
                    .add_filter("Markdown", util::MD_EXTS)
                    .add_filter("All files", &["*"]);
                if let Some(dir) = self.dialog_dir() {
                    dlg = dlg.set_directory(dir);
                }
                for p in dlg.pick_files().unwrap_or_default() {
                    self.open_file(p);
                }
            }
            Action::NewFile => {
                let generation = self.bump_generation();
                self.docs.push(Doc::new(None, DocKind::Markdown, Mode::Edit, String::new(), false, None, generation));
                self.activate(self.docs.len() - 1);
                self.focus_editor = true;
            }
            Action::CloseTab(g) => self.close_tab(ctx, g),
            Action::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn bump_generation(&mut self) -> u64 {
        self.next_generation += 1;
        self.next_generation
    }

    fn dialog_dir(&self) -> Option<PathBuf> {
        self.doc()
            .and_then(Doc::base_dir)
            .or_else(|| self.root.as_ref().map(|r| r.path.clone()))
    }

    fn activate(&mut self, idx: usize) {
        if idx >= self.docs.len() {
            return;
        }
        self.active = idx;
        self.scroll_tab_into_view = true;
        self.reveal_in_tree = true;
        self.find.invalidate();
    }

    fn cycle_tab(&mut self, delta: isize) {
        let n = self.docs.len() as isize;
        if n > 1 {
            self.activate((self.active as isize + delta).rem_euclid(n) as usize);
        }
    }

    fn close_tab(&mut self, ctx: &egui::Context, generation: u64) {
        let Some(idx) = self.index_of(generation) else { return };
        self.docs.remove(idx);
        if let Some(c) = &mut self.md_cache {
            c.clear_viewer(&md_id(generation));
            if self.hooks_for == generation {
                c.link_hooks_clear();
                self.hooks_for = 0;
            }
        }
        // Free decoded image textures; visible ones reload lazily.
        ctx.forget_all_images();
        if self.docs.is_empty() {
            self.active = 0;
            self.find.open = false;
        } else if idx < self.active || self.active >= self.docs.len() {
            self.activate(self.active.saturating_sub(1));
        } else {
            self.activate(self.active);
        }
    }

    fn open_file(&mut self, path: PathBuf) {
        let path = util::clean_path(std::fs::canonicalize(&path).unwrap_or(path));
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&path)) {
            self.activate(i);
            return;
        }
        match load_doc(&path) {
            Ok((kind, text, crlf, mtime)) => {
                let generation = self.bump_generation();
                self.docs.push(Doc::new(Some(path.clone()), kind, Mode::View, text, crlf, mtime, generation));
                self.activate(self.docs.len() - 1);
                self.cfg.push_recent(&path, false);
                self.cfg.save();
            }
            Err(e) => {
                self.notify(format!("Can't open {}: {e}", util::display_name(&path)));
                if !path.exists() {
                    self.cfg.recent.retain(|r| r.path != path);
                    self.cfg.save();
                }
            }
        }
    }

    /// `mdview notes.md` for a file that doesn't exist yet: open an empty tab
    /// bound to that path; the file is created on first save.
    fn new_file_at(&mut self, path: PathBuf) {
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir().map(|d| d.join(&path)).unwrap_or(path)
        };
        let parent_ok = path.parent().is_some_and(Path::is_dir);
        if !parent_ok {
            self.notify(format!("Can't create {}: folder doesn't exist", path.display()));
            return;
        }
        let path = util::clean_path(path);
        let kind = if util::is_markdown(&path) || path.extension().is_none() { DocKind::Markdown } else { DocKind::Plain };
        let generation = self.bump_generation();
        self.docs.push(Doc::new(Some(path), kind, Mode::Edit, String::new(), false, None, generation));
        self.activate(self.docs.len() - 1);
        self.focus_editor = true;
    }

    fn pick_folder(&mut self) {
        let mut dlg = rfd::FileDialog::new();
        if let Some(dir) = self.dialog_dir() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_folder() {
            self.open_folder(p);
        }
    }

    fn open_folder(&mut self, path: PathBuf) {
        let path = util::clean_path(std::fs::canonicalize(&path).unwrap_or(path));
        if !path.is_dir() {
            self.notify(format!("Folder not found: {}", path.display()));
            self.cfg.recent.retain(|r| r.path != path);
            self.cfg.save();
            return;
        }
        self.root = Some(Node::root(path.clone(), self.cfg.show_hidden));
        self.cfg.sidebar_visible = true;
        self.cfg.push_recent(&path, true);
        self.cfg.save();
        self.reveal_in_tree = true;
    }

    /// Save tab `idx`; returns false if cancelled or failed.
    fn save(&mut self, idx: usize, save_as: bool) -> bool {
        self.save_impl(idx, save_as, false)
    }

    /// `force` skips the "changed on disk since it was opened" check.
    fn save_impl(&mut self, idx: usize, save_as: bool, force: bool) -> bool {
        // Don't silently overwrite edits made by another program.
        if !force
            && !save_as
            && let Some(doc) = self.docs.get(idx)
            && let Some(path) = &doc.path
            && doc.mtime.is_some()
            && path.exists()
            && mtime(path) != doc.mtime
        {
            self.conflict = Some(doc.generation);
            return false;
        }
        let root_dir = self.root.as_ref().map(|r| r.path.clone());
        let Some(doc) = self.docs.get_mut(idx) else { return false };
        if doc.kind == DocKind::Image {
            return false;
        }
        let path = match (&doc.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut dlg = rfd::FileDialog::new()
                    .add_filter("Markdown", util::MD_EXTS)
                    .set_file_name(doc.path.as_deref().map(util::display_name).unwrap_or_else(|| "untitled.md".into()));
                if let Some(dir) = doc.base_dir().or(root_dir) {
                    dlg = dlg.set_directory(dir);
                }
                match dlg.save_file() {
                    Some(p) => util::clean_path(p),
                    None => return false,
                }
            }
        };
        let out = if doc.crlf { doc.text.replace('\n', "\r\n") } else { doc.text.clone() };
        match util::atomic_write(&path, out.as_bytes()) {
            Ok(()) => {
                doc.saved_hash = hash_str(&doc.text);
                doc.dirty = false;
                doc.mtime = mtime(&path);
                if doc.path.as_ref() != Some(&path) {
                    if util::is_markdown(&path) {
                        doc.kind = DocKind::Markdown;
                    }
                    doc.path = Some(path.clone());
                    doc.links_stale = true;
                    self.cfg.push_recent(&path, false);
                    self.cfg.save();
                    let show_hidden = self.cfg.show_hidden;
                    if let Some(r) = &mut self.root {
                        r.refresh(show_hidden);
                    }
                    self.reveal_in_tree = true;
                }
                self.notify(format!("Saved {}", util::display_name(&path)));
                true
            }
            Err(e) => {
                self.notify(format!("Save failed: {e}"));
                false
            }
        }
    }

    /// Save every dirty tab; stops (returning false) if one is cancelled/fails.
    fn save_all(&mut self) -> bool {
        for i in 0..self.docs.len() {
            if self.docs[i].dirty {
                self.activate(i); // show which file a Save As dialog is for
                if !self.save(i, false) {
                    return false;
                }
            }
        }
        true
    }

    /// When the window regains focus, reload files that changed on disk and
    /// have no unsaved edits.
    fn check_external_changes(&mut self, ctx: &egui::Context) {
        let mut reloaded = 0;
        for doc in &mut self.docs {
            let Some(path) = doc.path.clone() else { continue };
            if doc.dirty || doc.kind == DocKind::Image {
                continue;
            }
            let now = mtime(&path);
            if now.is_some()
                && now != doc.mtime
                && let Ok((kind, text, crlf, mtime)) = load_doc(&path)
            {
                doc.kind = kind;
                doc.saved_hash = hash_str(&text);
                doc.history = History::new(&text);
                doc.text = text;
                doc.crlf = crlf;
                doc.mtime = mtime;
                doc.dirty = false;
                doc.links_stale = true;
                doc.version += 1;
                reloaded += 1;
            }
        }
        if reloaded > 0 {
            self.hooks_for = 0;
            ctx.request_repaint();
            self.notify(if reloaded == 1 {
                "Reloaded 1 file changed on disk".to_string()
            } else {
                format!("Reloaded {reloaded} files changed on disk")
            });
        }
    }

    fn toggle_mode(&mut self) {
        let Some(doc) = self.doc_mut() else { return };
        if doc.kind == DocKind::Image {
            return;
        }
        doc.mode = match doc.mode {
            Mode::View => Mode::Edit,
            Mode::Edit => Mode::View,
        };
        let editing = doc.mode == Mode::Edit;
        self.focus_editor = editing;
        self.find.invalidate();
    }

    fn undo_redo(&mut self, redo: bool) {
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        if doc.mode != Mode::Edit {
            return;
        }
        let before = doc.text.clone();
        let changed = if redo { doc.history.redo(&mut doc.text) } else { doc.history.undo(&mut doc.text) };
        if changed {
            let at = util::first_diff(&before, &doc.text);
            self.set_cursor = Some(util::char_index(&doc.text, at));
            doc.text_changed();
        }
    }

    // ------------------------------------------------------------------ find

    fn open_find(&mut self) {
        if self.doc().is_some_and(|d| d.kind != DocKind::Image) {
            self.find.open = true;
            self.find.focus_request = true;
            self.find.invalidate();
        }
    }

    fn close_find(&mut self) {
        self.find.open = false;
        self.find.invalidate();
        self.focus_editor = self.doc().is_some_and(|d| d.mode == Mode::Edit);
    }

    /// Is the active tab showing rendered markdown?
    fn md_view_active(&self) -> bool {
        self.doc().is_some_and(|d| d.kind == DocKind::Markdown && d.mode == Mode::View)
    }

    fn find_step(&mut self, delta: isize) {
        if !self.find.open {
            return;
        }
        if self.md_view_active() {
            let id = self.doc().map(Doc::md_id).unwrap();
            if let Some(c) = &mut self.md_cache {
                c.go_to_match(&id, delta);
            }
        } else {
            self.find.step(delta);
        }
    }

    /// Bring search results in sync with the query and the active document.
    fn update_find(&mut self) {
        let Some(doc) = self.docs.get(self.active) else { return };
        if doc.kind == DocKind::Image {
            return;
        }
        let query = self.find.effective_query().to_owned();
        let case = self.find.case_sensitive;
        if doc.kind == DocKind::Markdown && doc.mode == Mode::View {
            let key = hash_of((&query, case, doc.generation, doc.version));
            if key != self.find.md_key {
                self.find.md_key = key;
                let id = doc.md_id();
                let cache = self.md_cache.get_or_insert_with(CommonMarkCache::default);
                *cache.search_query_mut(&id) = query;
                *cache.search_options_mut(&id) =
                    if case { SearchOptions::CASE_SENSITIVE } else { SearchOptions::empty() };
                cache.update_search_matches(&id, &doc.text);
            }
        } else {
            let qkey = hash_of((&query, case, doc.generation, doc.mode));
            let tkey = hash_of(doc.version);
            if qkey != self.find.query_key {
                self.find.query_key = qkey;
                self.find.text_key = tkey;
                self.find.recompute(&doc.text, false);
            } else if tkey != self.find.text_key {
                // Text edited while find is open: refresh without jumping.
                self.find.text_key = tkey;
                self.find.recompute(&doc.text, true);
            }
        }
    }

    // -------------------------------------------------------------- shortcuts

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
        // Order matters: shortcuts with SHIFT must be consumed before their
        // non-shift versions, because matching ignores extra shift.
        let sc = |m, k| KeyboardShortcut::new(m, k);
        let fire = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        let find_focused = Self::find_focused(ctx);

        // Tabs
        if fire(sc(ctrl_shift, Key::Tab)) || fire(sc(cmd_alt, Key::ArrowLeft)) {
            self.cycle_tab(-1);
        }
        if fire(sc(ctrl, Key::Tab)) || fire(sc(cmd_alt, Key::ArrowRight)) {
            self.cycle_tab(1);
        }
        let nums = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (i, k) in nums.into_iter().enumerate() {
            if fire(sc(cmd, k)) {
                let idx = if k == Key::Num9 { self.docs.len().saturating_sub(1) } else { i };
                self.activate(idx);
            }
        }

        // Find
        if fire(sc(cmd, Key::F)) {
            self.open_find();
        }
        if fire(sc(cmd_shift, Key::G)) || fire(sc(Modifiers::SHIFT, Key::F3)) {
            self.find_step(-1);
        }
        if fire(sc(cmd, Key::G)) || fire(sc(Modifiers::NONE, Key::F3)) {
            self.find_step(1);
        }
        if find_focused {
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                self.find_step(-1);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                self.find_step(1);
            }
        }
        if (self.show_shortcuts || self.show_about) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.show_shortcuts = false;
            self.show_about = false;
        } else if self.find.open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close_find();
        }

        // Files
        if fire(sc(cmd_shift, Key::S)) {
            self.save(self.active, true);
        }
        if fire(sc(cmd, Key::S)) {
            self.save(self.active, false);
        }
        if fire(sc(cmd_shift, Key::O)) {
            self.pick_folder();
        }
        if fire(sc(cmd, Key::O)) {
            self.request(ctx, Action::PickFile);
        }
        if fire(sc(cmd, Key::N)) {
            self.request(ctx, Action::NewFile);
        }
        if fire(sc(cmd, Key::W))
            && let Some(g) = self.doc().map(|d| d.generation)
        {
            self.request(ctx, Action::CloseTab(g));
        }
        if fire(sc(cmd, Key::Q)) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }

        // View / edit
        // Alt+Z (Option+Z on macOS) toggles word wrap, like VS Code. On macOS that
        // key combo also types "Ω", so drop text input from this frame.
        if ctx.input(|i| i.modifiers.alt && !i.modifiers.command) && fire(sc(Modifiers::ALT, Key::Z)) {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
            self.cfg.word_wrap = !self.cfg.word_wrap;
            self.cfg.save();
            self.notify(if self.cfg.word_wrap { "Word wrap on" } else { "Word wrap off" });
        }
        if fire(sc(cmd, Key::B)) {
            self.cfg.sidebar_visible = !self.cfg.sidebar_visible;
            self.cfg.save();
        }
        if fire(sc(cmd, Key::E)) {
            self.toggle_mode();
        }
        // While typing in the find field, let it keep its own undo.
        if !find_focused {
            if fire(sc(cmd_shift, Key::Z)) || fire(sc(cmd, Key::Y)) {
                self.undo_redo(true);
            }
            if fire(sc(cmd, Key::Z)) {
                self.undo_redo(false);
            }
        }
        if fire(sc(cmd, Key::Equals)) || fire(sc(cmd, Key::Plus)) {
            self.set_font_size(self.cfg.font_size + 1.0);
        }
        if fire(sc(cmd, Key::Minus)) {
            self.set_font_size(self.cfg.font_size - 1.0);
        }
        if fire(sc(cmd, Key::Num0)) {
            self.set_font_size(DEFAULT_FONT_SIZE);
        }
        if fire(sc(cmd, Key::Comma)) {
            self.open_settings(ctx);
        }
        if fire(sc(cmd, Key::Slash)) || fire(sc(Modifiers::NONE, Key::F1)) {
            self.show_shortcuts = !self.show_shortcuts;
        }
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        self.show_settings = true;
        if self.sys_fonts.is_none() && self.font_scan.is_none() {
            self.font_scan = Some(fonts::start_scan(ctx));
        }
    }

    // --------------------------------------------------------------------- UI

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let has_doc = self.doc().is_some();
        let has_text_doc = self.doc().is_some_and(|d| d.kind != DocKind::Image);
        let many_tabs = self.docs.len() > 1;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.add(egui::Button::new("New File").shortcut_text(sc_text(&ctx, Key::N, false))).clicked() {
                    self.request(&ctx, Action::NewFile);
                }
                if ui.add(egui::Button::new("Open File…").shortcut_text(sc_text(&ctx, Key::O, false))).clicked() {
                    self.request(&ctx, Action::PickFile);
                }
                if ui.add(egui::Button::new("Open Folder…").shortcut_text(sc_text(&ctx, Key::O, true))).clicked() {
                    self.pick_folder();
                }
                ui.separator();
                if ui.add_enabled(has_text_doc, egui::Button::new("Save").shortcut_text(sc_text(&ctx, Key::S, false))).clicked() {
                    self.save(self.active, false);
                }
                if ui.add_enabled(has_text_doc, egui::Button::new("Save As…").shortcut_text(sc_text(&ctx, Key::S, true))).clicked() {
                    self.save(self.active, true);
                }
                if ui.add_enabled(self.any_dirty(), egui::Button::new("Save All")).clicked() {
                    self.save_all();
                }
                ui.separator();
                if ui.add_enabled(has_doc, egui::Button::new("Close Tab").shortcut_text(sc_text(&ctx, Key::W, false))).clicked()
                    && let Some(g) = self.doc().map(|d| d.generation)
                {
                    self.request(&ctx, Action::CloseTab(g));
                }
                if ui.add_enabled(self.root.is_some(), egui::Button::new("Close Folder")).clicked() {
                    self.root = None;
                }
                ui.separator();
                if ui.add(egui::Button::new("Quit").shortcut_text(sc_text(&ctx, Key::Q, false))).clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                let editing = self.doc().is_some_and(|d| d.mode == Mode::Edit);
                let (can_undo, can_redo) =
                    self.doc().map_or((false, false), |d| (d.history.can_undo(), d.history.can_redo()));
                if ui.add_enabled(editing && can_undo, egui::Button::new("Undo").shortcut_text(sc_text(&ctx, Key::Z, false))).clicked() {
                    self.undo_redo(false);
                }
                if ui.add_enabled(editing && can_redo, egui::Button::new("Redo").shortcut_text(sc_text(&ctx, Key::Z, true))).clicked() {
                    self.undo_redo(true);
                }
                ui.separator();
                if ui.add_enabled(has_text_doc, egui::Button::new("Find…").shortcut_text(sc_text(&ctx, Key::F, false))).clicked() {
                    self.open_find();
                }
                if ui.add_enabled(self.find.open, egui::Button::new("Find Next").shortcut_text(sc_text(&ctx, Key::G, false))).clicked() {
                    self.find_step(1);
                }
                if ui.add_enabled(self.find.open, egui::Button::new("Find Previous").shortcut_text(sc_text(&ctx, Key::G, true))).clicked() {
                    self.find_step(-1);
                }
                ui.separator();
                let label = if editing { "Switch to View Mode" } else { "Switch to Edit Mode" };
                if ui.add_enabled(has_text_doc, egui::Button::new(label).shortcut_text(sc_text(&ctx, Key::E, false))).clicked() {
                    self.toggle_mode();
                }
            });
            ui.menu_button("View", |ui| {
                if ui.add(egui::Button::new("Toggle Sidebar").shortcut_text(sc_text(&ctx, Key::B, false))).clicked() {
                    self.cfg.sidebar_visible = !self.cfg.sidebar_visible;
                    self.cfg.save();
                }
                ui.separator();
                let mut fit = self.cfg.fit_width;
                if ui.checkbox(&mut fit, "Fit to Window Width").clicked() {
                    self.cfg.fit_width = fit;
                    self.cfg.save();
                }
                let mut wrap = self.cfg.word_wrap;
                let wrap_sc = ctx.format_shortcut(&KeyboardShortcut::new(Modifiers::ALT, Key::Z));
                if ui.checkbox(&mut wrap, format!("Word Wrap    {wrap_sc}")).clicked() {
                    self.cfg.word_wrap = wrap;
                    self.cfg.save();
                }
                ui.separator();
                let theme_label = match self.cfg.theme {
                    ThemeChoice::Dark => "Light Theme",
                    ThemeChoice::Light => "Dark Theme",
                };
                if ui.button(theme_label).clicked() {
                    self.cfg.theme = match self.cfg.theme {
                        ThemeChoice::Dark => ThemeChoice::Light,
                        ThemeChoice::Light => ThemeChoice::Dark,
                    };
                    self.apply_theme(&ctx);
                    self.cfg.save();
                }
                ui.separator();
                let ctrl_tab = |shift: bool| {
                    let m = if shift { Modifiers::CTRL | Modifiers::SHIFT } else { Modifiers::CTRL };
                    ctx.format_shortcut(&KeyboardShortcut::new(m, Key::Tab))
                };
                if ui.add_enabled(many_tabs, egui::Button::new("Next Tab").shortcut_text(ctrl_tab(false))).clicked() {
                    self.cycle_tab(1);
                }
                if ui.add_enabled(many_tabs, egui::Button::new("Previous Tab").shortcut_text(ctrl_tab(true))).clicked() {
                    self.cycle_tab(-1);
                }
                ui.separator();
                if ui.add(egui::Button::new("Bigger Text").shortcut_text(sc_text(&ctx, Key::Equals, false))).clicked() {
                    self.set_font_size(self.cfg.font_size + 1.0);
                }
                if ui.add(egui::Button::new("Smaller Text").shortcut_text(sc_text(&ctx, Key::Minus, false))).clicked() {
                    self.set_font_size(self.cfg.font_size - 1.0);
                }
                if ui.add(egui::Button::new("Reset Text Size").shortcut_text(sc_text(&ctx, Key::Num0, false))).clicked() {
                    self.set_font_size(DEFAULT_FONT_SIZE);
                }
                ui.separator();
                if ui.add(egui::Button::new("Settings…").shortcut_text(sc_text(&ctx, Key::Comma, false))).clicked() {
                    self.open_settings(&ctx);
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.add(egui::Button::new("Keyboard Shortcuts").shortcut_text(sc_text(&ctx, Key::Slash, false))).clicked() {
                    self.show_shortcuts = true;
                }
                ui.separator();
                if ui.button("About mdview").clicked() {
                    self.show_about = true;
                }
            });

            // Right side: mode toggle for the active tab.
            let mut toggle = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(doc) = self.doc()
                    && doc.kind != DocKind::Image
                {
                    let (txt, tip) = match doc.mode {
                        Mode::View => ("✏ Edit", "Switch to edit mode"),
                        Mode::Edit => ("👁 View", "Switch to view mode"),
                    };
                    if ui.button(txt).on_hover_text(format!("{tip} ({})", sc_text(&ctx, Key::E, false))).clicked() {
                        toggle = true;
                    }
                }
            });
            if toggle {
                self.toggle_mode();
            }
        });
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let scroll_into_view = std::mem::take(&mut self.scroll_tab_into_view);
        let mut activate: Option<usize> = None;
        let mut close: Option<u64> = None;
        let mut new_file = false;

        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, doc) in self.docs.iter().enumerate() {
                    let selected = i == self.active;
                    let visuals = ui.visuals();
                    let fill = if selected { visuals.extreme_bg_color } else { egui::Color32::TRANSPARENT };
                    let stroke = if selected { visuals.widgets.noninteractive.bg_stroke } else { egui::Stroke::NONE };
                    let frame = egui::Frame::new()
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(4)
                        .inner_margin(egui::Margin { left: 8, right: 4, top: 3, bottom: 3 })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let mut title = RichText::new(doc.title());
                            if !selected {
                                title = title.weak();
                            }
                            let label = ui.add(egui::Label::new(title).sense(egui::Sense::click()).selectable(false));
                            // Dirty tabs show ● in place of ×, like VS Code (× on hover).
                            let close_txt = if doc.dirty && !label.hovered() { "●" } else { "×" };
                            let x = ui.add(egui::Button::new(close_txt).small().frame(false));
                            (label, x)
                        });
                    let (label, x) = frame.inner;
                    let tip = doc.path.as_ref().map_or_else(|| "Unsaved new file".into(), |p| p.display().to_string());
                    let label = label.on_hover_text(tip);
                    if label.clicked() {
                        activate = Some(i);
                    }
                    if label.middle_clicked() || x.clicked() {
                        close = Some(doc.generation);
                    }
                    if selected && scroll_into_view {
                        frame.response.scroll_to_me(None);
                    }
                }
                if ui.add(egui::Button::new("+").small().frame(false)).on_hover_text("New file").clicked() {
                    new_file = true;
                }
            });
        });

        if let Some(i) = activate {
            self.activate(i);
        }
        if let Some(g) = close {
            self.request(&ctx, Action::CloseTab(g));
        }
        if new_file {
            self.request(&ctx, Action::NewFile);
        }
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        let (count, active) = if self.md_view_active() {
            let id = self.doc().map(Doc::md_id).unwrap();
            self.md_cache.as_ref().map_or((0, None), |c| (c.search_ranges(&id).len(), c.active_match(&id)))
        } else {
            (self.find.matches.len(), self.find.active)
        };

        let mut step = 0isize;
        let mut close = false;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .id(Self::find_field_id())
                    .hint_text("Find")
                    .desired_width(240.0),
            );
            if std::mem::take(&mut self.find.focus_request) {
                resp.request_focus();
                // Select the existing query so typing replaces it.
                if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), resp.id) {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&self.find.query)));
                    st.store(ui.ctx(), resp.id);
                }
            }
            let status = match (self.find.query.is_empty(), count, active) {
                (true, _, _) => String::new(),
                (false, 0, _) => "No results".into(),
                (false, n, Some(a)) => format!("{} of {n}{}", a + 1, if n >= find::MAX_MATCHES { "+" } else { "" }),
                (false, n, None) => format!("{n} found"),
            };
            ui.label(RichText::new(status).small().weak());
            if ui.add_enabled(count > 0, egui::Button::new("↑").small()).on_hover_text("Previous (Shift+Enter)").clicked() {
                step = -1;
            }
            if ui.add_enabled(count > 0, egui::Button::new("↓").small()).on_hover_text("Next (Enter)").clicked() {
                step = 1;
            }
            if ui
                .add(egui::Button::selectable(self.find.case_sensitive, "Aa").small())
                .on_hover_text("Match case")
                .clicked()
            {
                self.find.case_sensitive = !self.find.case_sensitive;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if ui.add(egui::Button::new("×").small().frame(false)).on_hover_text("Close (Esc)").clicked() {
                    close = true;
                }
            });
        });
        if step != 0 {
            self.find_step(step);
        }
        if close {
            self.close_find();
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let show_hidden = self.cfg.show_hidden;
        let current = self.doc().and_then(|d| d.path.clone());
        let mut clicked: Option<PathBuf> = None;

        let Some(root) = &mut self.root else {
            ui.add_space(8.0);
            ui.label(RichText::new("No folder open").weak());
            ui.add_space(4.0);
            if ui.button("Open Folder…").clicked() {
                self.pick_folder();
            }
            return;
        };

        if std::mem::take(&mut self.reveal_in_tree)
            && let Some(cur) = &current
        {
            root.reveal(cur, show_hidden);
        }

        let mut close = false;
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(root.name.to_uppercase()).small().strong()).truncate())
                .on_hover_text(root.path.display().to_string());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close folder").clicked() {
                    close = true;
                }
                if ui.small_button("⟳").on_hover_text("Refresh").clicked() {
                    refresh = true;
                }
            });
        });
        ui.separator();
        if refresh {
            root.refresh(show_hidden);
        }

        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if let Some(children) = &mut root.children {
                for child in children.iter_mut() {
                    tree_ui(ui, child, 0, current.as_deref(), &mut clicked, show_hidden);
                }
                if children.is_empty() {
                    ui.label(RichText::new("(empty)").weak());
                }
            }
        });

        if close {
            self.root = None;
        }
        if let Some(p) = clicked {
            self.open_file(p);
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.set_max_width(520.0);
                ui.add_space(48.0);
                ui.label(RichText::new("mdview").size(32.0).strong());
                ui.label(RichText::new(format!("Markdown reader & editor · v{}", env!("CARGO_PKG_VERSION"))).weak());
                ui.add_space(24.0);
                ui.horizontal(|ui| {
                    if ui.button("📄 Open File…").clicked() {
                        self.request(&ctx, Action::PickFile);
                    }
                    if ui.button("📁 Open Folder…").clicked() {
                        self.pick_folder();
                    }
                    if ui.button("➕ New File").clicked() {
                        self.request(&ctx, Action::NewFile);
                    }
                });
                ui.add_space(28.0);

                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Recent").strong());
                        if !self.cfg.recent.is_empty() {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Clear").clicked() {
                                    self.cfg.recent.clear();
                                    self.cfg.save();
                                }
                            });
                        }
                    });
                    ui.separator();
                    if self.cfg.recent.is_empty() {
                        ui.label(RichText::new("Nothing opened yet.").weak());
                    }
                    let mut open: Option<(PathBuf, bool)> = None;
                    for r in &self.cfg.recent {
                        let icon = if r.is_dir { "📁" } else { "📄" };
                        let parent = r.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                        let resp = ui
                            .horizontal(|ui| {
                                let b = ui.add(
                                    egui::Button::new(format!("{icon} {}", util::display_name(&r.path))).frame(false),
                                );
                                ui.add(egui::Label::new(RichText::new(parent).weak().small()).truncate());
                                b
                            })
                            .inner;
                        if resp.on_hover_text(r.path.display().to_string()).clicked() {
                            open = Some((r.path.clone(), r.is_dir));
                        }
                    }
                    if let Some((p, is_dir)) = open {
                        if is_dir {
                            self.open_folder(p);
                        } else {
                            self.open_file(p);
                        }
                    }

                    ui.add_space(28.0);
                    ui.label(RichText::new("Shortcuts").strong());
                    ui.separator();
                    egui::Grid::new("shortcuts").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                        for (keys, what) in shortcut_sections(&ctx).into_iter().flat_map(|(_, rows)| rows) {
                            if WELCOME_ESSENTIALS.contains(&what) {
                                ui.label(RichText::new(keys).monospace());
                                ui.label(what);
                                ui.end_row();
                            }
                        }
                    });
                    ui.label(RichText::new("All shortcuts: Help → Keyboard Shortcuts").small().weak());
                });
            });
        });
    }

    fn document(&mut self, ui: &mut egui::Ui) {
        let size = self.cfg.font_size;
        apply_doc_text_style(ui.style_mut(), size);
        // Fixed reading column only when "fit to width" is off (0 = legacy "full").
        let reading_width = if self.cfg.fit_width { 0.0 } else { self.cfg.reading_width };
        let word_wrap = self.cfg.word_wrap;
        let focus_editor = std::mem::take(&mut self.focus_editor);
        let set_cursor = self.set_cursor.take();
        let ctx = ui.ctx().clone();
        let mut navigate: Option<PathBuf> = None;

        let Some(doc) = self.docs.get_mut(self.active) else { return };
        let avail = ui.available_width();
        let side_margin = if reading_width > 0.0 && avail > reading_width + 48.0 {
            ((avail - reading_width) / 2.0).floor()
        } else {
            24.0
        };

        match (doc.kind, doc.mode) {
            (DocKind::Image, _) => {
                let uri = file_uri(doc.path.as_deref().unwrap_or(Path::new("")));
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .id_salt(("image", doc.generation))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(16.0);
                            ui.add(egui::Image::new(uri).max_width(avail - 32.0).fit_to_original_size(1.0));
                        });
                    });
            }
            (DocKind::Markdown, Mode::View) => {
                let cache = self.md_cache.get_or_insert_with(CommonMarkCache::default);
                if doc.links_stale || self.hooks_for != doc.generation {
                    doc.links = collect_local_links(&doc.text);
                    doc.links_stale = false;
                    cache.link_hooks_clear();
                    for l in &doc.links {
                        cache.add_link_hook(l.clone());
                    }
                    self.hooks_for = doc.generation;
                }
                let base = doc.base_dir().map(|d| dir_uri(&d)).unwrap_or_else(|| "file://".into());
                let opts = CommonMarkScrollOptions::default()
                    .viewport_cache(true)
                    .content_margin(egui::Margin::symmetric(24, 16));
                // egui margins are i8, so center the reading column by
                // narrowing the rect the viewer (and its scroll area) gets.
                let full = ui.available_rect_before_wrap();
                let col_w = if side_margin > 24.0 { reading_width + 48.0 } else { full.width() };
                let col = egui::Rect::from_center_size(full.center(), egui::vec2(col_w, full.height()));
                ui.scope_builder(egui::UiBuilder::new().max_rect(col), |ui| {
                    CommonMarkViewer::new()
                        .default_implicit_uri_scheme(base)
                        // Note: egui_commonmark lays out at max(this, available width),
                        // so this must never exceed the column's inner width.
                        .max_image_width(Some((col_w - 56.0).max(64.0) as usize))
                        .enable_scroll_to_heading(true)
                        .wrap_table_cells(word_wrap)
                        .show_scrollable(doc.md_id(), ui, cache, &opts, &doc.text);
                });
                if let Some(base) = doc.base_dir() {
                    for l in &doc.links {
                        if cache.get_link_hook(l) == Some(true) {
                            navigate = Some(util::resolve_link(&base, l));
                        }
                    }
                }
            }
            (DocKind::Plain, Mode::View) => {
                // Read-only text editor: selectable, and shares find highlighting.
                let mut ro: &str = &doc.text;
                text_area(ui, &mut ro, None, doc.generation, &mut self.find, side_margin, word_wrap, false, None);
            }
            (_, Mode::Edit) => {
                if doc.history.begin_frame(&doc.text) {
                    ctx.request_repaint_after(Duration::from_millis(750));
                }
                let changed = text_area(
                    ui,
                    &mut doc.text,
                    Some(()),
                    doc.generation,
                    &mut self.find,
                    side_margin,
                    word_wrap,
                    focus_editor,
                    set_cursor,
                );
                if changed {
                    doc.history.record_change();
                    doc.text_changed();
                }
            }
        }

        if let Some(p) = navigate {
            if p.is_dir() {
                self.open_folder(p);
            } else if p.exists() {
                self.open_file(p);
            } else {
                self.notify(format!("Link target not found: {}", p.display()));
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        if self.sys_fonts.is_none() {
            let done = self.font_scan.as_ref().and_then(|scan| scan.lock().unwrap().take());
            if let Some(f) = done {
                self.sys_fonts = Some(f);
                self.font_scan = None;
            }
        }

        let mut open = true;
        let mut fonts_changed = false;
        let mut theme_changed = false;
        let mut cfg_changed = false;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                egui::Grid::new("settings-grid").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    ui.label("Theme");
                    ui.horizontal(|ui| {
                        theme_changed |= ui.radio_value(&mut self.cfg.theme, ThemeChoice::Dark, "Dark").changed();
                        theme_changed |= ui.radio_value(&mut self.cfg.theme, ThemeChoice::Light, "Light").changed();
                    });
                    ui.end_row();

                    ui.label("Text size");
                    let mut size = self.cfg.font_size;
                    if ui.add(egui::Slider::new(&mut size, MIN_FONT_SIZE..=MAX_FONT_SIZE).step_by(1.0)).changed() {
                        self.cfg.font_size = size;
                        cfg_changed = true;
                    }
                    ui.end_row();

                    ui.label("Width");
                    ui.vertical(|ui| {
                        cfg_changed |= ui.checkbox(&mut self.cfg.fit_width, "Fit to window width").changed();
                        let mut w = self.cfg.reading_width.max(400.0);
                        if ui
                            .add_enabled(
                                !self.cfg.fit_width,
                                egui::Slider::new(&mut w, 400.0..=1600.0).step_by(20.0).suffix(" px"),
                            )
                            .on_disabled_hover_text("Turn off \"Fit to window width\" to use a fixed reading width")
                            .changed()
                        {
                            self.cfg.reading_width = w;
                            cfg_changed = true;
                        }
                    });
                    ui.end_row();

                    ui.label("Word wrap");
                    cfg_changed |= ui
                        .checkbox(&mut self.cfg.word_wrap, "Wrap long lines and table cells")
                        .changed();
                    ui.end_row();

                    ui.label("Hidden files");
                    if ui.checkbox(&mut self.cfg.show_hidden, "Show dotfiles in sidebar").changed() {
                        cfg_changed = true;
                        let sh = self.cfg.show_hidden;
                        if let Some(r) = &mut self.root {
                            r.refresh(sh);
                        }
                    }
                    ui.end_row();

                    let fonts = self.sys_fonts.clone();
                    ui.label("Text font");
                    fonts_changed |= font_combo(ui, "body-font", &mut self.cfg.body_font, fonts.as_ref().map(|f| &f.all[..]), &mut self.font_filter);
                    ui.end_row();

                    ui.label("Code font");
                    fonts_changed |= font_combo(ui, "mono-font", &mut self.cfg.mono_font, fonts.as_ref().map(|f| &f.mono[..]), &mut self.font_filter);
                    ui.end_row();
                });
                ui.add_space(6.0);
                if let Some(p) = crate::config::config_path() {
                    ui.label(RichText::new(format!("Config: {}", p.display())).small().weak());
                }
                ui.label(RichText::new(format!("mdview v{}", env!("CARGO_PKG_VERSION"))).small().weak());
                if let Some(p) = crate::config::crash_log_path().filter(|p| p.exists()) {
                    ui.label(RichText::new(format!("Crash log: {}", p.display())).small().weak());
                }
            });
        if !open {
            self.show_settings = false;
            // Drop the font list; it's cheap to rescan and we want minimal RAM.
            self.sys_fonts = None;
            self.font_filter.clear();
        }
        if theme_changed {
            self.apply_theme(ctx);
        }
        if fonts_changed {
            self.apply_fonts(ctx);
        }
        if theme_changed || fonts_changed || cfg_changed {
            self.cfg.save();
        }
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let mut open = true;
        egui::Window::new("Keyboard Shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([540.0, 600.0])
            .anchor(egui::Align2::CENTER_TOP, [0.0, 56.0])
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(RichText::new("Shortcuts are shown for this computer's keyboard.").small().weak());
                ui.add_space(4.0);
                // One grid for all sections so the key column lines up throughout.
                egui::Grid::new("cheatsheet").num_columns(2).spacing([28.0, 5.0]).show(ui, |ui| {
                    for (i, (section, rows)) in shortcut_sections(ctx).into_iter().enumerate() {
                        if i > 0 {
                            ui.end_row(); // blank spacer row
                        }
                        ui.label(RichText::new(section).strong().underline());
                        ui.end_row();
                        for (keys, what) in rows {
                            ui.label(RichText::new(keys).monospace());
                            ui.label(what);
                            ui.end_row();
                        }
                    }
                });
            });
        if !open {
            self.show_shortcuts = false;
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        egui::Window::new("About mdview")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("mdview").size(22.0).strong());
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label(RichText::new("Lightweight Markdown reader & editor").weak());
                ui.add_space(8.0);
                let renderer = if std::env::var("MDVIEW_RENDERER").is_ok_and(|v| matches!(v.as_str(), "glow" | "gl" | "opengl")) {
                    "OpenGL (glow)"
                } else {
                    "wgpu (Metal / DirectX 12 / Vulkan)"
                };
                egui::Grid::new("about-grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                    ui.label(RichText::new("Renderer").weak());
                    ui.label(renderer);
                    ui.end_row();
                    if let Some(p) = crate::config::config_path() {
                        ui.label(RichText::new("Settings").weak());
                        ui.label(RichText::new(p.display().to_string()).small());
                        ui.end_row();
                    }
                    if let Some(p) = crate::config::crash_log_path() {
                        ui.label(RichText::new("Crash log").weak());
                        let txt = if p.exists() { p.display().to_string() } else { "none (no crashes recorded)".into() };
                        ui.label(RichText::new(txt).small());
                        ui.end_row();
                    }
                });
            });
        if !open {
            self.show_about = false;
        }
    }

    fn conflict_modal(&mut self, ctx: &egui::Context) {
        let Some(g) = self.conflict else { return };
        let Some(idx) = self.index_of(g) else {
            self.conflict = None;
            return;
        };
        let name = self.docs[idx].title();
        let mut choice: Option<u8> = None; // 0 overwrite, 1 reload, 2 cancel
        let resp = egui::Modal::new(Id::unique("conflict-modal")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(format!("\"{name}\" changed on disk")).strong());
            ui.label("Another program modified this file after you opened it. Saving now would overwrite those changes.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Overwrite").clicked() {
                    choice = Some(0);
                }
                if ui.button("Reload (discard my edits)").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(2);
                }
            });
        });
        if resp.should_close() && choice.is_none() {
            choice = Some(2);
        }
        match choice {
            Some(0) => {
                self.conflict = None;
                self.save_impl(idx, false, true);
            }
            Some(1) => {
                self.conflict = None;
                let doc = &mut self.docs[idx];
                if let Some(path) = doc.path.clone() {
                    match load_doc(&path) {
                        Ok((kind, text, crlf, mt)) => {
                            doc.kind = kind;
                            doc.saved_hash = hash_str(&text);
                            doc.history = History::new(&text);
                            doc.text = text;
                            doc.crlf = crlf;
                            doc.mtime = mt;
                            doc.dirty = false;
                            doc.links_stale = true;
                            doc.version += 1;
                            self.hooks_for = 0;
                        }
                        Err(e) => self.notify(format!("Reload failed: {e}")),
                    }
                }
            }
            Some(_) => self.conflict = None,
            None => {}
        }
    }

    fn unsaved_modal(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else { return };
        let (heading, detail, save_label) = match &action {
            Action::CloseTab(g) => {
                let Some(i) = self.index_of(*g) else {
                    self.pending = None;
                    return;
                };
                (
                    format!("Save changes to \"{}\"?", self.docs[i].title()),
                    "Your changes will be lost if you don't save them.".to_string(),
                    "Save",
                )
            }
            _ => {
                let dirty: Vec<String> = self.docs.iter().filter(|d| d.dirty).map(Doc::title).collect();
                let heading = if dirty.len() == 1 {
                    format!("Save changes to \"{}\"?", dirty[0])
                } else {
                    format!("{} files have unsaved changes", dirty.len())
                };
                let detail = if dirty.len() == 1 {
                    "Your changes will be lost if you don't save them.".to_string()
                } else {
                    format!("{}\n\nYour changes will be lost if you don't save them.", dirty.join(", "))
                };
                (heading, detail, if dirty.len() == 1 { "Save" } else { "Save All" })
            }
        };

        let mut choice: Option<u8> = None; // 0 save, 1 discard, 2 cancel
        let resp = egui::Modal::new(Id::unique("unsaved-modal")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(RichText::new(heading).strong());
            ui.label(detail);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(save_label).clicked() {
                    choice = Some(0);
                }
                if ui.button("Don't Save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(2);
                }
            });
        });
        if resp.should_close() && choice.is_none() {
            choice = Some(2);
        }
        match choice {
            Some(0) => {
                let saved = match &action {
                    Action::CloseTab(g) => self.index_of(*g).is_some_and(|i| self.save(i, false)),
                    _ => self.save_all(),
                };
                if saved {
                    self.pending = None;
                    self.perform(ctx, action);
                }
            }
            Some(1) => {
                self.pending = None;
                self.perform(ctx, action);
            }
            Some(_) => self.pending = None,
            None => {}
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some((msg, t)) = &self.toast {
                let left = TOAST_TIME.saturating_sub(t.elapsed());
                if left.is_zero() {
                    self.toast = None;
                } else {
                    ui.label(RichText::new(msg.as_str()).small());
                    ui.ctx().request_repaint_after(left);
                }
            } else if let Some(p) = self.doc().and_then(|d| d.path.as_ref()) {
                ui.add(egui::Label::new(RichText::new(p.display().to_string()).small().weak()).truncate());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(doc) = self.doc() {
                    let m = match (doc.kind, doc.mode) {
                        (DocKind::Image, _) => "IMAGE",
                        (_, Mode::View) => "VIEW",
                        (_, Mode::Edit) => "EDIT",
                    };
                    ui.label(RichText::new(m).small().strong());
                    ui.label(RichText::new(format!("{:.0}px", self.cfg.font_size)).small().weak());
                }
            });
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match self.doc() {
            Some(d) => format!("{}{} — mdview", if d.dirty { "● " } else { "" }, d.title()),
            None => match &self.root {
                Some(r) => format!("{} — mdview", r.name),
                None => "mdview".into(),
            },
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Window close: ask about unsaved changes.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.any_dirty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.pending = Some(Action::Quit);
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true)))) {
            self.check_external_changes(&ctx);
        }

        // Don't let shortcuts act behind a modal dialog.
        if self.pending.is_none() {
            self.handle_shortcuts(&ctx);
        }

        egui::Panel::top("menu-bar").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status-bar").show(ui, |ui| self.status_bar(ui));
        if self.cfg.sidebar_visible {
            let resp = egui::Panel::left("sidebar")
                .default_size(self.cfg.sidebar_width)
                .size_range(140.0..=600.0)
                .show(ui, |ui| self.sidebar(ui));
            self.cfg.sidebar_width = resp.response.rect.width();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(&ctx.global_style()).inner_margin(0))
            .show(ui, |ui| {
                if self.docs.is_empty() {
                    self.welcome(ui);
                    return;
                }
                egui::Panel::top("tab-bar")
                    .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(4, 3)))
                    .show(ui, |ui| self.tab_bar(ui));
                if self.find.open && self.doc().is_some_and(|d| d.kind != DocKind::Image) {
                    self.update_find();
                    egui::Panel::top("find-bar")
                        .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(0, 4)))
                        .show(ui, |ui| self.find_bar(ui));
                } else if self.find.md_key != 0 || self.find.query_key != 0 {
                    // Find was just closed: clear highlights.
                    self.update_find();
                    self.find.md_key = 0;
                    self.find.query_key = 0;
                }
                self.document(ui);
            });

        self.settings_window(&ctx);
        self.shortcuts_window(&ctx);
        self.about_window(&ctx);
        self.unsaved_modal(&ctx);
        self.conflict_modal(&ctx);
        self.update_title(&ctx);

        // Security: links in documents may only open web pages or mail. Anything
        // else (file://, smb://, custom app schemes…) could launch programs via
        // the OS, so drop it. Local .md links are handled in-app via link hooks.
        let mut blocked = Vec::new();
        ctx.output_mut(|o| {
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(u) if !util::is_safe_external_url(&u.url) => {
                    blocked.push(u.url.clone());
                    false
                }
                _ => true,
            })
        });
        if let Some(url) = blocked.first() {
            self.notify(format!("Blocked link (only http, https and mailto open): {url}"));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cfg.save();
    }
}

// ------------------------------------------------------------------ helpers

/// The raw-text view used for edit mode (`editable = Some(())`) and for
/// read-only plain files. Highlights find matches and scrolls to the active
/// one. Returns true if the text was changed.
#[allow(clippy::too_many_arguments)]
fn text_area(
    ui: &mut egui::Ui,
    buf: &mut dyn egui::TextBuffer,
    editable: Option<()>,
    generation: u64,
    find: &mut FindState,
    side_margin: f32,
    wrap: bool,
    focus: bool,
    set_cursor: Option<usize>,
) -> bool {
    let ctx = ui.ctx().clone();
    let editor_id = Id::unique(("editor", generation));

    // Decide where the cursor/selection should go this frame.
    let mut scroll_to_char: Option<usize> = None;
    let mut new_range: Option<egui::text::CCursorRange> = None;
    if let Some(c) = set_cursor {
        new_range = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(c)));
        scroll_to_char = Some(c);
    }
    let highlight = find.open && !find.matches.is_empty();
    if highlight
        && find.scroll_frames > 0
        && let Some(r) = find.active.and_then(|a| find.matches.get(a))
    {
        find.scroll_frames -= 1;
        if find.scroll_frames > 0 {
            ctx.request_repaint();
        }
        let text = buf.as_str();
        let (a, b) = (util::char_index(text, r.start), util::char_index(text, r.end));
        new_range = Some(egui::text::CCursorRange::two(egui::text::CCursor::new(a), egui::text::CCursor::new(b)));
        scroll_to_char = Some(a);
    }
    if let Some(range) = new_range {
        let mut state = egui::text_edit::TextEditState::load(&ctx, editor_id).unwrap_or_default();
        state.cursor.set_char_range(Some(range));
        state.store(&ctx, editor_id);
    }

    // Custom layouter: find highlighting and/or no-wrap. Default egui layout otherwise.
    let font = TextStyle::Monospace.resolve(ui.style());
    let visuals = ui.visuals();
    let color = visuals.text_color();
    let (match_bg, active_bg) = if visuals.dark_mode {
        (egui::Color32::from_rgba_unmultiplied(200, 160, 40, 70), egui::Color32::from_rgba_unmultiplied(230, 140, 20, 170))
    } else {
        (egui::Color32::from_rgba_unmultiplied(255, 220, 80, 120), egui::Color32::from_rgba_unmultiplied(255, 150, 30, 200))
    };
    let matches = &find.matches;
    let active = find.active;
    let mut layouter = |ui: &egui::Ui, b: &dyn egui::TextBuffer, wrap_width: f32| {
        let w = if wrap { wrap_width } else { f32::INFINITY };
        let job = find::highlight_job(b.as_str(), matches, active, font.clone(), color, match_bg, active_bg, w);
        ui.ctx().fonts_mut(|f| f.layout_job(job))
    };

    let avail_h = ui.available_height();
    let mut changed = false;
    // Without wrapping, long lines scroll sideways.
    let scroll = if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
    scroll
        .auto_shrink([false, false])
        .id_salt(("text-scroll", generation, editable.is_some()))
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(side_margin.min(120.0) as i8, 12))
                .show(ui, |ui| {
                    let mut te = egui::TextEdit::multiline(buf)
                        .id(editor_id)
                        .font(TextStyle::Monospace)
                        .frame(egui::Frame::NONE)
                        .lock_focus(true)
                        .desired_width(f32::INFINITY)
                        .min_size(egui::vec2(0.0, avail_h - 24.0));
                    if highlight || !wrap {
                        te = te.layouter(&mut layouter);
                    }
                    let output = te.show(ui);
                    if focus && editable.is_some() {
                        output.response.request_focus();
                    }
                    changed = output.response.changed();
                    if let Some(c) = scroll_to_char {
                        let rect = output
                            .galley
                            .pos_from_cursor(egui::text::CCursor::new(c))
                            .translate(output.galley_pos.to_vec2())
                            .expand(4.0);
                        ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    }
                });
        });
    changed
}

/// Rows from `shortcut_sections` shown on the welcome screen.
const WELCOME_ESSENTIALS: &[&str] = &[
    "Toggle view / edit mode",
    "Toggle sidebar",
    "Find in document",
    "Save",
    "Open file",
    "Open folder",
    "Next tab",
    "Keyboard shortcuts (this list, in full)",
];

/// Every keyboard shortcut, grouped, formatted for the current OS (⌘ on macOS,
/// Ctrl elsewhere). Used by Help → Keyboard Shortcuts and the welcome screen,
/// so keep it in sync with `App::handle_shortcuts`.
fn shortcut_sections(ctx: &egui::Context) -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let k = |m: Modifiers, key: Key| ctx.format_shortcut(&KeyboardShortcut::new(m, key));
    let cmd = Modifiers::COMMAND;
    let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
    let none = Modifiers::NONE;
    let or = |a: String, b: String| format!("{a}  /  {b}");
    vec![
        ("Files", vec![
            (k(cmd, Key::N), "New file"),
            (k(cmd, Key::O), "Open file"),
            (k(cmd_shift, Key::O), "Open folder"),
            (k(cmd, Key::S), "Save"),
            (k(cmd_shift, Key::S), "Save as"),
            (k(cmd, Key::W), "Close tab"),
            (k(cmd, Key::Q), "Quit"),
        ]),
        ("Tabs", vec![
            (or(k(Modifiers::CTRL, Key::Tab), k(cmd_alt, Key::ArrowRight)), "Next tab"),
            (or(k(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab), k(cmd_alt, Key::ArrowLeft)), "Previous tab"),
            (format!("{} … {}", k(cmd, Key::Num1), k(cmd, Key::Num8)), "Go to tab 1–8"),
            (k(cmd, Key::Num9), "Go to last tab"),
            ("Middle-click tab".into(), "Close that tab"),
        ]),
        ("View", vec![
            (k(cmd, Key::E), "Toggle view / edit mode"),
            (k(cmd, Key::B), "Toggle sidebar"),
            (k(Modifiers::ALT, Key::Z), "Toggle word wrap"),
            (k(cmd, Key::Equals), "Bigger text"),
            (k(cmd, Key::Minus), "Smaller text"),
            (k(cmd, Key::Num0), "Reset text size"),
            (k(cmd, Key::Comma), "Settings (font, theme, width)"),
            (or(k(cmd, Key::Slash), k(none, Key::F1)), "Keyboard shortcuts (this list, in full)"),
        ]),
        ("Editing (edit mode)", vec![
            (k(cmd, Key::Z), "Undo"),
            (or(k(cmd_shift, Key::Z), k(cmd, Key::Y)), "Redo"),
            (k(cmd, Key::A), "Select all"),
            (or(k(cmd, Key::C), k(cmd, Key::X)), "Copy / cut"),
            (k(cmd, Key::V), "Paste"),
            (k(none, Key::Tab), "Insert tab"),
        ]),
        ("Find", vec![
            (k(cmd, Key::F), "Find in document"),
            (or(k(none, Key::Enter), k(cmd, Key::G)), "Next match"),
            (or(k(Modifiers::SHIFT, Key::Enter), k(cmd_shift, Key::G)), "Previous match"),
            (or(k(none, Key::F3), k(Modifiers::SHIFT, Key::F3)), "Next / previous match"),
            (k(none, Key::Escape), "Close find bar"),
        ]),
        ("Reading (view mode)", vec![
            (or(k(none, Key::ArrowUp), k(none, Key::ArrowDown)), "Scroll a line"),
            (or(k(none, Key::PageUp), k(none, Key::PageDown)), "Scroll a page"),
            (or(k(none, Key::Home), k(none, Key::End)), "Top / bottom of document"),
        ]),
    ]
}

fn sc_text(ctx: &egui::Context, key: Key, shift: bool) -> String {
    let m = if shift { Modifiers::COMMAND | Modifiers::SHIFT } else { Modifiers::COMMAND };
    ctx.format_shortcut(&KeyboardShortcut::new(m, key))
}

fn apply_doc_text_style(style: &mut egui::Style, size: f32) {
    use egui::FontId;
    let ts = &mut style.text_styles;
    ts.insert(TextStyle::Body, FontId::proportional(size));
    ts.insert(TextStyle::Monospace, FontId::monospace((size * 0.9).round()));
    ts.insert(TextStyle::Heading, FontId::proportional((size * 1.6).round()));
    ts.insert(TextStyle::Small, FontId::proportional((size * 0.75).round()));
    ts.insert(TextStyle::Button, FontId::proportional(size));
}

fn tree_ui(
    ui: &mut egui::Ui,
    node: &mut Node,
    depth: usize,
    current: Option<&Path>,
    clicked: &mut Option<PathBuf>,
    show_hidden: bool,
) {
    let indent = 4.0 + depth as f32 * 14.0;
    if node.is_dir {
        let arrow = if node.expanded { "▾" } else { "▸" };
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(indent);
                ui.add(egui::Button::selectable(false, format!("{arrow} {}", node.name)).frame_when_inactive(false))
            })
            .inner;
        if resp.clicked() {
            node.expanded = !node.expanded;
            if node.expanded && node.children.is_none() {
                node.load(show_hidden);
            }
        }
        if node.expanded
            && let Some(children) = &mut node.children
        {
            for c in children.iter_mut() {
                tree_ui(ui, c, depth + 1, current, clicked, show_hidden);
            }
        }
    } else {
        let selected = current == Some(node.path.as_path());
        let md = util::is_markdown(&node.path);
        let text = if md || selected { RichText::new(&node.name) } else { RichText::new(&node.name).weak() };
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(indent + 12.0);
                ui.add(egui::Button::selectable(selected, text).frame_when_inactive(false))
            })
            .inner;
        if resp.clicked() {
            *clicked = Some(node.path.clone());
        }
    }
}

fn font_combo(
    ui: &mut egui::Ui,
    id: &str,
    choice: &mut Option<FontChoice>,
    list: Option<&[FontChoice]>,
    filter: &mut String,
) -> bool {
    let mut changed = false;
    let current = choice.as_ref().map(|c| c.family.clone()).unwrap_or_else(|| "Default".into());
    egui::ComboBox::from_id_salt(id).selected_text(current).width(220.0).height(320.0).show_ui(ui, |ui| {
        ui.add(egui::TextEdit::singleline(filter).hint_text("Filter…"));
        if ui.selectable_label(choice.is_none(), "Default").clicked() {
            *choice = None;
            changed = true;
        }
        match list {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Scanning system fonts…");
                });
            }
            Some(list) => {
                let f = filter.to_lowercase();
                for c in list.iter().filter(|c| f.is_empty() || c.family.to_lowercase().contains(&f)) {
                    let sel = choice.as_ref().is_some_and(|x| x.family == c.family);
                    if ui.selectable_label(sel, &c.family).clicked() {
                        *choice = Some(c.clone());
                        changed = true;
                    }
                }
            }
        }
    });
    changed
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn load_doc(path: &Path) -> Result<(DocKind, String, bool, Option<SystemTime>), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.is_dir() {
        return Err("is a directory".into());
    }
    let mt = meta.modified().ok();
    if util::is_image(path) {
        return Ok((DocKind::Image, String::new(), false, mt));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("file is too large ({} MB)", meta.len() / 1024 / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return Err("looks like a binary file".into());
    }
    let mut text = String::from_utf8(bytes).map_err(|_| "not valid UTF-8 text".to_string())?;
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    let crlf = text.contains("\r\n");
    if crlf {
        text = text.replace("\r\n", "\n");
    }
    let kind = if util::is_markdown(path) { DocKind::Markdown } else { DocKind::Plain };
    Ok((kind, text, crlf, mt))
}

fn collect_local_links(md: &str) -> Vec<String> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut out: Vec<String> = Parser::new_ext(md, Options::all())
        .filter_map(|ev| match ev {
            Event::Start(Tag::Link { dest_url, .. }) if util::is_local_link(&dest_url) => Some(dest_url.to_string()),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `file://` URI prefix for a directory, ending in `/`, suitable for
/// resolving relative image paths.
fn dir_uri(dir: &Path) -> String {
    let mut s = file_uri(dir);
    if !s.ends_with('/') {
        s.push('/');
    }
    s
}

fn file_uri(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        let s = s.replace('\\', "/");
        if let Some(unc) = s.strip_prefix("//") {
            format!("file://{unc}")
        } else {
            format!("file:///{s}")
        }
    } else {
        format!("file://{s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_essentials_exist_in_cheat_sheet() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |_| {}); // fonts must exist to format shortcuts
        let all: Vec<&str> = shortcut_sections(&ctx).into_iter().flat_map(|(_, rows)| rows).map(|(_, w)| w).collect();
        for e in WELCOME_ESSENTIALS {
            assert!(all.contains(e), "welcome shortcut {e:?} missing from cheat sheet");
        }
    }
}
