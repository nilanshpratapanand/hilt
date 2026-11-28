//! A visible browser window for host pages Hilt can't unlock on its own (Gofile, 1fichier,
//! Google Drive, a forum post, ...). The user clicks the site's download button; Hilt cancels
//! the browser's own download and hands the file link to the Downloads queue instead.
//!
//! Given several pages (one per part of a split archive), the window moves on to the next
//! page after each catch. Popups go to the window itself when they are the same site or a
//! file; anything else (ads) is blocked. The window has no Hilt capability.
use crate::download_tools::{Result, err};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};

const MANUAL_LABEL: &str = "catcher";
const AUTO_LABEL: &str = "auto-catcher";

/// Pages still to open, and the page now showing (the referer for a caught file).
#[derive(Default)]
struct Session {
    title: Option<String>,
    flow: crate::dl_sources::pack::Workflow,
    caught_urls: std::collections::HashSet<String>,
    next: VecDeque<Url>,
    current: Option<Url>,
    /// The page Hilt was asked to show, until its first load finishes.
    target: Option<Url>,
}
static AUTO_SESSION: Mutex<Option<Arc<Mutex<Session>>>> = Mutex::new(None);
static MANUAL_SESSION: Mutex<Option<Arc<Mutex<Session>>>> = Mutex::new(None);

#[derive(Clone, Serialize)]
pub struct Caught {
    url: String,
    name: String,
    referer: Option<String>,
    /// Set instead of a link when the click produced something Hilt can't download.
    error: Option<String>,
}

fn web(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.password().is_none()
}

/// "dl.host.com" and "host.com" are the same site.
fn same_site(a: &Url, b: &Url) -> bool {
    let root = |u: &Url| {
        let h = u.host_str().unwrap_or_default().to_ascii_lowercase();
        let p: Vec<&str> = h.rsplitn(3, '.').collect();
        if p.len() >= 2 { format!("{}.{}", p[1], p[0]) } else { h }
    };
    !root(a).is_empty() && root(a) == root(b)
}

/// A popup that is probably the file server rather than an ad: AnkerGames sends the file from
/// tunnelN.dlproxy.uk/download/..., other sites from cdn / storage / dl hosts.
pub(crate) fn looks_like_download_server(u: &Url) -> bool {
    let h = u.host_str().unwrap_or_default().to_ascii_lowercase();
    let p = u.path().to_ascii_lowercase();
    ["dl.", "dlproxy", "download", "cdn", "storage", "tunnel", "files.", "file."].iter().any(|k| h.contains(k))
        || p.starts_with("/download") || p.starts_with("/dl/") || p.starts_with("/d/")
}

/// Hilt's data folder for the download window: its own browser profile (cookies and sign-ins
/// stay apart from Hilt's main window) and its downloaded tools.
fn data_root(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().data_dir().ok().map(|d| d.join("Hilt"))
}

/// Get the ad blocker ready in the background at startup, so the first window already has it.
pub fn init(app: &AppHandle) {
    if let Some(root) = data_root(app) {
        std::thread::spawn(move || {
            if let Err(e) = crate::download_tools::extensions(&root.join("downloads").join("tools")) {
                eprintln!("Ad blocker for the download window: {e}");
            }
        });
    }
}

pub(crate) fn looks_like_file(u: &Url) -> bool {
    crate::hosters::url_name(u.as_str()).is_some_and(|n| {
        let n = n.to_ascii_lowercase();
        [".rar", ".zip", ".7z", ".exe", ".bin", ".iso", ".torrent"].iter().any(|x| n.ends_with(x))
            || n.rsplit_once('.').is_some_and(|(_, ext)| ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn go(app: &AppHandle, label: &'static str, url: Url) {
    let app = app.clone();
    // Navigating from inside a webview callback can wait on the thread that is running it.
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.navigate(url);
        }
    });
}

/// What a click produced: a file link for the queue, or a reason Hilt can't take it.
fn catch(url: &Url, suggested: Option<String>, referer: Option<&Url>) -> Caught {
    if !web(url) {
        return Caught {
            url: String::new(),
            name: String::new(),
            referer: None,
            error: Some("This site builds the file inside the page, so Hilt can't take the download over. Download it in your browser instead.".into()),
        };
    }
    let name = suggested
        .filter(|n| !n.trim().is_empty())
        .or_else(|| crate::hosters::url_name(url.as_str()))
        .map(|n| crate::hosters::safe_name(&n))
        .unwrap_or_else(|| "download".into());
    Caught { url: url.to_string(), name, referer: referer.filter(|r| web(r)).map(Url::to_string), error: None }
}

/// Read a release page (a FitGirl repack post, say) and list the files it links to, the same
/// list the Hilt window offers after opening the page, without opening anything. None when
/// the page lists no file set; an error when the page can't be read (the caller can still
/// open it in the window).
#[tauri::command]
pub async fn read_page_files(page: String) -> std::result::Result<Option<crate::parts::PageFiles>, String> {
    let url = Url::parse(page.trim()).map_err(|_| "That isn't a web link.".to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("That isn't a web link.".into());
    }
    let resp = crate::unlock::client()
        .get(url.clone())
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "The page took too long to answer.".to_string() } else { format!("Couldn't read the page: {e}") })?;
    if !resp.status().is_success() {
        return Err(format!("The page answered {}.", resp.status()));
    }
    let base = resp.url().clone();
    let html = resp.text().await.map_err(|e| format!("Couldn't read the page: {e}"))?;
    Ok(crate::parts::page_files(&base, &crate::parts::anchors(&html)))
}

