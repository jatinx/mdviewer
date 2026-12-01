# CLAUDE.md: working on mdview

**mdview** is a lightweight, cross-platform (macOS / Windows / Linux) Markdown reader and editor
written in pure Rust with egui. It opens in a rendered **view** mode, and Cmd+E switches to a raw-text
**edit** mode. It has a VS Code-like file sidebar, tabs, find, themes and font choice.
The original request is in [ASK.md](ASK.md); user-facing docs are in [README.md](README.md).

The app is called **mdview** everywhere (binary, `.app`, window title, terminal command). It was first
named "mdviewer", which is why the project folder still has that name. `config.rs` reads the old
`mdviewer` config dir once if the new one doesn't exist.

## Working with the user
- **Ask before installing anything** (Homebrew packages, cargo tools, system libraries, pip modules).
  Cargo downloading crates for the build is fine.
- The user cares a lot about **low CPU/GPU/RAM use**. Measure before and after anything that could
  affect it (see "Measuring" below) and report numbers, not guesses.
- The user runs the installed app daily from `/Applications` and the `mdview` terminal command, with a
  custom font (JetBrains Mono, Menlo for code) at 21px. Don't touch their config
  (`~/Library/Application Support/mdview/config.json`) except to undo something you broke.

## Build, run, install
```sh
make run ARGS=samples/sample.md   # release build from source; ARGS can be files and/or a folder
make test                         # unit tests (cargo test --release)
make lint                         # clippy --all-targets -D warnings (must stay clean)
make install                      # macOS: build + bundle + /Applications/mdview.app + `mdview` command
                                  # Linux: ~/.local/lib/mdview, ~/.local/bin/mdview, .desktop entry, icon
make uninstall                    # remove what install added (settings kept)
make bundle                       # macOS: just target/release/bundle/mdview.app (ad-hoc signed)
make icons                        # macOS: regenerate assets/ icons from assets/icon.svg
```
- Windows: `cargo build --release` gives `target\release\mdview.exe` (no console window).
  There's no installer and no make target.
- `make install` picks the first writable dir among /opt/homebrew/bin, /usr/local/bin and ~/.local/bin
  for the launcher (macOS), and rewrites the launcher's `BIN=` line to the installed binary.
  Override with `APPDIR=… BINDIR=…`.
- `scripts/mdview` (the launcher) starts the app detached (`nohup … &`) so the terminal is freed, but
  runs `--help`/`--version` in the foreground. Each call is a new window/process; there's no
  single-instance handoff. Finder "Open With" isn't supported (winit doesn't deliver macOS
  open-document events as argv), so Info.plist declares no document types.
- CLI: `mdview [--help|--version] [--] [PATH]...`. Files open as tabs, a folder opens in the sidebar,
  and a non-existent file path opens an empty tab bound to that path (created on first save).
- `MDVIEW_RENDERER=glow` forces OpenGL instead of wgpu (for GPUs/VMs without Metal/DX12/Vulkan).

### Platform prerequisites
- **macOS**: Xcode Command Line Tools only (also provides `swift`, `sips`, `iconutil`, `qlmanage`).
- **Windows**: MSVC toolchain (`rustup default stable-msvc`).
- **Linux build**: only Rust + a C toolchain/linker (`build-essential`). **No `-dev` packages:**
  `wayland-sys` and `yeslogic-fontconfig-sys` are built with their `dlopen` features (pulled in by eframe/
  fontique), so their build scripts skip `pkg-config`. winit dlopens X11/xkbcommon too. Re-check with
  `cargo tree --target x86_64-unknown-linux-gnu -e features -i wayland-sys` if dependencies change.
- **Linux runtime**: Wayland or X11, xkbcommon, fontconfig, Vulkan/GL driver, and an XDG desktop portal for
  rfd's file dialogs (all present on normal desktops).
- **Windows runtime quirk**: the release exe uses the GUI subsystem, so `--help`/`--version` output isn't
  visible in a console (would need `AttachConsole(ATTACH_PARENT_PROCESS)`). Terminals don't wait for GUI
  apps, so `mdview .` returns immediately without a launcher script.
