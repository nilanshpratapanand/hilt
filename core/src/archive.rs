//! Extract .zip and .7z archives safely: no path escapes, and bounded size, entry count and depth.
//!
//! Limits are counted from the bytes actually written, never from sizes the archive declares about
//! itself, because a hostile archive can lie. When a limit is hit (or any entry fails), every file
//! this call wrote is removed again so nothing half-extracted is left for a later step to deploy.

use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use crate::paths::{join, sanitize_rel};
use crate::{Error, Result};

pub const SUPPORTED: &[&str] = &["zip", "7z"];

/// Resource budget for one extraction.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Most files an archive may contain.
    pub max_entries: usize,
    /// Most bytes one file may expand to.
    pub max_file_bytes: u64,
    /// Most bytes all files together may expand to.
    pub max_total_bytes: u64,
    /// Deepest folder nesting allowed inside the archive.
    pub max_depth: usize,
}

impl Default for Limits {
    /// Generous enough for large texture and model packs, small enough to stop a zip bomb.
    fn default() -> Self {
        Limits {
            max_entries: 50_000,
            max_file_bytes: 8 * 1024 * 1024 * 1024,
            max_total_bytes: 32 * 1024 * 1024 * 1024,
            max_depth: 40,
        }
    }
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_supported(path: &Path) -> bool {
    SUPPORTED.contains(&extension(path).as_str())
}

/// Extract `archive` into `dest` with the default limits. Returns how many files were written.
pub fn extract(archive: &Path, dest: &Path) -> Result<usize> {
    extract_with(archive, dest, &Limits::default())
}

/// Extract with an explicit budget. On any failure, the files this call wrote are removed.
pub fn extract_with(archive: &Path, dest: &Path, limits: &Limits) -> Result<usize> {
    fs::create_dir_all(dest)?;
    let mut run = Run::new(dest, *limits);
    let result = match extension(archive).as_str() {
        "zip" => extract_zip(archive, &mut run),
        "7z" => extract_7z(archive, &mut run),
        "rar" => Err(Error::msg(
            "RAR archives aren't supported yet. Extract it and import the folder, or re-pack it as .zip/.7z.",
        )),
        other => Err(Error::msg(format!("Unsupported file type: .{other}"))),
    };
    match result {
        Ok(()) => Ok(run.written.len()),
        Err(e) => {
            run.discard();
            Err(e)
        }
    }
}

/// Bookkeeping for one extraction: what was written and how much budget is left.
struct Run {
    dest: PathBuf,
    limits: Limits,
    total: u64,
    written: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    /// Lower-cased relative names already used, so two entries that differ only by case (which
    /// would silently overwrite each other on Windows) are caught.
    seen: std::collections::HashSet<String>,
}

impl Run {
    fn new(dest: &Path, limits: Limits) -> Self {
        Run {
            dest: dest.to_path_buf(),
            limits,
            total: 0,
            written: Vec::new(),
            dirs: Vec::new(),
            seen: std::collections::HashSet::new(),
        }
    }

    /// Check one entry name against the path, count and depth rules and return its target path.
    fn target(&mut self, name: &str) -> Result<PathBuf> {
        let rel = sanitize_rel(name)
            .ok_or_else(|| Error::Archive(format!("unsafe path inside archive: {name}")))?;
        if self.written.len() >= self.limits.max_entries {
            return Err(Error::Archive(format!(
                "archive has more than {} files; refusing to extract it",
                self.limits.max_entries
            )));
        }
        let depth = rel.split('/').count();
        if depth > self.limits.max_depth {
            return Err(Error::Archive(format!("folders nested too deeply inside archive: {name}")));
        }
        if !self.seen.insert(rel.to_lowercase()) {
            return Err(Error::Archive(format!(
                "archive has two entries that differ only by letter case: {name}"
            )));
        }
        Ok(join(&self.dest, &rel))
    }

