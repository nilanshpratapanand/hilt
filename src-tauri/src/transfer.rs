//! A private aria2 process per transfer. Hilt asks it for byte counts and shuts it down
//! gracefully on pause so the segment map is saved before a retry.
use crate::{
    app::hidden,
    download_tools::{Result, err},
};
use serde_json::{Value, json};
use std::{
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use uuid::Uuid;

#[derive(Default, Clone, serde::Serialize)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub speed: u64,
    pub connections: u64,
    /// Peers with the whole file (torrents only).
    pub seeders: u64,
    /// The torrent's metadata is still being fetched from peers (magnet links).
    pub metadata: bool,
    /// Unpack / install only: `total` is a guess from the archive size, so show "~".
    pub estimated: bool,
    /// Unpack / install only: "unpack" or "install" (empty while downloading).
    pub phase: &'static str,
}

struct Session {
    child: Child,
    agent: ureq::Agent,
    endpoint: String,
    secret: String,
}

impl Session {
    fn start(exe: &Path, stats: &Path) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .map_err(err)?
            .local_addr()
            .map_err(err)?
            .port();
        let secret = Uuid::new_v4().simple().to_string();
        let mut cmd = Command::new(exe);
        cmd.args([
            "--no-conf",
            "--enable-rpc=true",
            "--rpc-listen-all=false",
            "--disable-ipv6=true",
            "--file-allocation=none",
            "--auto-save-interval=1",
            "--auto-file-renaming=false",
            "--uri-selector=adaptive",
            "--split=16",
            "--max-connection-per-server=8",
            "--min-split-size=1M",
            "--disk-cache=64M",
            "--seed-time=0",
            "--max-tries=4",
            "--retry-wait=2",
            "--connect-timeout=12",
            "--timeout=25",
            "--follow-metalink=false",
            "--follow-torrent=false",
        ])
        .arg(format!("--stop-with-process={}", std::process::id()))
        .arg(format!("--server-stat-of={}", stats.display()))
        .arg(format!("--rpc-listen-port={port}"))
        .arg(format!("--rpc-secret={secret}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if stats.is_file() {
            cmd.arg(format!("--server-stat-if={}", stats.display()));
        }
        let child = hidden(&mut cmd).spawn().map_err(err)?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        let mut s = Self {
            child,
            agent,
            endpoint: format!("http://127.0.0.1:{port}/jsonrpc"),
            secret,
        };
        for _ in 0..60 {
            if s.call("getVersion", vec![]).is_ok() {
                return Ok(s);
            }
            if s.child.try_wait().map_err(err)?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("The download engine could not start.".into())
    }
    fn call(&self, method: &str, mut params: Vec<Value>) -> Result<Value> {
        params.insert(0, json!(format!("token:{}", self.secret)));
        let response: Value = self
            .agent
            .post(&self.endpoint)
            .send_json(json!({
                "jsonrpc":"2.0", "id":"hilt", "method":format!("aria2.{method}"), "params":params
            }))
            .map_err(err)?
            .body_mut()
            .read_json()
            .map_err(err)?;
        if let Some(error) = response.get("error") {
            return Err(error["message"].as_str().unwrap_or("Transfer error").into());
        }
        Ok(response["result"].clone())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.call("shutdown", vec![]);
            for _ in 0..60 {
                if self.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub fn fetch(
    exe: &Path,
    stats: &Path,
    dir: &Path,
    file: &crate::downloads::DownloadFile,
    mut report: impl FnMut(Progress) -> bool,
) -> Result<()> {
    let session = Session::start(exe, stats)?;
    let mut options = json!({"dir":dir, "out":file.name});
    // Only a file reserved for this part can be reset if an interruption preceded the
    // first segment checkpoint. aria2 resumes from its control file whenever present.
    if !file.urls[0].starts_with("magnet:") {
        options["allow-overwrite"] = json!("true");
    }
    if file.name.to_ascii_lowercase().ends_with(".torrent") {
        options["follow-torrent"] = json!("mem");
    }
    if let Some(referer) = &file.referer {
        options["referer"] = json!(referer);
    }
    let mut gid = session.call("addUri", vec![json!(file.urls), options])?;
    // aria2 can stall for a few seconds under heavy torrent traffic. A slow status reply is
    // not a failed download: keep polling and only give up after ~1 minute of no answers.
    let mut misses = 0;
    loop {
        let reply = session.call(
            "tellStatus",
            vec![
                gid.clone(),
                json!([
                    "status",
                    "totalLength",
                    "completedLength",
                    "downloadSpeed",
                    "connections",
                    "numSeeders",
                    "bittorrent",
                    "errorMessage",
                    "followedBy"
                ]),
            ],
        );
        let s = match reply {
            Ok(v) => {
                misses = 0;
                v
            }
            Err(_) if misses < 30 => {
                misses += 1;
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            Err(_) => return Err("Download failed. The download engine stopped responding.".into()),
        };
        let num = |k: &str| s[k].as_str().and_then(|n| n.parse().ok()).unwrap_or(0);
        if !report(Progress {
            done: num("completedLength"),
            total: num("totalLength"),
            speed: num("downloadSpeed"),
            connections: num("connections"),
            seeders: num("numSeeders"),
            // A magnet first downloads its metadata as a torrent with no info name yet.
            metadata: s.get("bittorrent").is_some() && s["bittorrent"]["info"]["name"].is_null() && file.urls[0].starts_with("magnet:"),
            ..Default::default()
        }) && s["status"] != "complete" {
            // shutdown alone has a grace period during which aria2 keeps downloading.
            session.call("forcePause", vec![gid.clone()])?;
            return Err("Paused".into());
        }
        match s["status"].as_str() {
            Some("complete") => {
                if let Some(next) = s["followedBy"].get(0) {
                    gid = next.clone();
                    continue;
                }
                return Ok(());
            }
            Some("error" | "removed") => {
                return Err(format!(
                    "Download failed. {}",
                    s["errorMessage"].as_str().unwrap_or("Try another mirror.")
                ));
            }
            _ => thread::sleep(Duration::from_millis(500)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    #[test]
    #[ignore = "uses Node and the pinned Windows aria2 release"]
    fn failover_pause_and_resume() {
        let mut fixture = hidden(Command::new("node").arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/download-mirrors.mjs"
        )))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
        let mut endpoints = String::new();
        BufReader::new(fixture.stdout.take().unwrap())
            .read_line(&mut endpoints)
            .unwrap();
        let mirrors: Vec<String> = serde_json::from_str(&endpoints).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let exe = crate::download_tools::ARIA.install(dir).unwrap();
        let file = crate::downloads::DownloadFile {
            name: "fixture.bin".into(),
            urls: mirrors
                .iter()
                .map(|base| format!("{base}/fixture.bin"))
                .collect(),
            referer: None,
        };
        let stats = dir.join("servers.txt");
        let paused = fetch(&exe, &stats, dir, &file, |p| p.done < 1024 * 1024);
        assert_eq!(paused.unwrap_err(), "Paused");
        assert!(dir.join("fixture.bin.aria2").is_file());
        fetch(&exe, &stats, dir, &file, |_| true).unwrap();
        let data = std::fs::read(dir.join(&file.name)).unwrap();
        assert_eq!(data.len(), 12 * 1024 * 1024);
        assert!(data.iter().enumerate().all(|(i, &byte)| byte == i as u8));
        let counts: Value = ureq::get(format!("{}/counts", mirrors[1]))
            .call()
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        assert!(counts["failures"].as_u64().unwrap() > 0);
        assert!(counts["ranges"].as_u64().unwrap() > 0);
        drop(fixture.stdin.take());
        fixture.wait().unwrap();
    }
}
