use crate::app::hidden;
use hilt_core::{archive, framework::sha256_file};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub type Result<T> = std::result::Result<T, String>;

pub struct Tool {
    url: &'static str,
    zip_hash: &'static str,
    member: &'static str,
    exe_hash: &'static str,
}

pub const ARIA: Tool = Tool {
    url: "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip",
    zip_hash: "67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288",
    member: "aria2-1.37.0-win-64bit-build1/aria2c.exe",
    exe_hash: "be2099c214f63a3cb4954b09a0becd6e2e34660b886d4c898d260febfe9d70c2",
};
pub const INNO: Tool = Tool {
    url: "https://github.com/dscharrer/innoextract/releases/download/1.9/innoextract-1.9-windows.zip",
    zip_hash: "6989342c9b026a00a72a38f23b62a8e6a22cc5de69805cf47d68ac2fec993065",
    member: "innoextract.exe",
    exe_hash: "946bd06d8b3722a791fea4d84f496139eef6faef61640924cb72f5f1998a68e1",
};
pub const HATCH: Tool = Tool {
    url: "https://github.com/xevrion/hatchzip/releases/download/v0.1.10/hatchzip-x86_64-windows.zip",
    zip_hash: "a6c8f5597782bc422689407d0b342b24572feffbe3201628f81fdc0e92742773",
    member: "hatchzip.exe",
    exe_hash: "0e2d78be468ee1c651714d724699000738b6bb31bec9c53b764ce970ebe58171",
};
pub const LUDUSAVI: Tool = Tool {
    url: "https://github.com/mtkennerly/ludusavi/releases/download/v0.31.0/ludusavi-v0.31.0-win64.zip",
    zip_hash: "f47a8ad8c708f01d2eb124704973beffab205e292f5287a10fc4a101f8d68706",
    member: "ludusavi.exe",
    exe_hash: "5192fd1ef31b5718cdb787d3f41abdcca8682ba4cbad31812d44ca6630ec2c0c",
};

/// uBlock Origin Lite (GPL-3.0, Raymond Hill), the Chromium build, unmodified. Loaded into Hilt's
/// download window as a WebView2 browser extension: declarative network rules from uBlock
/// filters, EasyList, EasyPrivacy, Peter Lowe's list, badware and URLhaus.
const UBOL_URL: &str =
    "https://github.com/uBlockOrigin/uBOL-home/releases/download/2026.1103.1743/uBOLite_2026.1103.1743.chromium.zip";
const UBOL_HASH: &str = "79236476535b63706749e088e0ce99bb31d3d2ff15fabb4d7e990be23d6e4613";
const UBOL_DIR: &str = "ubol-2026.1103.1743";

/// The folder of unpacked browser extensions for the download window (WebView2 loads every
/// extension folder inside it). Downloads uBlock Origin Lite on first use, checked by hash.
pub fn extensions(cache: &Path) -> Result<PathBuf> {
    let root = cache.join("extensions");
    if root.join(UBOL_DIR).join("manifest.json").is_file() {
        return Ok(root);
    }
    fs::create_dir_all(&root).map_err(err)?;
    let tmp = tempfile::tempdir_in(&root).map_err(err)?;
    let zip = tmp.path().join("ubol.zip");
    fetch(UBOL_URL, &zip)?;
    if sha256_file(&zip).map_err(err)? != UBOL_HASH {
        return Err("The ad blocker archive did not match its release checksum.".into());
    }
    let out = tmp.path().join("unpacked");
    archive::extract(&zip, &out).map_err(err)?;
    if !out.join("manifest.json").is_file() {
        return Err("The ad blocker archive has no manifest.".into());
    }
    let _ = fs::remove_dir_all(root.join(UBOL_DIR));
    fs::rename(&out, root.join(UBOL_DIR)).map_err(err)?;
    Ok(root)
}

/// Download one file over HTTPS with the Windows system curl (system trust store, follows
/// GitHub's asset redirects).
fn fetch(url: &str, out: &Path) -> Result<()> {
    let curl = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows is required")?).join("System32/curl.exe");
    let result = hidden(
        Command::new(curl)
            .args(["--disable", "--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--proto-redir", "=https", "--max-time", "120", "--output"])
            .arg(out)
            .arg(url),
    )
    .output()
    .map_err(err)?;
    if !result.status.success() {
        return Err(format!("Could not download {url}. {}", String::from_utf8_lossy(&result.stderr).trim()));
    }
    Ok(())
}

impl Tool {
    pub fn install(&self, cache: &Path) -> Result<PathBuf> {
        let dir = cache.join(self.zip_hash);
        let target = dir.join(Path::new(self.member).file_name().unwrap());
        if sha256_file(&target).ok().as_deref() == Some(self.exe_hash) {
            return Ok(target);
        }
        fs::create_dir_all(&dir).map_err(err)?;
        let tmp = tempfile::tempdir_in(&dir).map_err(err)?;
        let zip = tmp.path().join("release.zip");
        // The Windows system curl uses the system trust store and follows GitHub asset redirects.
        let curl = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows is required")?)
            .join("System32/curl.exe");
        let result = hidden(
            Command::new(curl)
                .args([
                    "--disable",
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--location",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--max-time",
                    "120",
                    "--output",
                ])
                .arg(&zip)
                .arg(self.url),
        )
        .output()
        .map_err(err)?;
        if !result.status.success() {
            return Err(format!(
                "Could not get the download tools from GitHub. {}",
                String::from_utf8_lossy(&result.stderr).trim()
            ));
        }
        if sha256_file(&zip).map_err(err)? != self.zip_hash {
            return Err("The tool archive did not match its release checksum.".into());
        }
        archive::extract(&zip, tmp.path()).map_err(err)?;
        let exe = tmp.path().join(self.member);
        if sha256_file(&exe).map_err(err)? != self.exe_hash {
            return Err("The download tool did not match its release checksum.".into());
        }
        fs::rename(exe, &target).map_err(err)?;
        Ok(target)
    }
}

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
