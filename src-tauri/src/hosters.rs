//! Turn a link from a download source into something the transfer engine can fetch.
//! Same idea as Hydra's hoster unlockers: file-host page -> direct file URL.
//! Supported: direct HTTP(S) files, pixeldrain, MediaFire, archive.org, magnet links.
//! Hosts that need a browser session (Gofile, DataNodes, ...) are reported as unsupported.

use serde::Serialize;
use std::time::Duration;
use tauri::Url;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, PartialEq, Serialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Direct,
    Hoster,
    Torrent,
    Unsupported,
}

/// What kind of link this is, and the host name shown to the user.
pub fn classify(uri: &str) -> (Kind, String) {
    if uri.starts_with("magnet:?") {
        return (Kind::Torrent, "Torrent".into());
    }
    let Ok(url) = Url::parse(uri) else { return (Kind::Unsupported, "Invalid link".into()) };
    if !matches!(url.scheme(), "http" | "https") {
        return (Kind::Unsupported, url.scheme().into());
    }
    let host = url.host_str().unwrap_or("").trim_start_matches("www.").to_ascii_lowercase();
    let label = match host.as_str() {
        "pixeldrain.com" | "pixeldra.in" => "Pixeldrain",
        "mediafire.com" => "MediaFire",
        "rootz.so" => "Rootz",
        "fuckingfast.co" => "FuckingFast (legacy)",
        h if h.ends_with("archive.org") => "Internet Archive",
        "gofile.io" => "Gofile",
        "datanodes.to" | "datanodes.co" => "DataNodes",
        "filekeeper.net" => "FileKeeper",
        "buzzheavier.com" | "bzzhr.to" | "bzzhr.co" => "Buzzheavier",
        "fuckingfast.net" => "FuckingFast",
        h if h.contains("vikingfile") || h.contains("vik1ngfile") => "VikingFile",
        h if h.ends_with("1fichier.com") => "1fichier",
        h if h.ends_with("mega.nz") => "MEGA",
        h if h.ends_with("drive.google.com") => "Google Drive",
        _ => "",
    };
    let label = if label.is_empty() { host.clone() } else { label.to_string() };
    let kind = match label.as_str() {
        "Pixeldrain" | "MediaFire" | "Rootz" | "DataNodes" | "FileKeeper" | "Buzzheavier" | "FuckingFast" | "FuckingFast (legacy)" => Kind::Hoster,
        "Gofile" | "VikingFile" | "1fichier" | "MEGA" | "Google Drive" => Kind::Unsupported,
        _ if url.path().ends_with(".torrent") => Kind::Direct,
        _ => Kind::Direct,
    };
    (kind, label)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Hilt")
        .build()
        .into()
}

fn pixeldrain_id(url: &Url) -> Option<String> {
    let parts: Vec<_> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        ["u", id, ..] | ["api", "file", id, ..] => Some(id.to_string()),
        _ => None,
    }
}

/// Find the real file link in a MediaFire file page.
pub fn mediafire_link(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(i) = rest.find("://download") {
        let start = rest[..i].rfind(['"', '\'']).map(|s| s + 1)?;
        let end = i + rest[i..].find(['"', '\''])?;
        let link = &rest[start..end];
        if link.starts_with("https://download") && link.contains(".mediafire.com/") {
            return Some(link.replace("&amp;", "&"));
        }
        rest = &rest[end..];
    }
    None
}

/// Direct URL (+ referer) for a link. Direct links come back unchanged.
type Resolved = (String, Option<String>);
static LINKS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Resolved)>>> =
    std::sync::LazyLock::new(Default::default);

fn remember(uri: &str, link: Resolved) -> Resolved {
    let mut cache = LINKS.lock().unwrap();
    cache.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(90));
    cache.insert(uri.into(), (std::time::Instant::now(), link.clone()));
    link
}

pub fn verify_host(uri: &str) -> Result<()> {
    let (_, host) = classify(uri);
    let ff = host.starts_with("FuckingFast");
    if !ff && host != "DataNodes" { return Err("This mirror has no interactive resolver.".into()); }
    let link = crate::host_browser::resolve(uri, ff, true)?;
    inspect(&link.0, link.1.as_deref())?;
    remember(uri, link);
    Ok(())
}