- **Backend choice (wgpu)**: all of Vulkan, DX12, Metal and GL are compiled in. wgpu registers them in
  that order and stable-sorts adapters by device type for the power preference (egui default:
  HighPerformance), so Windows with NVIDIA/AMD picks **Vulkan on the discrete GPU**, falling back to DX12
  then GL. Overrides: `WGPU_BACKEND`, `WGPU_POWER_PREF`, `MDVIEW_RENDERER=glow`.
- Settings dir: macOS `~/Library/Application Support/mdview/`, Linux `~/.config/mdview/`, Windows
  `%APPDATA%\mdview\config\` (`directories::ProjectDirs::from("", "", "mdview")`).
- MSRV: Rust 1.95 (set by egui/eframe 0.37; `rust-version` in Cargo.toml). Developed on 1.99.

## Decisions made with the user (don't silently reverse these)
- **Stack**: pure Rust + egui/eframe 0.37 (chosen over Tauri for resource use).
- **Renderer**: wgpu by default (Metal on macOS, DX12/Vulkan elsewhere), with glow (OpenGL) compiled in
  as a fallback. glow was the original choice, but measuring showed wgpu/Metal uses ~30% less memory on
  macOS: window framebuffers halve, because OpenGL on Apple Silicon is a layer over Metal
  (`AppleMetalOpenGLRenderer` + `GLEngine` get loaded on top of the Metal driver).
- **Edit mode** swaps the rendered view for a raw text editor (no split view).
- **Markdown features**: GFM tables, task lists, strikethrough, footnotes, alerts, local images, syntax
  highlighting (syntect). Mermaid and math were deliberately left out (heavy).
- **Undo/redo** is deliberately primitive (snapshot based).
- **Fit to window width** and **word wrap** default to on; both can be toggled (View menu / Settings / Alt+Z).
- The **welcome screen** shows recent files/folders; tabs are intentionally *not* restored on restart.

## Code map
| File | What |
|---|---|
| `src/main.rs` | CLI parsing, crash logger (panic hook), window options + icon, renderer choice |
| `src/app.rs` | All UI and app logic: menus (File/Edit/View/Help), tab bar, find bar, sidebar, welcome screen, view/edit rendering, Settings, Keyboard Shortcuts + About windows, modals (unsaved changes, changed-on-disk conflict), shortcuts, link-scheme filter |
| `src/find.rs` | Find state, plain-text matcher (case-insensitive incl. Unicode), highlight `LayoutJob` for the editor |
| `src/config.rs` | JSON settings + recent list in the OS config dir (`directories` crate); corrupt files are moved to `config.json.bad`; `crash_log_path()` |
| `src/fonts.rs` | Applies chosen fonts (inserted *in front of* egui's bundled fallbacks); background system-font scan (only while Settings is open) |
| `src/tree.rs` | Lazily loaded sidebar file tree (dirs read on expand) |
| `src/history.rs` | Undo/redo: edits within 700 ms grouped, full-text snapshots, capped at 300 steps / 32 MB |
| `src/util.rs` | `atomic_write`, URL allowlist, link resolution, extension checks, Windows path cleanup |
| `vendor/egui_commonmark/` | Patched egui_commonmark 0.26.0 (see below) |
| `assets/` | `icon.svg` (source), `mdview.icns` (macOS bundle), `icon-256.png` (embedded window icon) |
| `scripts/` | `bundle-macos.sh`, `mdview` launcher, `mdview.desktop`, `make-icons.sh` + `.py` |
| `scripts/dev/window-screenshot.sh` | Screenshot **only** the mdview window (see "Verifying UI changes") |
| `samples/` | Test documents: `sample.md` (every renderer feature), `wide-table.md` (table wrapping), `other.md` (link target) |

### How a frame works (`App::ui`)
1. Window-close request → if any tab is dirty, cancel the close and show the unsaved modal.
2. Window regained focus → reload clean tabs whose file changed on disk.
3. `handle_shortcuts` consumes key events *before* any widget sees them (skipped while a modal is open).
4. Panels: menu bar, status bar, sidebar, then the central panel (tab bar, find bar, document).
5. Floating windows/modals: Settings, Keyboard Shortcuts, About, unsaved-changes, conflict.
6. Window title update, then the **link-scheme filter** strips any `OpenUrl` that isn't http/https/mailto.

egui is in reactive mode: nothing runs between input events. Anything that needs a later frame must call
`request_repaint_after` (toasts, undo-group close, scroll-to-match retry).

## Behaviour details worth knowing
- **Tabs**: `App.docs: Vec<Doc>` + `active`. Each `Doc` owns its mode, text, undo history, dirty state,
  `version` (bumped on every text change) and a unique `generation` that salts widget ids (scroll,
  cursor, egui_commonmark viewer cache). Actions refer to tabs by `generation`, never by index. Opening
  an already-open file activates its tab. Link hooks in the shared `CommonMarkCache` are re-registered
  when the active tab changes (`hooks_for`).
- **Saving** goes through `util::atomic_write`: temp file in the same dir, `fsync`, original permissions
  copied, rename over the target (symlinks followed). It falls back to an in-place write if the dir isn't
  writable. Before saving, `save_impl` compares the file's mtime with the one recorded at load/save. If
  another program changed it, the **conflict modal** offers Overwrite / Reload / Cancel.
- **Links**: relative/absolute local links are collected with pulldown-cmark and registered as
  egui_commonmark *link hooks*, so they open in a tab. External links go through egui's `OpenUrl`, and
  `App::ui` drops anything except `http(s)://` and `mailto:` (a `file://…/Some.app` link could otherwise
  launch a program). Remote images are never fetched (egui_extras `http` feature is off).
