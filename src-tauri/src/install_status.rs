use crate::download_tools::{Result, err};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Manager};

#[cfg(windows)]
pub fn free_bytes(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let parent = path
        .ancestors()
        .find(|p| p.is_dir())
        .ok_or("Destination drive unavailable.")?;
    let wide: Vec<_> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(err(std::io::Error::last_os_error()));
    }
    Ok(available)
}
#[cfg(not(windows))]
pub fn free_bytes(_: &Path) -> Result<u64> {
    Err("Windows is required.".into())
}

#[tauri::command]
pub fn download_space(app: AppHandle, destination: Option<PathBuf>) -> Result<u64> {
    free_bytes(&destination.unwrap_or(app.path().download_dir().map_err(err)?))
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Revision {
    etag: Option<String>,
    modified: Option<String>,
    length: Option<u64>,
}
impl Revision {
    pub fn changed(&self, other: &Self) -> Option<bool> {
        if let (Some(a), Some(b)) = (&self.etag, &other.etag) {
            return Some(a != b || self.length.zip(other.length).is_some_and(|(a, b)| a != b));
        }
        if let (Some(a), Some(b)) = (&self.modified, &other.modified) {
            return Some(a != b || self.length.zip(other.length).is_some_and(|(a, b)| a != b));
        }
        self.length
            .zip(other.length)
            .and_then(|(a, b)| (a != b).then_some(true))
    }
}
pub fn revision(url: &str, referer: Option<&str>) -> Result<Revision> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let mut req = agent.head(url).header("Accept-Encoding", "identity");
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    let res = req.call().map_err(err)?;
    let header = |name: &str| {
        res.headers()
            .get(name)
            .and_then(|s| s.to_str().ok())
            .map(str::to_owned)
    };
    if header("Content-Type").is_some_and(|s| s.contains("html")) {
        return Err("The source returned a web page.".into());
    }
    Ok(Revision {
        etag: header("ETag"),
        modified: header("Last-Modified"),
        length: header("Content-Length").and_then(|l| l.parse().ok()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_and_unknown_revisions(){
        let first=Revision{etag:Some("v1".into()),modified:None,length:Some(9)};
        let mut next=first.clone();assert_eq!(first.changed(&next),Some(false));
        next.etag=Some("v2".into());assert_eq!(first.changed(&next),Some(true));
        next.etag=None;assert_eq!(first.changed(&next),None);
        next.length=Some(12);assert_eq!(first.changed(&next),Some(true));
        assert!(free_bytes(&std::env::temp_dir()).unwrap()>0);
    }
}
