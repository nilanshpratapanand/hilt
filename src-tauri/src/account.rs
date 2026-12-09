//! Google sign-in and the Pro licence. The server holds the secrets; the app only keeps a
//! session token and a signed licence it can check offline.

use hilt_core::licence;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, os::windows::process::CommandExt, path::PathBuf, process::Command, time::{Duration, SystemTime, UNIX_EPOCH}};
use tauri::{AppHandle, Manager};

const SERVER: Option<&str> = option_env!("HILT_ACCOUNTS_URL");
const PUBKEY: Option<&str> = option_env!("HILT_LICENSE_PUBKEY");

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    device: String,
    session: Option<String>,
    licence: Option<String>,
    #[serde(default)]
    auto_backup: bool,
}

#[derive(Serialize)]
pub struct AccountView {
    configured: bool,
    email: Option<String>,
    pro: bool,
    pro_until: u64,
    auto_backup: bool,
    note: Option<String>,
}

#[derive(Deserialize)]
struct Reply {
    id: Option<String>,
    code: Option<String>,
    url: Option<String>,
    session: Option<String>,
    licence: Option<String>,
    #[serde(default)]
    pending: bool,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Started {
    id: String,
    code: String,
    verifier: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn random_hex() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().data_dir().map_err(|e| e.to_string())?.join("Hilt").join("account.json"))
}

fn load(app: &AppHandle) -> Result<Stored, String> {
    let mut s: Stored = fs::read(path(app)?).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if s.device.is_empty() {
        s.device = random_hex();
        save(app, &s)?;
    }
    Ok(s)
}

fn save(app: &AppHandle, s: &Stored) -> Result<(), String> {
    let p = path(app)?;
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(p, serde_json::to_vec(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

async fn post(route: &'static str, body: serde_json::Value) -> Result<Reply, String> {
    let server = SERVER.ok_or("Accounts are not set up in this build.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut res = agent.post(format!("{server}{route}")).send_json(body).map_err(|_| "Could not reach the Hilt server.".to_string())?;
        let reply: Reply = res.body_mut().read_json().map_err(|_| "The Hilt server sent an unreadable reply.".to_string())?;
        match reply.error {
            Some(e) => Err(e),
            None => Ok(reply),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn open(url: &str) -> Result<(), String> {
    let server = SERVER.ok_or("Accounts are not set up in this build.")?;
    if !url.starts_with(server) || !url.starts_with("https://") {
        return Err("The server sent an unexpected link.".into());
    }
    Command::new("explorer").arg(url).creation_flags(0x0800_0000).spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn view(s: &Stored) -> AccountView {
    let checked = s.licence.as_deref().zip(PUBKEY).map(|(t, k)| licence::verify(t, k, &s.device, now()));
    let (mut email, mut pro, mut pro_until, mut note) = (None, false, 0, None);
    match checked {
        Some(Ok(l)) => {
            pro = l.is_pro(now());
            pro_until = l.pro_until;
            if now() >= l.expires {
                note = Some("Connect to the internet and press Refresh.".into());
            }
            email = Some(l.email);
        }
        Some(Err(e)) => note = Some(e.into()),
        None => {}
    }
    AccountView { configured: SERVER.is_some() && PUBKEY.is_some(), email, pro, pro_until, auto_backup: s.auto_backup, note }
}

/// The check every Pro command calls. The UI hiding a button is not the lock.
pub fn require_pro(app: &AppHandle) -> Result<(), String> {
    if view(&load(app)?).pro { Ok(()) } else { Err("This needs Hilt Pro.".into()) }
}

pub fn auto_backup_on(app: &AppHandle) -> bool {
    load(app).is_ok_and(|s| s.auto_backup && view(&s).pro)
}

#[tauri::command]
pub async fn account_status(app: AppHandle) -> Result<AccountView, String> {
    Ok(view(&load(&app)?))
}

#[tauri::command]
pub async fn account_start(app: AppHandle) -> Result<Started, String> {
    let s = load(&app)?;
    let verifier = random_hex() + &random_hex();
    let challenge: String = Sha256::digest(verifier.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let r = post("/app/start", serde_json::json!({ "challenge": challenge, "device": s.device })).await?;
    open(r.url.as_deref().ok_or("Sign-in could not start.")?)?;
    Ok(Started { id: r.id.ok_or("Sign-in could not start.")?, code: r.code.ok_or("Sign-in could not start.")?, verifier })
}

/// `None` while the player is still signing in in the browser.
#[tauri::command]
pub async fn account_poll(app: AppHandle, id: String, verifier: String) -> Result<Option<AccountView>, String> {
    let r = post("/app/poll", serde_json::json!({ "id": id, "verifier": verifier })).await?;
    if r.pending {
        return Ok(None);
    }
    let mut s = load(&app)?;
    s.session = r.session;
    s.licence = r.licence;
    save(&app, &s)?;
    Ok(Some(view(&s)))
}

#[tauri::command]
pub async fn account_refresh(app: AppHandle) -> Result<AccountView, String> {
    let session = load(&app)?.session.ok_or("Sign in first.")?;
    let result = post("/app/refresh", serde_json::json!({ "session": session })).await;
    let mut s = load(&app)?;
    match result {
        Ok(r) => s.licence = r.licence,
        Err(e) if e == "signed out" => {
            s.session = None;
            s.licence = None;
        }
        Err(e) => return Err(e),
    }
    save(&app, &s)?;
    Ok(view(&s))
}

#[tauri::command]
pub async fn account_buy(app: AppHandle) -> Result<(), String> {
    let session = load(&app)?.session.ok_or("Sign in first.")?;
    let r = post("/app/buy", serde_json::json!({ "session": session })).await?;
    open(r.url.as_deref().ok_or("Payment could not start.")?)
}

#[tauri::command]
pub async fn account_signout(app: AppHandle) -> Result<AccountView, String> {
    // Needs the server, so the PC's slot is really freed.
    if let Some(session) = load(&app)?.session {
        post("/app/signout", serde_json::json!({ "session": session })).await?;
    }
    let mut s = load(&app)?;
    s.session = None;
    s.licence = None;
    save(&app, &s)?;
    Ok(view(&s))
}

#[tauri::command]
pub async fn account_set_auto_backup(app: AppHandle, on: bool) -> Result<AccountView, String> {
    if on {
        require_pro(&app)?;
    }
    let mut s = load(&app)?;
    s.auto_backup = on;
    save(&app, &s)?;
    Ok(view(&s))
}
