use std::io::Write;
use std::path::{Path, PathBuf};

pub const MD_EXTS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn", "mdx"];
pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn ext_lower(path: &Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase())
}

pub fn is_markdown(path: &Path) -> bool {
    ext_lower(path).is_some_and(|e| MD_EXTS.contains(&e.as_str()))
}

pub fn is_image(path: &Path) -> bool {
    ext_lower(path).is_some_and(|e| IMAGE_EXTS.contains(&e.as_str()))
}

/// On Windows `canonicalize` returns `\\?\C:\...` paths; strip that prefix so
/// paths look normal and work in `file://` URIs.
pub fn clean_path(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest.to_string());
        }
    }
    p
}

pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Minimal percent-decoding for link targets like `my%20file.md`.
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(b: Option<&u8>) -> Option<u8> {
    match *b? {
        c @ b'0'..=b'9' => Some(c - b'0'),
        c @ b'a'..=b'f' => Some(c - b'a' + 10),
        c @ b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Is this a link we should try to resolve as a local file (relative or absolute path)?
pub fn is_local_link(dest: &str) -> bool {
    !(dest.is_empty()
        || dest.starts_with('#')
        || dest.contains("://")
        || dest.starts_with("mailto:")
        || dest.starts_with("data:")
        || dest.starts_with("tel:"))
}

/// External URLs we let the OS open. Everything else (file://, smb://,
/// custom app schemes, …) is blocked so a document can't launch programs.
pub fn is_safe_external_url(url: &str) -> bool {
    let u = url.trim_start().to_ascii_lowercase();
    u.starts_with("https://") || u.starts_with("http://") || u.starts_with("mailto:")
}

/// Resolve a local link target relative to the directory of the current document.
pub fn resolve_link(base_dir: &Path, dest: &str) -> PathBuf {
    let dest = dest.split('#').next().unwrap_or(dest);
    let dest = dest.split('?').next().unwrap_or(dest);
    let dest = percent_decode(dest);
    let p = Path::new(&dest);
    if p.is_absolute() { p.to_path_buf() } else { base_dir.join(p) }
}

/// Byte index → char index (for placing the text cursor).
pub fn char_index(text: &str, byte_idx: usize) -> usize {
    let mut b = byte_idx.min(text.len());
    while !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

/// Byte offset of the first difference between two strings.
pub fn first_diff(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

/// Write `bytes` to `path` without ever leaving a half-written file behind:
/// write a temp file in the same directory, flush it to disk, copy the
/// original file's permissions, then atomically rename it over `path`.
///
/// Symlinks are followed (the link's target is replaced, not the link). If the
/// directory isn't writable (but the file is), falls back to an in-place write.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.mdview-{}.tmp", std::process::id()));

    let mut file = match std::fs::File::create(&tmp) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return std::fs::write(&target, bytes);
        }
        Err(e) => return Err(e),
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mdview-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_write_creates_and_replaces() {
        let d = scratch_dir("atomic");
        let f = d.join("note.md");
        atomic_write(&f, b"one").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"one");
        atomic_write(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        // No temp files left behind.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_permissions_and_follows_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let d = scratch_dir("perms");
        let real = d.join("real.md");
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.join("link.md");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        atomic_write(&link, b"new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn link_helpers() {
        assert!(is_local_link("other.md"));
        assert!(!is_local_link("https://x.y"));
        assert!(!is_local_link("#heading"));
        assert_eq!(percent_decode("my%20file.md"), "my file.md");
        assert_eq!(resolve_link(Path::new("/a"), "b%20c.md#x"), PathBuf::from("/a/b c.md"));
        assert!(is_safe_external_url("https://example.com"));
        assert!(is_safe_external_url("HTTP://x"));
        assert!(is_safe_external_url("mailto:a@b.c"));
        assert!(!is_safe_external_url("file:///Applications/Calculator.app"));
        assert!(!is_safe_external_url("smb://server/share"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("vscode://file/x"));
    }
}
