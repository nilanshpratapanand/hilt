//! Resolve a host landing page to a direct file URL, in tiers, first success wins.
//! Tier 1 is plain HTTP. Tier 2 is a hidden webview running the page's own JS.
//! Tier 3 hands off to the visible host window.
//! The allowlist is the only thing that decides what counts as "the file": these
//! hosts monetise through popups, so the first navigation is usually an ad.
//!
//! Tier 3 is the existing visible window in `host_browser` (Verify in Hilt), which
//! `hosters` falls back to when `resolve` fails.

use crate::hosters;
use reqwest::redirect::Policy;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::Mutex;
use url::Url;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:144.0) Gecko/20100101 Firefox/144.0";
const MAX_HOPS: usize = 10;
const PAGE_DEADLINE: Duration = Duration::from_secs(30);
// Unused while tier 2 destroys its window after every resolve (see the VERIFY at the end of tier2).
#[allow(dead_code)]
const IDLE_DROP: Duration = Duration::from_secs(60);

const ALLOW: &[&str] = &[
    "dl.fuckingfast.co", "fuckingfast.co", "fuckingfast.net",
    "ts.bzzhr.to", "bzzhr.to", "bzzhr.co",
    "itsfileditchfiles.st", "fileditch.com",
    "datanodes.to", "filekeeper.org",
    "pixeldrain.com", "mediafire.com", "archive.org",
];

#[derive(Debug, thiserror::Error)]
pub enum UnlockError {
    #[error("no candidate link on the page")]        NoCandidate,
    #[error("navigation was an ad")]                 AdRejected,
    #[error("challenge not passed")]                 Challenge,
    #[error("timed out")]                            Timeout,
    #[error("host is gone")]                         HosterGone,
    #[error("rate limited")]                         RateLimited,
    #[error("unlock failed: {0}")]                   Failed(String),
}

fn allowed(u: &Url) -> bool {
    let h = u.host_str().unwrap_or_default();
    ALLOW.iter().any(|a| h == *a || h.ends_with(&format!(".{a}")))
}

pub(crate) fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(UA)
        .redirect(Policy::limited(MAX_HOPS))
        .timeout(PAGE_DEADLINE)
        // DataNodes redirects /<code>/<name> to /download and remembers the file in a cookie.
        // Without a store the plain-HTTP tier only ever sees the "enter a link" page.
        .cookie_store(true)
        .build()
        .expect("client")
}

fn net(e: reqwest::Error) -> UnlockError {
    if e.is_timeout() { UnlockError::Timeout } else { UnlockError::Failed(e.to_string()) }
}

/// Tier 1: pull a candidate out of the HTML, follow it, accept the first non-HTML
/// response that has a length and an allowlisted host.
pub async fn tier1(page: &Url) -> Result<String, UnlockError> {
    let c = client();
    let resp = c.get(page.clone())
        .header("Accept-Encoding", "identity")
        .send().await.map_err(net)?;
    match resp.status().as_u16() {
        404 | 410 => return Err(UnlockError::HosterGone),
        429 => return Err(UnlockError::RateLimited),
        _ => {}
    }
    // A link that is already the file (e.g. one caught in the browser window): don't read it.
    let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !ct.is_empty() && !ct.contains("html") && !ct.contains("xml") && !ct.contains("text/") && allowed(resp.url()) {
        return Ok(resp.url().to_string());
    }
    let html = resp.text().await.map_err(net)?;

    // DataNodes' free step (and a few others) now sits behind a Cloudflare Turnstile check.
    // Plain HTTP cannot answer it, so say so at once instead of guessing at form fields; the
    // caller escalates to the window resolver, which can pass or show the check.
    if html.contains("cf-turnstile") || html.contains("challenges.cloudflare.com/turnstile") {
        return Err(UnlockError::Challenge);
    }

    let mut cands = hosters::candidates(&html);
    if cands.is_empty() { return Err(UnlockError::NoCandidate); }

    let mut saw_ad = false;
    for cand in cands.drain(..) {
        let Ok(u) = page.join(&cand) else { continue };
        if !matches!(u.scheme(), "http" | "https") { continue; }

        let r = match c.get(u.clone())
            .header("Referer", page.as_str())
            .header("Accept-Encoding", "identity")
            .send().await
        {
            Ok(r) => r,
            Err(_) => continue,
        };
        if !r.status().is_success() { continue; }

        let ct = r.headers().get("content-type")
            .and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        let len = r.headers().get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);

        if ct.contains("text/html") || ct.contains("xhtml") || len == 0 {
            log::debug!("rejected {} ({ct}, len {len})", r.url());
            continue;
        }
        if !allowed(r.url()) {
            log::debug!("ad rejected {}", r.url());
            // popup: keep going. This used to re-enter tier1(page), which re-fetches the same
            // page, gets the same candidates and loops forever (and recursive async fn
            // doesn't compile without boxing). Skipping to the next candidate is the intent.
            saw_ad = true;
            continue;
        }
        // Dropping `r` here closes the connection before the body is read.
        return Ok(r.url().to_string());
    }
    Err(if saw_ad { UnlockError::AdRejected } else { UnlockError::NoCandidate })
}

