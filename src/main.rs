// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod config;
mod find;
mod fonts;
mod history;
mod tree;
mod util;

use std::path::PathBuf;
use std::sync::Arc;

const USAGE: &str = "\
mdview - lightweight Markdown reader & editor

Usage: mdview [OPTIONS] [PATH]...

  PATH            A Markdown/text file to open as a tab (created on first save if it
                  doesn't exist yet), or a folder to show in the sidebar.

Options:
  -h, --help      Print this help
  -V, --version   Print the version
  --              Treat everything after this as a path

Environment:
  MDVIEW_RENDERER=glow   Use OpenGL instead of the default wgpu renderer
";

fn main() -> eframe::Result {
    let initial = match parse_args(std::env::args_os().skip(1)) {
        Ok(paths) => paths,
        Err(code) => std::process::exit(code),
    };
    install_crash_logger();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("mdview")
        .with_app_id("mdview") // Wayland/X11 class, matches the .desktop file
        .with_inner_size([1100.0, 760.0])
        .with_min_inner_size([420.0, 300.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: renderer(),
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    eframe::run_native(
        "mdview",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, initial)))),
    )
}

/// Returns the paths to open, or an exit code (after printing help/version/error).
fn parse_args(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Vec<PathBuf>, i32> {
    let mut paths = Vec::new();
    let mut only_paths = false;
    for arg in args {
        if !only_paths && let Some(s) = arg.to_str() {
            match s {
                "-h" | "--help" => {
                    print!("{USAGE}");
                    return Err(0);
                }
                "-V" | "--version" => {
                    println!("mdview {}", env!("CARGO_PKG_VERSION"));
                    return Err(0);
                }
                "--" => {
                    only_paths = true;
                    continue;
                }
                // macOS passes -psn_… when launched from Finder on old systems.
                s if s.starts_with("-psn_") => continue,
                s if s.starts_with('-') && s.len() > 1 => {
                    eprintln!("mdview: unknown option '{s}'\n\n{USAGE}");
                    return Err(2);
                }
                _ => {}
            }
        }
        paths.push(PathBuf::from(arg));
    }
    Ok(paths)
}

/// Release builds use `panic = "abort"`, so a panic would otherwise vanish without a
/// trace when the app was started from the Dock/Finder. Append a report (message,
/// location, backtrace) to `crash.log` next to the config file, then let the default
/// hook print to stderr as usual.
fn install_crash_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = config::crash_log_path() {
            use std::io::Write;
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let report = format!(
                "--- mdview {} crashed (unix time {secs}) ---\n{info}\n{}\n\n",
                env!("CARGO_PKG_VERSION"),
                std::backtrace::Backtrace::force_capture()
            );
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = f.write_all(report.as_bytes());
            }
        }
        default_hook(info);
    }));
}

/// Window/taskbar icon (Windows, Linux; macOS uses the .icns in the app bundle).
fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

/// wgpu (Metal on macOS, DX12/Vulkan on Windows/Linux) is the default: on macOS it
/// measured ~30% less memory than OpenGL, mostly smaller window framebuffers.
/// Set `MDVIEW_RENDERER=glow` to fall back to OpenGL (e.g. old GPUs or VMs without
/// Vulkan/DX12 support).
fn renderer() -> eframe::Renderer {
    match std::env::var("MDVIEW_RENDERER").as_deref() {
        Ok("glow") | Ok("gl") | Ok("opengl") => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> impl Iterator<Item = std::ffi::OsString> {
        v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn parses_paths_and_flags() {
        assert_eq!(parse_args(args(&["a.md", "dir"])), Ok(vec![PathBuf::from("a.md"), PathBuf::from("dir")]));
        assert_eq!(parse_args(args(&["--version"])), Err(0));
        assert_eq!(parse_args(args(&["--bogus"])), Err(2));
        assert_eq!(parse_args(args(&["--", "-weird.md"])), Ok(vec![PathBuf::from("-weird.md")]));
        assert_eq!(parse_args(args(&["-"])), Ok(vec![PathBuf::from("-")]));
    }

    #[test]
    fn embedded_icon_decodes() {
        let icon = window_icon().expect("assets/icon-256.png must decode");
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
