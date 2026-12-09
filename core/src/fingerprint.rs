//! Which exact build of a game is on disk. Two installs with the same name can be
//! different editions, so the identity comes from the executable's bytes.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::detect::{self, Engine};
use crate::{Result, framework};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X86,
    X64,
    Arm64,
    /// Not a Windows executable Hilt understands.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub exe_name: String,
    /// `sha256:<hex>` of the executable; this is the build ID manifests refer to.
    pub build: String,
    pub size: u64,
    pub arch: Arch,
    pub engine: Engine,
    pub steam_app_id: Option<u32>,
}

/// Machine type from the PE header. Anything malformed is `Unknown`.
fn arch_of(exe: &Path) -> std::io::Result<Arch> {
    let mut f = fs::File::open(exe)?;
    let mut dos = [0u8; 64];
    if f.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" {
        return Ok(Arch::Unknown);
    }
    let at = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
    let mut pe = [0u8; 6];
    f.seek(SeekFrom::Start(at.into()))?;
    if f.read_exact(&mut pe).is_err() || &pe[..4] != b"PE\0\0" {
        return Ok(Arch::Unknown);
    }
    Ok(match u16::from_le_bytes([pe[4], pe[5]]) {
        0x014c => Arch::X86,
        0x8664 => Arch::X64,
        0xaa64 => Arch::Arm64,
        _ => Arch::Unknown,
    })
}

pub fn of(game_dir: &Path, exe: &Path) -> Result<Fingerprint> {
    Ok(Fingerprint {
        exe_name: exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        build: format!("sha256:{}", framework::sha256_file(exe)?.to_lowercase()),
        size: fs::metadata(exe)?.len(),
        arch: arch_of(exe)?,
        engine: detect::engine_of(game_dir),
        steam_app_id: detect::steam_app_id_of(game_dir),
    })
}

/// Executables in the game's top folder that could be the game. More than one means
/// the user has to choose; Hilt must not guess an edition.
pub fn candidates(game_dir: &Path) -> Vec<PathBuf> {
    const HELPERS: [&str; 7] = ["unins", "setup", "crash", "redist", "vc_", "dxwebsetup", "unitycrashhandler"];
    let mut out: Vec<PathBuf> = fs::read_dir(game_dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    out.retain(|p| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        p.is_file() && name.ends_with(".exe") && !HELPERS.iter().any(|h| name.contains(h))
    });
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(machine: u16, tail: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[..2].copy_from_slice(b"MZ");
        b[60..64].copy_from_slice(&64u32.to_le_bytes());
        b.extend_from_slice(b"PE\0\0");
        b.extend_from_slice(&machine.to_le_bytes());
        b.extend_from_slice(tail);
        b
    }

    #[test]
    fn same_name_different_bytes_are_different_builds() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("Game.exe");
        fs::write(&exe, pe(0x8664, b"standard")).unwrap();
        let a = of(d.path(), &exe).unwrap();
        fs::write(&exe, pe(0x8664, b"deluxe!!")).unwrap();
        let b = of(d.path(), &exe).unwrap();
        assert_eq!((a.arch, a.size), (Arch::X64, b.size));
        assert_ne!(a.build, b.build);
        assert_eq!(a.build.len(), "sha256:".len() + 64);
    }

    #[test]
    fn arch_is_read_and_junk_is_unknown() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.exe");
        let mut far = pe(0x8664, b"");
        far[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        for (bytes, want) in [
            (pe(0x014c, b""), Arch::X86),
            (pe(0xaa64, b""), Arch::Arm64),
            (pe(0x1234, b""), Arch::Unknown),
            (b"MZ".to_vec(), Arch::Unknown),
            (vec![0u8; 100], Arch::Unknown),
            (far, Arch::Unknown),
        ] {
            fs::write(&p, bytes).unwrap();
            assert_eq!(arch_of(&p).unwrap(), want);
        }
    }

    #[test]
    fn ambiguous_folders_list_every_candidate_and_skip_helpers() {
        let d = tempfile::tempdir().unwrap();
        for n in ["Game.exe", "Game_DX12.exe", "unins000.exe", "UnityCrashHandler64.exe", "readme.txt"] {
            fs::write(d.path().join(n), b"x").unwrap();
        }
        let names: Vec<_> = candidates(d.path()).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Game.exe", "Game_DX12.exe"]);
        assert!(candidates(&d.path().join("missing")).is_empty());
    }
}