    /// Write one entry, counting the bytes that actually come out of the reader.
    fn write(&mut self, out: PathBuf, reader: &mut dyn Read) -> Result<()> {
        if let Some(parent) = out.parent() {
            let mut missing = Vec::new();
            let mut p = parent;
            while !p.exists() && p != self.dest {
                missing.push(p.to_path_buf());
                match p.parent() {
                    Some(next) => p = next,
                    None => break,
                }
            }
            fs::create_dir_all(parent)?;
            self.dirs.extend(missing);
            // A folder inside the target that is really a junction or link could point elsewhere.
            let real_parent = fs::canonicalize(parent)?;
            let real_dest = fs::canonicalize(&self.dest)?;
            if !real_parent.starts_with(&real_dest) {
                return Err(Error::Archive("extraction path resolves outside the target folder".into()));
            }
        }
        let mut w = File::create(&out)?;
        self.written.push(out);
        let mut buf = [0u8; 64 * 1024];
        let mut file_total: u64 = 0;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file_total += n as u64;
            self.total += n as u64;
            if file_total > self.limits.max_file_bytes {
                return Err(Error::Archive("a file inside the archive expands past the size limit".into()));
            }
            if self.total > self.limits.max_total_bytes {
                return Err(Error::Archive("archive expands past the total size limit".into()));
            }
            w.write_all(&buf[..n])?;
        }
        Ok(())
    }

    /// Remove everything this run created, best effort, newest first.
    fn discard(&mut self) {
        for f in self.written.drain(..) {
            let _ = fs::remove_file(f);
        }
        self.dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        for d in self.dirs.drain(..) {
            let _ = fs::remove_dir(d);
        }
    }
}

fn extract_zip(archive: &Path, run: &mut Run) -> Result<()> {
    let file = File::open(archive)?;
    let mut zip =
        zip::ZipArchive::new(BufReader::new(file)).map_err(|e| Error::Archive(e.to_string()))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| Error::Archive(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        // A symlink entry could redirect later writes outside the target folder.
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(Error::Archive("archive contains a symbolic link; refusing to extract it".into()));
        }
        let name = entry
            .name()
            .map_err(|e| Error::Archive(e.to_string()))?
            .into_owned();
        let out = run.target(&name)?;
        run.write(out, &mut entry)?;
    }
    Ok(())
}

fn extract_7z(archive: &Path, run: &mut Run) -> Result<()> {
    let dest = run.dest.clone();
    sevenz_rust2::decompress_file_with_extract_fn(archive, &dest, |entry, reader, _suggested| {
        if entry.is_directory() {
            return Ok(true);
        }
        let to_err = |e: Error| sevenz_rust2::Error::Other(e.to_string().into());
        let out = run.target(entry.name()).map_err(to_err)?;
        run.write(out, reader).map_err(to_err)?;
        Ok(true)
    })
    .map_err(|e| Error::Archive(e.to_string()))?;
    Ok(())
}