/// Open host pages in Hilt's catch window (reusing it if it's open). The first page shows now;
/// the rest open one after another as each download is caught.
#[tauri::command]
pub async fn open_catcher(app: AppHandle, urls: Vec<String>) -> Result<()> {
    open_pages(app, urls, Default::default(), None).await
}

#[tauri::command]
pub async fn open_guided_download(app: AppHandle, urls: Vec<String>, title: String) -> Result<bool> {
    let Some((url,flow))=crate::dl_sources::pack::workflow(&app.state::<crate::dl_sources::Sources>(), &urls) else{return Ok(false)};
    open_pages(app,vec![url],flow,Some(title)).await?;
    Ok(true)
}
async fn open_pages(app: AppHandle, urls:Vec<String>, flow:crate::dl_sources::pack::Workflow, title: Option<String>)->Result<()> {
    let interactive = title.is_none();
    let mut pages = VecDeque::new();
    for u in &urls {
        let page = Url::parse(u).map_err(err)?;
        if !web(&page) {
            return Err("Open an HTTP or HTTPS page.".into());
        }
        pages.push_back(page);
    }
    let first = pages.pop_front().ok_or("No page to open.")?;
    let session = Arc::new(Mutex::new(Session { title, flow, caught_urls: Default::default(), next: pages, current: Some(first.clone()), target: Some(first.clone()) }));
    let (label, slot) = if interactive { (MANUAL_LABEL, &MANUAL_SESSION) } else { (AUTO_LABEL, &AUTO_SESSION) };
    *slot.lock().unwrap() = Some(session.clone());

    if let Some(w) = app.get_webview_window(label) {
        if !interactive { w.hide().map_err(err)?; }
        w.navigate(first).map_err(err)?;
        if interactive {
            w.unminimize().map_err(err)?;
            w.show().map_err(err)?;
            w.set_focus().map_err(err)?;
        }
        return Ok(());
    }
    // The handlers read the live session, so a reused window follows the newest request.
    let live = move || slot.lock().unwrap().clone().unwrap_or_default();
    let (dl_app, pop_app, scan_app) = (app.clone(), app.clone(), app.clone());
    let root = data_root(&app).ok_or("Hilt's data folder is unavailable.")?;
    let blockers = root.join("downloads").join("tools").join("extensions");
    let mut builder = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(first))
        .title("Hilt")
        .visible(interactive)
        .focused(interactive)
        .skip_taskbar(!interactive)
        .inner_size(1180.0, 820.0)
        // A profile of its own: WebView2 needs one set of options per profile, and the main
        // window doesn't load extensions. Always on here, so a later window can add the blocker.
        .data_directory(root.join("browser"))
        .browser_extensions_enabled(true);
    if blockers.is_dir() {
        builder = builder.extensions_path(&blockers);
    }
    builder
        .on_page_load(move |w, load| {
            if !web(load.url()) {
                return;
            }
            let s = live();
            let mut s = s.lock().unwrap();
            if let Some(title) = &s.title {
                let host = load.url().host_str().unwrap_or("source");
                let message = match load.event() {
                    PageLoadEvent::Started => format!("Loading the download page from {host} in the background…"),
                    PageLoadEvent::Finished => format!("Waiting for {host} to provide a file link. If verification stalls, use Choose source to open the page."),
                };
                let _ = w.emit_to("main", "auto-fetch-status", (title, message));
            }
            match load.event() {
                PageLoadEvent::Started => s.current = Some(load.url().clone()),
                PageLoadEvent::Finished => {
                    let _ = w.set_title(load.url().host_str().unwrap_or("Hilt"));
                    // Some file pages only open for visitors from the uploader's site and send
                    // everyone else there (bzzhr.to/<id> -> steamrip.com). Ask once more from
                    // that site, so it is the referer.
                    if let Some(target) = s.target.take()
                        && !same_site(&target, load.url())
                    {
                        let _ = w.eval(format!("location.replace({:?})", target.as_str()));
                        return;
                    }
                    if let Some(rule)=s.flow.rules.iter().find(|r|r.matches(load.url())) {
                        if let Ok(steps)=serde_json::to_string(&rule.steps) {
                            let _=w.eval(format!("{}({steps})",include_str!("source_controls.js").trim()));
                        }
                    }
                    // A page that lists a game's files (split parts, extras): offer them all at once.
                    let page = load.url().clone();
                    let app = scan_app.clone();
                    let _ = w.eval_with_callback(
                        "[...document.querySelectorAll('a[href]')].slice(0, 5000).map(a => [a.href, (a.textContent || '').trim().slice(0, 300)])",
                        move |json| {
                            let Ok(anchors) = serde_json::from_str::<Vec<(String, String)>>(&json) else { return };
                            if let Some(files) = crate::parts::page_files(&page, &anchors) {
                                let _ = app.emit_to("main", "download-page-files", files);
                            }
                        },
                    );
                }
            }
        })
        .on_new_window(move |u, _| {
            let s = live();
            let session=s.lock().unwrap();
            let here=session.current.clone();
            if !session.flow.rules.is_empty(){
                let next=session.flow.rules.iter().any(|r|r.matches(&u)) || u.host_str().is_some_and(|host|session.flow.file_hosts.iter().any(|h|host==h || host.ends_with(&format!(".{h}"))));
                if u.scheme()=="https" && (next || here.as_ref().is_some_and(|h|u.origin()==h.origin())) {go(&pop_app, label,u);}
                return NewWindowResponse::Deny;
            }
            if web(&u) && (looks_like_file(&u) || looks_like_download_server(&u) || here.as_ref().is_some_and(|h| same_site(h, &u))) {
                go(&pop_app, label, u);
            }
            NewWindowResponse::Deny
        })
        .on_download(move |_, event| {
            let DownloadEvent::Requested { url, destination } = event else { return false };
            let s = live();
            let (caught, next) = {
                let mut s = s.lock().unwrap();
                if !s.flow.rules.is_empty() {
                    let allowed = s.flow.rules.iter().any(|r|url.host_str()==Some(r.host.as_str()))
                        || url.host_str().is_some_and(|h|s.flow.file_hosts.iter().any(|site|h==site || h.ends_with(&format!(".{site}"))));
                    if !allowed || !s.caught_urls.insert(url.to_string()){return false;}
                }
                let suggested = destination.file_name().map(|n| n.to_string_lossy().into_owned());
                let caught = catch(&url, suggested, s.current.as_ref());
                if let Some(title) = &s.title {
                    let message = caught.error.clone().unwrap_or_else(|| format!("Received the file link for {}.", caught.name));
                    let _ = dl_app.emit_to("main", "auto-fetch-status", (title, message));
                }
                let next = if caught.error.is_none() { s.next.pop_front() } else { None };
                if next.is_some() {
                    s.target = next.clone();
                }
                (caught, next)
            };
            let _ = dl_app.emit_to("main", "download-caught", caught);
            if let Some(n) = next {
                go(&dl_app, label, n);
            }
            false // Hilt downloads it, not the browser
        })
        .build()
        .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_files_and_names() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(same_site(&u("https://dl.host.com/a"), &u("https://host.com/b")));
        assert!(!same_site(&u("https://host.com/a"), &u("https://ads.example/b")));
        assert!(looks_like_file(&u("https://cdn.x/Game.part03.rar")));
        assert!(looks_like_file(&u("https://cdn.x/Game.7z.002")));
        assert!(!looks_like_file(&u("https://cdn.x/landing")));
        assert!(looks_like_download_server(&u("https://tunnel5.dlproxy.uk/download/ag1.eyJ")));
        assert!(!looks_like_download_server(&u("https://track.adnetwork.example/click?id=1")));

        let c = catch(&u("https://cdn.x/a/Game%20v1.zip?t=1"), None, Some(&u("https://host.com/f/1")));
        assert_eq!((c.name.as_str(), c.referer.as_deref(), c.error.is_none()), ("Game v1.zip", Some("https://host.com/f/1"), true));
        assert_eq!(catch(&u("https://cdn.x/dl"), Some("Game.part1.rar".into()), None).name, "Game.part1.rar");
        assert!(catch(&u("blob:https://mega.nz/abc"), None, None).error.is_some());
    }
}