pub fn resolve(uri: &str) -> Result<Resolved> {
    if classify(uri).0 != Kind::Hoster { return resolve_uncached(uri); }
    if let Some((time, link)) = LINKS.lock().unwrap().get(uri)
        && time.elapsed() < Duration::from_secs(90) { return Ok(link.clone()); }
    resolve_uncached(uri).map(|link| remember(uri, link))
}
fn resolve_uncached(uri: &str) -> Result<Resolved> {
    let (kind, label) = classify(uri);
    match kind {
        Kind::Torrent | Kind::Direct => Ok((uri.to_string(), None)),
        Kind::Unsupported => Err(format!("{label} links need a browser. Pick another mirror or open it in IDM's browser extension.")),
        Kind::Hoster => {
            let url = Url::parse(uri).map_err(|e| e.to_string())?;
            if label == "DataNodes" || label == "FuckingFast" {
                return crate::host_browser::resolve(uri, label == "FuckingFast", false);
            }
            if label == "FileKeeper" { return filekeeper(uri); }
            if label == "Buzzheavier" {
                let route = format!("{}/download", uri.trim_end_matches('/'));
                let resp = agent().get(route).header("HX-Request", "true").header("Referer", uri).call().map_err(|e| e.to_string())?;
                let link = resp.headers().get("HX-Redirect").and_then(|h| h.to_str().ok())
                    .and_then(|s| url.join(s).ok()).filter(|u| u.scheme() == "https")
                    .ok_or("Buzzheavier has no available direct link for this file.")?;
                return Ok((link.to_string(), Some(uri.to_string())));
            }
            if label == "Pixeldrain" {
                let id = pixeldrain_id(&url).ok_or("Unrecognised Pixeldrain link.")?;
                let info: serde_json::Value = agent()
                    .get(&format!("https://pixeldrain.com/api/file/{id}/info"))
                    .call()
                    .map_err(|e| format!("Pixeldrain: {e}"))?
                    .body_mut()
                    .read_json()
                    .map_err(|e| format!("Pixeldrain: {e}"))?;
                if info["can_download"] == false || info["availability"].as_str().is_some_and(|a| !a.is_empty()) {
                    return Err("Pixeldrain says this file can't be downloaded right now.".into());
                }
                Ok((format!("https://pixeldrain.com/api/file/{id}?download"), None))
            } else if label == "Rootz" {
                let id = url.path().trim_end_matches('/').strip_prefix("/d/").ok_or("Invalid Rootz file link.")?;
                if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                    return Err("Invalid Rootz file ID.".into());
                }
                let page = format!("https://www.rootz.so/d/{id}");
                let client = agent();
                let html = client.get(&page).call().map_err(|e| e.to_string())?.body_mut()
                    .with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
                let html = html.replace("\\\"", "\"");
                let token = html.split_once("\"pageToken\"").and_then(|(_, s)| s.trim_start().strip_prefix(':'))
                    .and_then(|s| s.trim_start().strip_prefix('"')).and_then(|s| s.split_once('"')).map(|(token, _)| token)
                    .ok_or("Open the Rootz page to download this file.")?;
                let info: serde_json::Value = client.get(format!("https://www.rootz.so/api/files/download-by-short?shortId={id}"))
                    .header("Referer", &page).header("X-Page-Token", token).call().map_err(|e| e.to_string())?
                    .body_mut().read_json().map_err(|e| e.to_string())?;
                let data = &info["data"];
                if info["success"] != true || data["downloadAllowed"] == false || data["passwordProtected"] == true
                    || data["status"].as_str().is_some_and(|s| s != "active") {
                    return Err("Rootz requires you to open this file in your browser.".into());
                }
                let file = data["fileId"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
                    .ok_or("Rootz did not return a file ID.")?;
                Ok((format!("https://www.rootz.so/api/files/proxy-download/{file}"), Some(page)))
            } else if label == "FuckingFast (legacy)" {
                if url.path().starts_with("/dl/") { return Ok((uri.into(), None)); }
                let mut response = match agent().get(uri).call() { Ok(r) => r, Err(_) => return crate::host_browser::resolve(uri, true, false) };
                let html = response.body_mut()
                    .with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
                let link = html.split_once("window.open(\"https://fuckingfast.co/dl/").and_then(|(_, s)| s.split_once('"'))
                    .map(|(id, _)| format!("https://fuckingfast.co/dl/{id}"));
                match link { Some(link) => Ok((link, Some(uri.into()))), None => crate::host_browser::resolve(uri, true, false) }
            } else {
                let html = agent()
                    .get(uri)
                    .call()
                    .map_err(|e| format!("MediaFire: {e}"))?
                    .body_mut()
                    .with_config()
                    .limit(4 * 1024 * 1024)
                    .read_to_string()
                    .map_err(|e| format!("MediaFire: {e}"))?;
                let link = mediafire_link(&html).ok_or("MediaFire didn't give a file link (file removed or private).")?;
                Ok((link, Some(uri.to_string())))
            }
        }
    }
}