/// Tier 2: hidden webview. One window, resolves serialised, destroyed on failure.
static WIN: OnceLock<Mutex<Option<String>>> = OnceLock::new();

pub async fn tier2(app: &AppHandle, page: &Url) -> Result<String, UnlockError> {
    let lock = WIN.get_or_init(|| Mutex::new(None));
    let _guard = lock.lock().await;                      // serialise

    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    // Shared by the download and popup handlers; whichever fires first wins.
    let tx = Arc::new(std::sync::Mutex::new(Some(tx)));
    let send = move |tx: &std::sync::Mutex<Option<tokio::sync::oneshot::Sender<String>>>, url: String| {
        if let Some(t) = tx.lock().unwrap().take() {
            let _ = t.send(url);
        }
    };

    // VERIFY (done for this repo): fuckingfast/datanodes selectors are the ones host_browser.rs
    // already uses. bzzhr and fileditch are still unverified guesses.
    let selectors: &[&str] = match page.host_str().unwrap_or_default() {
        h if h.ends_with("fuckingfast.co") || h.ends_with("fuckingfast.net") =>
            &["button[hx-post$=\"/go\"]", "a[hx-post$=\"/go\"]", "button[onclick*=\"download\"]", "#download-button", "[hx-post]"],
        h if h.ends_with("datanodes.to") || h.ends_with("datanodes.co") =>
            &["#downloadForm #method_free", "#method_free", "#download-button", "a#downloadbtn",
              "button[name=\"method_free\"]", "input[name=\"method_free\"]"],
        h if h.ends_with("bzzhr.to") =>
            &["a[href*=\"/j/\"]"],                         // VERIFY
        h if h.ends_with("fileditch.com") =>
            &["a[href*=\".st\"]"],                         // VERIFY
        _ => &["a[download]", "a[href$=\".rar\"]"],
    };
    // Clicking straight after build() runs before the page exists, so the click is done on
    // page load, polling until the control is enabled (these pages count down first) and
    // continuing on to the next stage on the same page.
    let click_js = crate::host_browser::click_through_js(selectors, PAGE_DEADLINE.as_millis() as u64);

    let page_host = page.host_str().unwrap_or_default().to_string();
    let nav_host = page_host.clone();
    let (dl_tx, pop_tx) = (tx.clone(), tx.clone());
    let pop_page = page.clone();

    let w = WebviewWindowBuilder::new(app, format!("unlock-{}", uuid::Uuid::new_v4()), WebviewUrl::External(page.clone()))
        // Unique label: destroy() is asynchronous, so reusing "unlock" can collide with the
        // previous window that hasn't finished closing.
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        // Caveat: this hook is inert. Remote pages have no Hilt capability (see host_browser.rs)
        // and no `unlock_hit` command exists, so invoke() is rejected. Popups are actually
        // caught by on_new_window below. Left in as requested.
        .initialization_script(
            r#"(() => {
                 const o = window.open;
                 window.open = (u) => { window.__TAURI_INTERNALS__.invoke('unlock_hit', { url: String(u) }); return o ? o(u) : null; };
               })();"#)
        // Keep the hidden page on its own host or the allowlist; anything else is an ad redirect.
        .on_navigation(move |u| {
            !matches!(u.scheme(), "http" | "https") || allowed(u) || u.host_str() == Some(nav_host.as_str())
        })
        .on_new_window(move |u, _| {
            if allowed(&u) && u != pop_page { send(&pop_tx, u.to_string()); }
            NewWindowResponse::Deny
        })
        // VERIFY (done, tauri 2.12.6): there is no `Started`; the variant is `Requested`, the
        // closure is Fn(Webview, DownloadEvent) -> bool, and returning false cancels the
        // download. We only want the URL, so the webview must not fetch the file itself.
        .on_download(move |_wv, ev| {
            if let DownloadEvent::Requested { url, .. } = ev {
                send(&dl_tx, url.to_string());
            }
            false
        })
        .on_page_load(move |w, load| {
            if load.event() == PageLoadEvent::Finished && load.url().host_str() == Some(page_host.as_str()) {
                let _ = w.eval(click_js.clone());
            }
        })
        .build().map_err(|e| UnlockError::Failed(e.to_string()))?;

    let res = tokio::time::timeout(PAGE_DEADLINE, rx).await;
    let url = match res {
        Ok(Ok(u)) => u,
        _ => { let _ = w.destroy(); return Err(UnlockError::Challenge); }
    };

    let parsed = Url::parse(&url).map_err(|e| UnlockError::Failed(e.to_string()))?;
    if !allowed(&parsed) { let _ = w.destroy(); return Err(UnlockError::AdRejected); }

    let _ = w.destroy();                                 // VERIFY: or keep + idle timer
    Ok(url)
}

