//! Relative paths are stored as forward-slash strings ("reframework/plugins/x.dll").
//! Windows paths are case-insensitive, so comparisons go through `key()`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Turn an archive entry name into a safe relative path, or `None` if it tries to
/// escape (`..`, drive letters) or is empty.
pub fn sanitize_rel(p: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split(['/', '\\']) {
        if c.is_empty() || c == "." {
            continue;
        }
        if c == ".." || c.contains(':') {
            return None;
        }
        parts.push(c);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// Join a forward-slash relative path onto a root.
pub fn join(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for c in rel.split('/') {
        if !c.is_empty() {
            p.push(c);
        }
    }
    p
}

/// Case-insensitive lookup key for a relative path.
pub fn key(rel: &str) -> String {
    rel.to_lowercase()
}

/// All files under `root`, as sorted relative paths.
pub fn list_files(root: &Path) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    if !root.exists() {
        return Ok(out);
    }
    for entry in walkdir::WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(io::Error::other)?;
        if entry.file_type().is_file() {
            let rel = entry
                .path()
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push(rel);
        }
    }
    out.sort();
    Ok(out)
}

/// Write a file atomically: write to a temp file next to it, then rename over.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp-hilt");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// Copy a file so the destination is a brand-new file. If the destination exists
/// it is deleted first; this matters because Vortex deploys with hardlinks, and
/// writing into a hardlinked file would also change Vortex's own copy.
pub fn replace_with_copy(src: &Path, dst: &Path) -> io::Result<u64> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        fs::remove_file(dst)?;
    }
    fs::copy(src, dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_blocks_escapes() {
        assert_eq!(sanitize_rel("a/b\\c.txt").as_deref(), Some("a/b/c.txt"));
        assert_eq!(sanitize_rel("/abs/x").as_deref(), Some("abs/x"));
        assert_eq!(sanitize_rel("./a/./b").as_deref(), Some("a/b"));
        assert_eq!(sanitize_rel("../evil.dll"), None);
        assert_eq!(sanitize_rel("a/../../evil.dll"), None);
        assert_eq!(sanitize_rel("C:\\Windows\\x.dll"), None);
        assert_eq!(sanitize_rel(""), None);
        assert_eq!(sanitize_rel("dir/"), Some("dir".into()));
    }
}