/// File name and size of a resolved direct link, read from the server without downloading it.
pub fn inspect(direct: &str, referer: Option<&str>) -> Result<(Option<String>, Option<u64>)> {
    let mut req = agent().get(direct).header("Range", "bytes=0-0").header("Accept-Encoding", "identity");
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    let resp = req.call().map_err(|e| e.to_string())?;
    let h = resp.headers();
    let ty = h.get("Content-Type").and_then(|v| v.to_str().ok()).unwrap_or("");
    if ty.contains("text/html") {
        return Err("The link opens a web page, not a file.".into());
    }
    let size = h
        .get("Content-Range")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('/').next())
        .and_then(|n| n.parse().ok())
        .or_else(|| h.get("Content-Length").and_then(|v| v.to_str().ok()).and_then(|n| n.parse().ok()));
    let name = h
        .get("Content-Disposition")
        .and_then(|v| v.to_str().ok())
        .and_then(disposition_name)
        .or_else(|| url_name(direct));
    Ok((name, size))
}

pub fn disposition_name(v: &str) -> Option<String> {
    if let Some(i) = v.find("filename*=") {
        let raw = v[i + 10..].split(';').next()?.trim();
        let enc = raw.rsplit("''").next()?;
        return Some(percent_decode(enc.trim_matches('"')));
    }
    let i = v.find("filename=")?;
    let raw = v[i + 9..].split(';').next()?.trim().trim_matches('"');
    (!raw.is_empty()).then(|| raw.to_string())
}

pub fn url_name(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    let last = url.path_segments()?.rfind(|s| !s.is_empty())?;
    let name = percent_decode(last);
    (name.contains('.') && name.len() > 2).then_some(name)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Make a name safe as a Windows file name.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    let s: String = s.chars().take(200).collect();
    if s.is_empty() || s.starts_with('.') { format!("download{s}") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_links() {
        assert_eq!(classify("magnet:?xt=urn:btih:abc").0, Kind::Torrent);
        assert_eq!(classify("https://pixeldrain.com/u/abc").0, Kind::Hoster);
        assert_eq!(classify("https://www.mediafire.com/file/x/y.zip/file").0, Kind::Hoster);
        assert_eq!(classify("https://gofile.io/d/abc").0, Kind::Unsupported);
        let (k, l) = classify("https://cdn.example.com/game.zip");
        assert_eq!((k, l.as_str()), (Kind::Direct, "cdn.example.com"));
    }
    #[test]
    fn pixeldrain_ids() {
        let u = Url::parse("https://pixeldrain.com/u/AbC123").unwrap();
        assert_eq!(pixeldrain_id(&u).as_deref(), Some("AbC123"));
    }
    #[test]
    fn mediafire_page() {
        let html = r#"<a class="input popsok" aria-label="Download file" href="https://download1234.mediafire.com/abc/def/game.zip" id="downloadButton">"#;
        assert_eq!(mediafire_link(html).as_deref(), Some("https://download1234.mediafire.com/abc/def/game.zip"));
        assert_eq!(mediafire_link("<a href='https://example.com'>"), None);
    }
    #[test]
    fn names() {
        assert_eq!(disposition_name("attachment; filename=\"Game v1.zip\"").as_deref(), Some("Game v1.zip"));
        assert_eq!(disposition_name("attachment; filename*=UTF-8''Game%20v1.7z").as_deref(), Some("Game v1.7z"));
        assert_eq!(url_name("https://x.org/download/a/My%20Game.zip").as_deref(), Some("My Game.zip"));
        assert_eq!(safe_name("a:b?.zip"), "a_b_.zip");
    }
}

fn filekeeper(uri: &str) -> Result<(String, Option<String>)> {
    use ureq::ResponseExt;
    let client = agent();
    let mut page = client.get(uri).call().map_err(|e| e.to_string())?;
    let page_url = page.get_uri().to_string();
    let html = page.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    let attr = |key: &str| html.split_once(&format!("data-{key}=\"")).and_then(|(_, s)| s.split_once('"')).map(|(v, _)| v);
    let code = attr("code").ok_or("FileKeeper did not supply a download form.")?;
    if attr("has-captcha") == Some("true") || attr("has-password") == Some("true") { return Err("FileKeeper requires verification or a password.".into()); }
    let wait: u64 = attr("countdown").unwrap_or("0").parse().map_err(|_| "Invalid FileKeeper countdown.")?;
    if wait > 90 { return Err(format!("FileKeeper requires a {wait}-second wait.")); }
    std::thread::sleep(Duration::from_secs(wait));
    let result = client.post(&page_url).header("Referer", &page_url).send_form([
        ("op","download2"),("id",code),("rand",attr("rand").unwrap_or("")),("referer",attr("referer").unwrap_or("")),
        ("method_free",attr("method").filter(|s| !s.is_empty()).unwrap_or("Free download")),("down_direct","1")
    ]).map_err(|e| e.to_string())?;
    let link = result.get_uri().to_string();
    if link == page_url || result.headers().get("Content-Type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("html")) {
        return Err("FileKeeper did not return a file.".into());
    }
    Ok((link, Some(page_url)))
}
