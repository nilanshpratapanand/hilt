//! Resolve public host pages using their own enabled download controls. No remote window has
//! a Hilt capability. Passwords, captchas and paid controls are left to the provider.
use crate::download_tools::{Result, err};
use std::{sync::{Mutex, OnceLock, mpsc}, time::Duration};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, webview::{DownloadEvent, NewWindowResponse, PageLoadEvent}};

type Resolver = dyn Fn(&str, bool, bool) -> Result<(String, Option<String>)> + Send + Sync;
static RESOLVER: OnceLock<Box<Resolver>> = OnceLock::new();
// DataNodes redirects different files to /download and identifies the file with a cookie.
static DATANODES: Mutex<()> = Mutex::new(());
pub fn init(app: &AppHandle) {
    let app = app.clone();
    let _ = RESOLVER.set(Box::new(move |uri, ff, interactive| resolve_window(&app, uri, ff, interactive)));
}

fn own_host(url: &Url, ff: bool) -> bool {
    let domains: &[&str] = if ff { &["fuckingfast.co", "fuckingfast.net"] } else { &["datanodes.to", "datanodes.co"] };
    url.scheme() == "https" && url.host_str().is_some_and(|h| domains.iter().any(|d| h == *d || h.ends_with(&format!(".{d}"))))
}

pub fn resolve(uri: &str, ff: bool, interactive: bool) -> Result<(String, Option<String>)> {
    RESOLVER.get().ok_or("This host needs Hilt's desktop download service.")?(uri, ff, interactive)
}

/// Click the page's own download controls, then keep watching for the next stage. DataNodes
/// swaps its "Free Download" button for a "Download Now" control on the same page after the
/// countdown, so a one-shot click would stall there. Each element is clicked at most once.
pub(crate) fn click_through_js(selectors: &[&str], millis: u64) -> String {
    let selectors = serde_json::to_string(selectors).unwrap_or_else(|_| "[]".into());
    format!(r#"(() => {{
      const sels = {selectors};
      const clicked = new WeakSet();
      const pick = () => {{
        for (const s of sels) {{
          for (const el of document.querySelectorAll(s)) {{
            if (clicked.has(el) || el.disabled || el.getAttribute('aria-disabled') === 'true') continue;
            if (!el.getClientRects().length || el.closest('[inert],[hidden]')) continue;
            el.scrollIntoView({{block:'nearest'}});
            const r = el.getBoundingClientRect();
            const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
            if (top && !el.contains(top) && !top.contains(el)) continue;
            return el;
          }}
        }}
        return null;
      }};
      const timer = setInterval(() => {{
        const el = pick();
        if (!el) return;
        clicked.add(el);
        el.click();
      }}, 400);
      setTimeout(() => clearInterval(timer), {millis});
      return document.title;
    }})()"#)
}

fn resolve_window(app: &AppHandle, uri: &str, ff: bool, interactive: bool) -> Result<(String, Option<String>)> {
    let _serial = if ff { None } else { Some(DATANODES.lock().map_err(err)?) };
    let page = Url::parse(uri).map_err(err)?;
    if !own_host(&page, ff) { return Err("Unrecognized host page.".into()); }
    let (send, receive) = mpsc::channel::<Result<String>>();
    let timeout = Duration::from_secs(if interactive { 240 } else { 45 });
    let navigation = send.clone();
    let pop = send.clone();
    let downloaded = send.clone();
    let label = format!("mirror-{}", uuid::Uuid::new_v4());
    let pop_app = app.clone();
    let pop_label = label.clone();
    let window = WebviewWindowBuilder::new(app, label.clone(), WebviewUrl::External(page.clone()))
        .title(format!("Download from {}", page.host_str().unwrap_or_default()))
        .visible(interactive)
        .focused(interactive)
        .skip_taskbar(!interactive)
        .on_navigation(move |u| {
            if own_host(u, ff) { return true; }
            if u.scheme() != "https" { return false; }
            // The download form may redirect to a CDN. Downstream inspection must confirm a file.
            if !ff && crate::hosters::url_name(u.as_str()).is_some() {
                let _ = navigation.send(Ok(u.to_string()));
            }
            // Let a file server load, so the download event reports it even when its address has
            // no file name (DataNodes' step 2 after the user's check). Anything else is an ad.
            crate::catch::looks_like_download_server(u) || crate::catch::looks_like_file(u)
        })
        .on_new_window(move |u, _| {
            if own_host(&u, ff) && u.path().starts_with("/dl/") { let _ = pop.send(Ok(u.to_string())); }
            else if u.scheme() == "https" && (crate::catch::looks_like_download_server(&u) || crate::catch::looks_like_file(&u)) {
                // A file opened in a new tab: load it here, where the download event catches it.
                let (app, label) = (pop_app.clone(), pop_label.clone());
                std::thread::spawn(move || {
                    if let Some(w) = app.get_webview_window(&label) { let _ = w.navigate(u); }
                });
            }
            NewWindowResponse::Deny
        })
        .on_download(move |_, event| {
            if let DownloadEvent::Requested { url, .. } = event {
                if url.scheme() == "https" { let _ = downloaded.send(Ok(url.to_string())); }
            }
            false
        })
        .on_page_load(move |w, load| {
            if load.event() != PageLoadEvent::Finished || !own_host(load.url(), ff) { return; }
            let selectors: &[&str] = if ff {
                &["button[hx-post$=\"/go\"]", "a[hx-post$=\"/go\"]", "button[onclick*=\"download\"]", "#download-button"]
            } else {
                // DataNodes: continue -> countdown -> "Download Now" on the same page. Each
                // stage is a new element, so the clicker keeps going after every navigation.
                &["#downloadForm #method_free", "#method_free", "#download-button", "a#downloadbtn",
                  "button[name=\"method_free\"]", "input[name=\"method_free\"]"]
            };
            let _ = w.eval(click_through_js(selectors, timeout.as_millis() as u64));
        })
        .build().map_err(err)?;
    window.on_window_event(move |e| {
        if matches!(e,tauri::WindowEvent::Destroyed) { let _ = send.send(Err("Download window closed.".into())); }
    });
    let result = receive.recv_timeout(timeout).unwrap_or_else(|_| {
        Err("Host did not supply a downloadable file. Try Verify in Hilt.".into())
    });
    let _ = window.close();
    Ok((result?, Some(uri.into())))
}