/// Copy a plain folder (an already-extracted mod) into `dest`.
pub fn copy_folder(src: &Path, dest: &Path) -> Result<usize> {
    let mut count = 0;
    for rel in crate::paths::list_files(src)? {
        let out = join(dest, &rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(join(src, &rel), &out)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    fn count_files(dir: &Path) -> usize {
        crate::paths::list_files(dir).map(|v| v.len()).unwrap_or(0)
    }

    #[test]
    fn zip_roundtrip_and_rejects_escape() {
        let dir = tempfile::tempdir().unwrap();
        let zpath = dir.path().join("m.zip");
        {
            let f = File::create(&zpath).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.add_directory("reframework/", opts).unwrap();
            z.start_file("reframework/plugins/A.dll", opts).unwrap();
            z.write_all(b"dll").unwrap();
            z.finish().unwrap();
        }
        let out = dir.path().join("out");
        assert_eq!(extract(&zpath, &out).unwrap(), 1);
        assert_eq!(fs::read(out.join("reframework/plugins/A.dll")).unwrap(), b"dll");

        let bad = dir.path().join("bad.zip");
        zip_with(&bad, &[("../evil.dll", b"x")]);
        assert!(extract(&bad, &dir.path().join("out2")).is_err());
        assert!(!dir.path().join("evil.dll").exists());
    }

    #[test]
    fn sevenz_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(src.join("Mod/natives/stm")).unwrap();
        fs::write(src.join("Mod/natives/stm/a.tex"), b"tex").unwrap();
        let a = dir.path().join("m.7z");
        sevenz_rust2::compress_to_path(&src, &a).unwrap();
        let out = dir.path().join("out");
        assert_eq!(extract(&a, &out).unwrap(), 1);
        assert_eq!(fs::read(out.join("Mod/natives/stm/a.tex")).unwrap(), b"tex");
    }

    #[test]
    fn too_many_entries_aborts_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("many.zip");
        zip_with(&z, &[("a/1.txt", b"1"), ("a/2.txt", b"2"), ("a/3.txt", b"3")]);
        let out = dir.path().join("out");
        let limits = Limits { max_entries: 2, ..Limits::default() };
        assert!(extract_with(&z, &out, &limits).is_err());
        assert_eq!(count_files(&out), 0);
        assert!(!out.join("a").exists(), "empty folders created by the failed run are removed");
    }

    #[test]
    fn size_bomb_is_counted_from_real_bytes_not_declared_size() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("bomb.zip");
        // 4 MiB of zeros compresses to a few KiB, so only the bytes actually written can stop it.
        let zeros = vec![0u8; 4 * 1024 * 1024];
        zip_with(&z, &[("small.txt", b"ok"), ("big.bin", &zeros)]);
        let out = dir.path().join("out");
        let per_file = Limits { max_file_bytes: 1024 * 1024, ..Limits::default() };
        assert!(extract_with(&z, &out, &per_file).is_err());
        assert_eq!(count_files(&out), 0, "the file written before the bomb is removed too");

        let total = Limits { max_total_bytes: 1024 * 1024, ..Limits::default() };
        assert!(extract_with(&z, &dir.path().join("out2"), &total).is_err());
        assert_eq!(count_files(&dir.path().join("out2")), 0);

        // The same archive is fine under the default budget.
        assert_eq!(extract(&z, &dir.path().join("out3")).unwrap(), 2);
    }

    #[test]
    fn deep_nesting_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("deep.zip");
        let name = format!("{}f.txt", "d/".repeat(10));
        zip_with(&z, &[(name.as_str(), b"x")]);
        let limits = Limits { max_depth: 5, ..Limits::default() };
        assert!(extract_with(&z, &dir.path().join("out"), &limits).is_err());
        assert_eq!(count_files(&dir.path().join("out")), 0);
    }

    #[test]
    fn sevenz_limits_also_apply() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.bin"), vec![0u8; 2 * 1024 * 1024]).unwrap();
        let a = dir.path().join("m.7z");
        sevenz_rust2::compress_to_path(&src, &a).unwrap();
        let out = dir.path().join("out");
        let limits = Limits { max_total_bytes: 1024 * 1024, ..Limits::default() };
        assert!(extract_with(&a, &out, &limits).is_err());
        assert_eq!(count_files(&out), 0);
    }

    #[test]
    fn case_only_duplicates_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("case.zip");
        zip_with(&z, &[("Mods/A.txt", b"1"), ("mods/a.txt", b"2")]);
        assert!(extract(&z, &dir.path().join("out")).is_err());
        assert_eq!(count_files(&dir.path().join("out")), 0);
    }

    #[cfg(windows)]
    #[test]
    fn junction_inside_target_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let out = dir.path().join("out");
        fs::create_dir_all(&out).unwrap();
        // A junction named "link" inside the target that points outside it.
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(out.join("link"))
            .arg(&outside)
            .output()
            .unwrap();
        assert!(status.status.success(), "could not create junction for the test");
        let z = dir.path().join("j.zip");
        zip_with(&z, &[("link/evil.dll", b"x")]);
        assert!(extract(&z, &out).is_err());
        assert!(!outside.join("evil.dll").exists());
    }

    #[test]
    fn zip_symlink_entry_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("link.zip");
        {
            let f = File::create(&z).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.add_symlink("evil", "C:/Windows", opts).unwrap();
            zw.finish().unwrap();
        }
        assert!(extract(&z, &dir.path().join("out")).is_err());
        assert_eq!(count_files(&dir.path().join("out")), 0);
    }
}
