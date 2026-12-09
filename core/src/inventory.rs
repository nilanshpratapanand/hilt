//! What is inside an archive, without extracting or running any of it. Sizes are the ones
//! the archive declares, so they are for showing to people; `archive` enforces the real limits.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use serde::Serialize;

use crate::archive::Limits;
use crate::paths;
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Zip,
    SevenZip,
    Rar,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// Safe forward-slash path.
    pub path: String,
    pub declared_bytes: u64,
    /// A program or script by its extension: worth telling the user about.
    pub runnable: bool,
}

/// The format by its first bytes, whatever the file is called.
pub fn detect_format(path: &Path) -> Result<Option<Format>> {
    let mut head = Vec::new();
    File::open(path)?.take(8).read_to_end(&mut head)?;
    Ok(if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Some(Format::Zip)
    } else if head.starts_with(b"7z\xBC\xAF\x27\x1C") {
        Some(Format::SevenZip)
    } else if head.starts_with(b"Rar!\x1A\x07") {
        Some(Format::Rar)
    } else {
        None
    })
}

fn is_runnable(path: &str) -> bool {
    const KINDS: [&str; 11] = ["exe", "dll", "asi", "bat", "cmd", "ps1", "vbs", "js", "msi", "scr", "lua"];
    path.rsplit_once('.').is_some_and(|(_, e)| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

fn push(out: &mut Vec<Entry>, name: &str, bytes: u64) -> Result<()> {
    let path = paths::sanitize_rel(name).ok_or_else(|| Error::Archive(format!("unsafe path inside archive: {name}")))?;
    if out.len() >= Limits::default().max_entries {
        return Err(Error::Archive("archive has too many files".into()));
    }
    out.push(Entry { runnable: is_runnable(&path), path, declared_bytes: bytes });
    Ok(())
}

/// Files in the archive, sorted by path. Unknown and unsupported formats are refused.
pub fn list(archive: &Path) -> Result<Vec<Entry>> {
    let fail = |e: &dyn std::fmt::Display| Error::Archive(e.to_string());
    let mut out = Vec::new();
    match detect_format(archive)? {
        Some(Format::Zip) => {
            let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?)).map_err(|e| fail(&e))?;
            for i in 0..zip.len() {
                let entry = zip.by_index_raw(i).map_err(|e| fail(&e))?;
                if !entry.is_dir() {
                    let name = entry.name().map_err(|e| fail(&e))?.into_owned();
                    push(&mut out, &name, entry.size())?;
                }
            }
        }
        Some(Format::SevenZip) => {
            let reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty()).map_err(|e| fail(&e))?;
            for f in reader.archive().files.iter().filter(|f| !f.is_directory()) {
                push(&mut out, f.name(), f.size())?;
            }
        }
        Some(Format::Rar) => return Err(Error::msg("RAR archives aren't supported yet.")),
        None => return Err(Error::msg("This isn't an archive Hilt recognises.")),
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(path: &Path, names: &[&str]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for n in names {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"abc").unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn lists_by_content_not_by_name_and_flags_programs() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("really-a-zip.rar");
        zip_with(&p, &["b/Tool.EXE", "a.txt"]);
        let got = list(&p).unwrap();
        assert_eq!(got.iter().map(|e| (e.path.as_str(), e.runnable)).collect::<Vec<_>>(), [("a.txt", false), ("b/Tool.EXE", true)]);
        assert_eq!(got[0].declared_bytes, 3);
    }

    #[test]
    fn unsafe_names_and_unknown_formats_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("bad.zip");
        zip_with(&p, &["../evil.dll"]);
        assert!(list(&p).is_err());
        for bytes in [&b"not an archive"[..], b"", b"Rar!\x1A\x07\x00", b"PK\x03\x04broken"] {
            std::fs::write(&p, bytes).unwrap();
            assert!(list(&p).is_err());
        }
    }

    #[test]
    fn lists_seven_zip() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.dll"), b"1234").unwrap();
        let p = d.path().join("m.7z");
        sevenz_rust2::compress_to_path(&src, &p).unwrap();
        let got = list(&p).unwrap();
        assert_eq!((got[0].path.as_str(), got[0].declared_bytes, got[0].runnable), ("a.dll", 4, true));
    }
}