- **Find**: in rendered view it drives egui_commonmark's search (`search_query_mut`,
  `search_options_mut`, `update_search_matches`, `go_to_match`, `search_ranges`, `active_match`). In edit
  mode and for plain files it uses `find.rs`, highlighting via a TextEdit `layouter`. The editor may change
  the text *after* matches were computed in the same frame, so `highlight_job` skips ranges that don't land
  on char boundaries (a regression test covers this; it used to panic on multi-byte input).
  Scroll-to-match retries for 2 frames.
- **Fit to width / word wrap** (`Config.fit_width`, `Config.word_wrap`). With fit off, `reading_width` gives
  a centred column (centred by narrowing the viewer's rect, because egui `Margin` is `i8`, max 127 px).
  Word wrap affects table cells (vendored patch) and editor/plain-file lines (no-wrap = layouter with
  infinite wrap width + `ScrollArea::both`). Alt+Z on macOS also emits an "Ω" text event, which is dropped
  in the frame where the shortcut fires.
- Files open in **view** mode. Non-markdown text files show as read-only monospace text, and images
  (png/jpg/gif/webp/bmp) are displayed. Binary, non-UTF-8 or >50 MB files are refused.
- CRLF files are edited as LF and written back as CRLF. A UTF-8 BOM is stripped.
- Text size applies to the document area only (UI chrome stays at egui's size). Fonts apply app-wide.
- egui_commonmark lays content out at `max(max_image_width, available_width)`, so `max_image_width` must
  never exceed the column's inner width or text overflows the right edge.
- **Crash log**: release builds use `panic = "abort"`, so `main.rs` installs a panic hook that appends
  message + backtrace to `crash.log` next to `config.json` (path shown in Help → About and Settings).
- **Shortcuts**: `handle_shortcuts` is the source of truth. `shortcut_sections` (Help → Keyboard
  Shortcuts, Cmd+/ or F1) and the welcome screen must match it. A test checks the welcome subset exists in
  the cheat sheet. Order matters: egui shortcut matching ignores extra Shift/Alt, so consume Cmd+Shift+X
  before Cmd+X.

## Vendored egui_commonmark
`[patch.crates-io]` in Cargo.toml points `egui_commonmark` at `vendor/egui_commonmark` (0.26.0 + a small
patch; grep `[mdview patch]`). It adds `CommonMarkViewer::wrap_table_cells(bool)`. When it's on:
- each column is capped at an equal share of the width (`Grid::max_col_width`) with a real grid gap;
- each cell is laid out like a paragraph (bottom-aligned wrapping row, `item_spacing.x = 0`, row height
  = one body line) in an explicit rect at the grid cursor. That keeps cells top-aligned; egui's Grid would
  otherwise vertically centre a cell by its requested size, so wrapped text started mid-row and overlapped;
- the `"  "` spacer label upstream emits at `TagEnd::TableCell` is skipped (it lands at the start of the
  next cell and indents only that cell's first line).
To upgrade: copy the new version into `vendor/`, re-apply those three changes, or drop the patch if
upstream gains table wrapping. The vendored crate keeps its MIT/Apache-2.0 license files.

## Gotchas in egui 0.37 (APIs changed a lot from older egui)
- egui only bundles its emoji/icon fonts with the `monochrome_emoji_fonts` feature (enabled in
  Cargo.toml). Without it, icons such as the code-block copy button (🗐) render as □.
  `fonts::tests::code_block_icons_have_glyphs` guards this.
- `eframe::App` uses `fn ui(&mut self, ui: &mut Ui, frame)`, not `update(ctx, …)`.
- Panels: `egui::Panel::left/top/bottom(..).show(ui, ..)`. `SidePanel`/`TopBottomPanel` are gone.
- `Id::new` is deprecated; use `Id::unique`. `NativeOptions` has no `vsync` field.
- `ctx.format_shortcut` (and font queries) panic before the first frame. In tests, run
  `ctx.run_ui(Default::default(), |_| {})` first.
- egui's Grid vertically centres cells by their *requested* size (see the vendored patch).

## Verifying UI changes
There's no UI test harness, and scripted keyboard/mouse input isn't available (no accessibility
permission). What works:
- **Screenshots of just the app window**: launch `./target/release/mdview <file> &`, wait ~3 s, then
  `scripts/dev/window-screenshot.sh /path/in/scratchpad.png`, and Read the PNG. Never use plain
  `screencapture` (it captures the user's whole screen, including private windows).
- **Temporary test hooks**: an env var read in `App::new` that sets state (e.g. opens a window, switches
  a tab to edit mode), marked `// TEMP` and removed before finishing (`grep -rn TEMP src` must be empty).
  **Never let a hook change `cfg`**: the app saves its config on exit, so the change persists into the
  user's real settings. This happened once with `word_wrap`.
- Opening files adds them to the user's Recent list. Remove scratch paths from `recent` afterwards.
- Logic belongs in unit tests where possible (`make test`; 15 tests today: undo, find, atomic save,
  links/URL allowlist, CLI parsing, icon decoding, glyph coverage, cheat-sheet consistency).

## Measuring (macOS)
```sh
P=$(pgrep -f "target/release/mdview" | head -1)
vmmap --summary $P | grep -E "Physical footprint|IOSurface "   # memory; IOSurface = window framebuffers
top -l 4 -s 2 -pid $P -stats cpu                             # idle CPU (ignore top's first sample)
vmmap $P | grep -oE "AGXMetal[A-Za-z0-9]*|AppleMetalOpenGLRenderer|GLEngine" | sort -u  # renderer in use
```
Reference numbers (release, retina, default 1100×760 window, `samples/sample.md`):
- View mode: **~77–89 MB** footprint, **0.0% idle CPU**. Edit mode: ~100 MB, ~0.5% CPU from the blinking
  caret. glow/OpenGL: ~123–140 MB.
- Framebuffer memory scales with window size (a near-full-screen window on glow had 106 MB of IOSurface).
  The app's own heap is ~30 MB.
- Threads: only the main thread is ours (plus a short-lived `font-scan` thread while Settings is open).
  The rest are AppKit's NSEventThread and the GCD worker pool, parked.
- For comparison, VS Code on the same machine: ~3.1 GB across 20 processes. Its framebuffers live in a
  separate GPU process; mdview is one process, so everything is attributed to it.

## Release checklist
1. Bump `version` in Cargo.toml (shown in Help → About, the welcome screen and `--version`).
2. `make lint && make test`.
3. Smoke test: `make run ARGS=samples/sample.md`, plus window screenshots of anything UI-related.
4. `make install` (macOS) and check `mdview --version`, `mdview .`.
5. Windows/Linux: build on that OS (`cargo build --release` / `make install`). The Linux install target
   and Windows build haven't been run yet.

## Known gaps / ideas
- No scroll-position sync between view and edit mode.
- Find has no regex/whole-word UI (egui_commonmark's `SearchOptions` supports both in view mode) and no replace.
- Checkboxes in view mode are read-only (`show_mut` doesn't support `show_scrollable`).
- No accessibility tree (eframe's `accesskit` feature is off to save resources), so screen readers can't read the UI.
- Windows `.exe` has no embedded Explorer icon (the window/taskbar icon is set at runtime). It would need a
  `.ico` plus a resource compiler (e.g. `winresource` build-dependency).
- No autosave or crash recovery of unsaved edits (the crash log records the panic only).
- No license file for mdview itself: the owner hasn't chosen one.
