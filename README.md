# mdview

A lightweight Markdown reader and editor for macOS, Windows and Linux.

- **Opens in reading mode.** Markdown is rendered (tables, task lists, code highlighting, images,
  footnotes, GitHub alerts). Press **Cmd+E** (Ctrl+E on Windows/Linux) to edit the raw text, and again to go back.
- **Folders, tabs and find.** Open a folder to browse it in the sidebar (**Cmd+B** toggles it), open
  files in tabs, and search with **Cmd+F**.
- **Fits your screen.** The text fills the window, long table cells wrap (toggle with **Alt+Z**), and
  font, text size and dark/light theme are in Settings (**Cmd+,**).
- **Light on resources.** A single ~13 MB native app: about 80–90 MB of memory and 0% CPU while
  you read (measured on macOS).
- **Safe saving.** Files are written atomically, you're warned if a file changed on disk before you
  save over it, and links in documents can only open web pages or email.

All shortcuts: **Help → Keyboard Shortcuts** (Cmd+/ or F1).

## Install

You need [Rust](https://rustup.rs) 1.95 or newer.

**macOS**
```sh
make install
```
This installs `/Applications/mdview.app` and an `mdview` terminal command. Run it again to update;
`make uninstall` removes both.

**Linux**
```sh
make install      # ~/.local/bin/mdview plus an applications-menu entry
```
You also need an XDG desktop portal for file dialogs and Vulkan or OpenGL drivers. On Debian/Ubuntu:
`sudo apt install libx11-dev libxkbcommon-dev libwayland-dev libfontconfig1-dev xdg-desktop-portal-gtk`.

**Windows**
```sh
cargo build --release
```
Then copy `target\release\mdview.exe` wherever you like.

## Use from the terminal
```sh
mdview .                 # open the current folder
mdview notes.md todo.md  # open files as tabs (a new file name opens an empty tab, created on save)
mdview --help
```

## Troubleshooting
- **Blank window or crash at start on an old GPU or VM:** run with `MDVIEW_RENDERER=glow` to use OpenGL.
- **Settings and crash log:** paths are shown in **Help → About**. If the settings file ever becomes
  unreadable, it's reset and the old copy is kept as `config.json.bad`.

## Development
See [CLAUDE.md](CLAUDE.md) for architecture, design decisions and how to test changes.
`make run`, `make test` and `make lint` cover the usual loop.