pub async fn resolve(app: &AppHandle, page: &Url) -> Result<String, UnlockError> {
    match tier1(page).await {
        Ok(u) => return Ok(u),
        Err(UnlockError::NoCandidate) | Err(UnlockError::Failed(_)) => {}
        Err(e) => log::warn!("tier1: {e}"),
    }
    match tier2(app, page).await {
        Ok(u) => Ok(u),
        Err(e) => { log::warn!("tier2: {e}"); Err(e) }
    }
}

// ---- wiring for the synchronous download engine ----

static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

/// `resolve` for the download worker threads (std threads and spawn_blocking), which are not
/// async. Runs on Tauri's runtime and waits on a channel, so it never nests block_on.
/// `webview: false` runs tier 1 only, for callers that have their own browser fallback.
pub fn resolve_blocking(uri: &str, webview: bool) -> Result<(String, Option<String>), String> {
    let app = APP.get().ok_or("This host needs Hilt's desktop download service.")?.clone();
    let page = Url::parse(uri).map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    let referer = uri.to_string();
    tauri::async_runtime::spawn(async move {
        let r = if webview { resolve(&app, &page).await } else { tier1(&page).await };
        let _ = tx.send(r);
    });
    let url = rx.recv().map_err(|_| "Unlock was interrupted.".to_string())?.map_err(|e| e.to_string())?;
    Ok((url, Some(referer)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_matches_host_and_subdomains_only() {
        let ok = |s: &str| allowed(&Url::parse(s).unwrap());
        assert!(ok("https://fuckingfast.co/dl/abc"));
        assert!(ok("https://cdn3.datanodes.to/f/x.rar"));
        assert!(ok("https://ia800.us.archive.org/1/items/x/x.zip"));
        assert!(!ok("https://notfuckingfast.co/x"));
        assert!(!ok("https://ads.example.com/?r=fuckingfast.co"));
    }

    #[test]
    fn candidates_rank_script_then_marked_then_filey() {
        let html = r#"
          <a href="/about">About</a>
          <a href="https://ad.example/x.zip">ad</a>
          <a class="btn" download href="/dl/marked">Get</a>
          <a href="javascript:void(0)">x</a>
          <script>window.open("https://fuckingfast.co/dl/scripted")</script>
          <a href="/dl/marked">dup</a>"#;
        assert_eq!(hosters::candidates(html), vec![
            "https://fuckingfast.co/dl/scripted", "/dl/marked", "https://ad.example/x.zip",
        ]);
        assert!(hosters::candidates("<p>nothing</p>").is_empty());
    }
}
