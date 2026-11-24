//! Resolve public host pages using their own enabled download controls. No remote window has
//! a Hilt capability. Passwords, captchas and paid controls are left to the provider.
use crate::download_tools::{Result, err};
use std::{sync::{Mutex, OnceLock, mpsc}, time::Duration};
use tauri::{AppHandle, Url, WebviewUrl, WebviewWindowBuilder, webview::{DownloadEvent, NewWindowResponse, PageLoadEvent}};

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

fn resolve_window(app: &AppHandle, uri: &str, ff: bool, interactive: bool) -> Result<(String, Option<String>)> {
    let _serial = if ff { None } else { Some(DATANODES.lock().map_err(err)?) };
    let page = Url::parse(uri).map_err(err)?;
    if !own_host(&page, ff) { return Err("Unrecognized host page.".into()); }
    let (send, receive) = mpsc::channel::<Result<String>>();
    let navigation = send.clone();
    let pop = send.clone();
    let downloaded = send.clone();
    let loaded = send.clone();
    let window = WebviewWindowBuilder::new(app, format!("mirror-{}",uuid::Uuid::new_v4()), WebviewUrl::External(page.clone()))
        .title(format!("Download from {}", page.host_str().unwrap_or_default()))
        .visible(interactive)
        .on_navigation(move |u| {
            if own_host(u, ff) { return true; }
            // The download form may redirect to a CDN. Downstream inspection must confirm a file.
            if u.scheme() == "https" && !ff && crate::hosters::url_name(u.as_str()).is_some() {
                let _ = navigation.send(Ok(u.to_string()));
            }
            false
        })
        .on_new_window(move |u, _| {
            if own_host(&u, ff) && u.path().starts_with("/dl/") { let _ = pop.send(Ok(u.to_string())); }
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
            let selector = if ff { r#"button[hx-post$="/go"],a[hx-post$="/go"],button[onclick*="download"],#download-button"# }
                else { "#downloadForm #method_free, #download-button, a#downloadbtn, form input[name=method_free]" };
            let js = format!(r#"(() => {{
              const timer = setInterval(() => {{
                const el = document.querySelector({selector:?});
                if (el && !el.disabled && el.getAttribute('aria-disabled') !== 'true' && el.getClientRects().length) {{
                  clearInterval(timer); el.click();
                }}
              }}, 500);
              setTimeout(() => clearInterval(timer), 90000);
              return document.title;
            }})()"#);
            let send = loaded.clone();
            let _ = w.eval_with_callback(js, move |title| {
                if !interactive && title.to_lowercase().contains("just a moment") {
                    let _ = send.send(Err("Host verification required. Use Verify in Hilt.".into()));
                }
            });
        })
        .build().map_err(err)?;
    window.on_window_event(move |e| {
        if matches!(e,tauri::WindowEvent::Destroyed) { let _ = send.send(Err("Download window closed.".into())); }
    });
    let result = receive.recv_timeout(Duration::from_secs(if interactive {240} else {45}));
    let _ = window.close();
    Ok((result.map_err(|_| "Host did not supply a downloadable file. Try Verify in Hilt.")??,Some(uri.into())))
}
