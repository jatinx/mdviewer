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

mdview is built from source with [Rust](https://rustup.rs) **1.95 or newer** (`rustup update` to upgrade).
Status: developed and used daily on macOS. The Windows and Linux steps below follow from the
dependency tree but haven't been run on those systems yet.

### macOS
Prerequisite: Xcode Command Line Tools (`xcode-select --install`).
```sh
make install
```
Installs `/Applications/mdview.app` and an `mdview` terminal command. Run it again to update;
`make uninstall` removes both.

### Windows (10 or 11)
1. Install Rust with [rustup-init.exe](https://rustup.rs). When it says the MSVC build tools are missing,
   accept its offer to install **Visual Studio Build Tools** (the "Desktop development with C++" workload).
2. Get the source (e.g. `git clone`, or download the folder) and in PowerShell, inside it, run:
   ```powershell
   cargo build --release
   ```
3. The app is `target\release\mdview.exe`, a single file. Copy it to a folder of your choice (e.g.
   `%LOCALAPPDATA%\Programs\mdview\`). To use `mdview .` from a terminal, add that folder to your user
   `PATH`. For the Start menu, right-click the exe and choose *Pin to Start*.

There's no make target and no installer on Windows. To update, rebuild and copy the exe again.

### Linux
1. Install Rust (`curl https://sh.rustup.rs -sSf | sh`) and a C toolchain/linker:
   - Debian/Ubuntu: `sudo apt install build-essential`
   - Fedora: `sudo dnf install gcc`
   - Arch: `sudo pacman -S base-devel`

   No `-dev` library packages are needed: the system libraries mdview uses are loaded at runtime.
2. In the source folder:
   ```sh
   make install      # ~/.local/bin/mdview, an applications-menu entry and icon
   ```
   Make sure `~/.local/bin` is on your `PATH`. `make uninstall` removes everything it added.

At runtime mdview needs what any desktop already has: Wayland or X11, xkbcommon, fontconfig, a Vulkan or
OpenGL driver, and an **XDG desktop portal** for the Open/Save dialogs. On a minimal install that lacks them
(Debian/Ubuntu names):
`sudo apt install libxkbcommon-x11-0 libfontconfig1 libvulkan1 mesa-vulkan-drivers xdg-desktop-portal-gtk`.

## Use from the terminal
```sh
mdview .                 # open the current folder
mdview notes.md todo.md  # open files as tabs (a new file name opens an empty tab, created on save)
mdview --help
```
The terminal is free again immediately. On Windows, `--help`/`--version` print nothing, because the app is
a windowed program with no console.

## Settings, crash log, troubleshooting
| | Settings & crash log folder |
|---|---|
| macOS | `~/Library/Application Support/mdview/` |
| Linux | `~/.config/mdview/` |
| Windows | `%APPDATA%\mdview\config\` |

The exact paths are also in **Help → About**. If `config.json` ever becomes unreadable it's reset, and the
old copy is kept as `config.json.bad`. If mdview crashes, details are appended to `crash.log`.

- **Blank window or crash at start (old GPU, VM, remote desktop):** use OpenGL instead of the default
  renderer: `MDVIEW_RENDERER=glow mdview` (PowerShell: `$env:MDVIEW_RENDERER="glow"; .\mdview.exe`).
- **Pick a different graphics API or GPU:** `WGPU_BACKEND=dx12` (or `vulkan`) and `WGPU_POWER_PREF=low`
  (integrated GPU) are honoured.
- **Linux: Open/Save dialogs don't appear:** install an XDG desktop portal (see above).

## Development
See [CLAUDE.md](CLAUDE.md) for architecture, design decisions and how to test changes.
`make run`, `make test` and `make lint` cover the usual loop.
