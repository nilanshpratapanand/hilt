//! Content-addressed store: each distinct file is kept once, named by its SHA-256.
//! Not yet used by deploy.rs, which still keeps its own backups.

use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

pub struct Store {
    root: PathBuf,
}

fn hash(path: &Path) -> io::Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Store { root: root.into() }
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::msg("Not a content ID"));
        }
        Ok(self.root.join(&id[..2]).join(id))
    }

    pub fn put(&self, src: &Path) -> Result<String> {
        fs::create_dir_all(&self.root)?;
        let tmp = self.root.join(format!("incoming-{}", std::process::id()));
        fs::copy(src, &tmp)?;
        // Hash the copy, so a source changing underneath can't mislabel it.
        let id = hash(&tmp)?;
        let dst = self.path(&id)?;
        if dst.exists() && hash(&dst)? == id {
            fs::remove_file(&tmp)?;
        } else {
            fs::create_dir_all(dst.parent().expect("has parent"))?;
            fs::rename(&tmp, &dst)?;
        }
        Ok(id)
    }

    /// The stored file, only if its bytes still match.
    pub fn get(&self, id: &str) -> Result<PathBuf> {
        let p = self.path(id)?;
        if hash(&p)? != id {
            return Err(Error::msg("A stored backup has been changed"));
        }
        Ok(p)
    }

    /// Delete everything not in `keep`; returns how many were removed.
    pub fn collect(&self, keep: &HashSet<String>) -> Result<usize> {
        let mut removed = 0;
        for entry in walkdir::WalkDir::new(&self.root).min_depth(2).max_depth(2) {
            let entry = entry.map_err(io::Error::other)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.path(&name).is_ok() && !keep.contains(&name) {
                fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupes_verifies_and_collects() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        fs::write(&a, "same").unwrap();
        fs::write(&b, "same").unwrap();
        let s = Store::new(t.path().join("store"));
        let id = s.put(&a).unwrap();
        assert_eq!(s.put(&b).unwrap(), id);
        fs::write(&b, "other").unwrap();
        let other = s.put(&b).unwrap();
        assert_eq!(s.collect(&HashSet::from([id.clone()])).unwrap(), 1);
        assert!(s.get(&other).is_err());
        fs::write(s.get(&id).unwrap(), "tampered").unwrap();
        assert!(s.get(&id).is_err());
        assert!(s.get("../x").is_err());
    }
}
