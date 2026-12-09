//! The player's side of fix verification: remembers how each fix went, and (only if the player
//! opted in) turns that into signed reports for the Hilt report server.
//!
//! What leaves the PC, and only after opt-in: fix id, game id, a hashed game-build fingerprint,
//! the outcome, whether Hilt saw the change in place, how long the game stayed open, a coarse
//! hardware group such as `nvidia-win11`, and play time rounded to half an hour. No paths, no
//! user name, no IP address is kept by the server.
//!
//! Identity is a random Ed25519 key made on this PC. The server only ever sees the public half.
//! Signing a request proves it came from the same install; a one-off proof of work at sign-up
//! makes mass sign-ups cost real effort.

use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use crate::fixes::{FixError, Res};
use crate::fixtrust::Outcome;

pub const CLOCK_SKEW_OK_MS: u64 = 5 * 60_000;

fn err<T>(m: impl Into<String>) -> Res<T> {
    Err(FixError(m.into()))
}

pub fn b64u(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            out.push(A[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            out.push(A[n as usize & 63] as char);
        }
    }
    out
}

// ---------------------------------------------------------------- consent

/// Off until the player turns it on. Nothing is queued or sent while it is off.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Consent {
    pub share_fix_results: bool,
}

impl Consent {
    pub fn load(dir: &Path) -> Consent {
        fs::read_to_string(dir.join("fix_consent.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> Res<()> {
        fs::create_dir_all(dir).map_err(|e| FixError(e.to_string()))?;
        fs::write(dir.join("fix_consent.json"), serde_json::to_string(self).unwrap()).map_err(|e| FixError(e.to_string()))
    }
}

// ---------------------------------------------------------------- identity

pub struct Identity {
    key: SigningKey,
}

impl Identity {
    /// Loads the install's key, making one the first time.
    pub fn load_or_create(dir: &Path) -> Res<Identity> {
        let path = dir.join("fix_identity.key");
        if let Ok(text) = fs::read_to_string(&path)
            && let Some(seed) = decode_hex32(text.trim())
        {
            return Ok(Identity { key: SigningKey::from_bytes(&seed) });
        }
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| FixError(format!("no randomness available: {e}")))?;
        fs::create_dir_all(dir).map_err(|e| FixError(e.to_string()))?;
        fs::write(&path, seed.iter().map(|b| format!("{b:02x}")).collect::<String>()).map_err(|e| FixError(e.to_string()))?;
        Ok(Identity { key: SigningKey::from_bytes(&seed) })
    }

    pub fn from_seed(seed: [u8; 32]) -> Identity {
        Identity { key: SigningKey::from_bytes(&seed) }
    }

    /// Public half, base64url. This is the install id the server knows.
    pub fn public(&self) -> String {
        b64u(self.key.verifying_key().as_bytes())
    }

    /// Finds a nonce so that sha256("<pub>:<nonce>") starts with `bits` zero bits.
    pub fn proof_of_work(&self, bits: u32) -> String {
        let pubkey = self.public();
        for n in 0u64.. {
            let h = Sha256::digest(format!("{pubkey}:{n}").as_bytes());
            if leading_zero_bits(&h) >= bits {
                return n.to_string();
            }
        }
        unreachable!()
    }

    pub fn register_request(&self, bits: u32) -> Request {
        let body = serde_json::json!({"pub": self.public(), "nonce": self.proof_of_work(bits)}).to_string();
        Request { method: "POST".into(), path: "/v1/register".into(), body, install: None, ts: None, sig: None }
    }

    /// A signed request. The signed text is `<ts>\n<METHOD>\n<path>\n<body>`, exactly what the
    /// server rebuilds and checks.
    pub fn sign(&self, method: &str, path: &str, body: &str, now_ms: u64) -> Request {
        let msg = format!("{now_ms}\n{method}\n{path}\n{body}");
        let sig = self.key.sign(msg.as_bytes());
        Request {
            method: method.into(),
            path: path.into(),
            body: body.into(),
            install: Some(self.public()),
            ts: Some(now_ms),
            sig: Some(b64u(&sig.to_bytes())),
        }
    }
}

fn leading_zero_bits(h: &[u8]) -> u32 {
    let mut n = 0;
    for &b in h {
        if b == 0 {
            n += 8;
        } else {
            return n + b.leading_zeros();
        }
    }
    n
}

fn decode_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// What the app's HTTP layer sends: method, path, body, and the three headers when signed
/// (`x-hilt-install`, `x-hilt-ts`, `x-hilt-sig`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: String,
    pub install: Option<String>,
    pub ts: Option<u64>,
    pub sig: Option<String>,
}

// ---------------------------------------------------------------- what we report

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub fix_id: String,
    pub game_id: String,
    pub build: String,
    pub outcome: Outcome,
    pub applied_ok: bool,
    pub ran_secs: u32,
    pub hw_group: String,
    pub play_hours: f32,
}

/// Game-build fingerprint: a short hash of the exe's size, link time and version string, so
/// reports for one build never get mixed with another. It reveals nothing about the PC.
pub fn build_fingerprint(exe_size: u64, pe_timestamp: u32, version: &str) -> String {
    let h = Sha256::digest(format!("{exe_size}:{pe_timestamp}:{}", version.trim()).as_bytes());
    h[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Coarse hardware group such as `nvidia-win11`. Anything outside a small set of known words
/// becomes `other`, so a model name or serial can never leave the PC by accident.
pub fn hw_group(gpu_vendor: &str, os: &str) -> String {
    let g = match gpu_vendor.to_ascii_lowercase() {
        v if v.contains("nvidia") => "nvidia",
        v if v.contains("amd") || v.contains("radeon") || v.contains("ati") => "amd",
        v if v.contains("intel") => "intel",
        _ => "other",
    };
    let o = match os.to_ascii_lowercase() {
        v if v.contains("11") => "win11",
        v if v.contains("10") => "win10",
        v if v.contains("linux") || v.contains("proton") => "linux",
        _ => "other",
    };
    format!("{g}-{o}")
}

/// Play time rounded to half an hour and capped, so it is a rough figure.
pub fn round_play_hours(secs: u64) -> f32 {
    ((secs as f32 / 3600.0 * 2.0).round() / 2.0).min(10_000.0)
}

impl Draft {
    fn body(&self) -> String {
        serde_json::json!({
            "fix_id": self.fix_id, "game_id": self.game_id, "build": self.build,
            "outcome": self.outcome, "applied_ok": self.applied_ok, "ran_secs": self.ran_secs,
            "hw_group": self.hw_group, "play_hours": self.play_hours,
        })
        .to_string()
    }
}

// ---------------------------------------------------------------- local history and queue

#[derive(Debug, Default, Serialize, Deserialize)]
struct QueueData {
    /// Everything the player has recorded, newest last. Kept even when sharing is off, so the
    /// Fixes tab can show "worked for you".
    history: Vec<Entry>,
    /// Indices into `history` not yet sent (only filled while sharing is on).
    pending: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub draft: Draft,
    pub at_ms: u64,
}

pub struct Queue {
    path: PathBuf,
    data: QueueData,
}

const MAX_HISTORY: usize = 2000;

impl Queue {
    pub fn open(dir: &Path) -> Res<Queue> {
        let path = dir.join("fix_outcomes.json");
        let data = match fs::read_to_string(&path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| FixError(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => QueueData::default(),
            Err(e) => return err(format!("{}: {e}", path.display())),
        };
        Ok(Queue { path, data })
    }

    fn save(&self) -> Res<()> {
        if let Some(p) = self.path.parent() {
            fs::create_dir_all(p).map_err(|e| FixError(e.to_string()))?;
        }
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_string(&self.data).unwrap()).map_err(|e| FixError(e.to_string()))?;
        fs::rename(&tmp, &self.path).map_err(|e| FixError(e.to_string()))
    }

    /// Remembers an outcome. It is queued for sending only when `consent` allows it. A newer
    /// outcome for the same fix and build replaces the older one in the queue.
    pub fn record(&mut self, draft: Draft, consent: &Consent, now_ms: u64) -> Res<()> {
        let idx = self.data.history.len();
        let (fix, build) = (draft.fix_id.clone(), draft.build.clone());
        // Drop older pending entries for the same fix and build.
        let h = &self.data.history;
        self.data.pending.retain(|&i| !(h[i].draft.fix_id == fix && h[i].draft.build == build));
        self.data.history.push(Entry { draft, at_ms: now_ms });
        if consent.share_fix_results {
            self.data.pending.push(idx);
        }
        if self.data.history.len() > MAX_HISTORY {
            let drop = self.data.history.len() - MAX_HISTORY;
            self.data.history.drain(..drop);
            self.data.pending = self.data.pending.iter().filter_map(|&i| i.checked_sub(drop)).collect();
        }
        self.save()
    }

    /// The player's own latest result for a fix on a build.
    pub fn mine(&self, fix_id: &str, build: &str) -> Option<&Entry> {
        self.data.history.iter().rev().find(|e| e.draft.fix_id == fix_id && e.draft.build == build)
    }

    pub fn pending(&self) -> usize {
        self.data.pending.len()
    }

    /// Everything not yet sent as signed requests. Nothing is built if sharing is off.
    pub fn requests(&self, id: &Identity, consent: &Consent, now_ms: u64) -> Vec<(usize, Request)> {
        if !consent.share_fix_results {
            return Vec::new();
        }
        self.data.pending.iter().map(|&i| (i, id.sign("POST", "/v1/report", &self.data.history[i].draft.body(), now_ms))).collect()
    }

    /// Marks entries as sent (by the index `requests` returned).
    pub fn sent(&mut self, indices: &[usize]) -> Res<()> {
        self.data.pending.retain(|i| !indices.contains(i));
        self.save()
    }

    /// Withdraws sharing: forgets everything queued. Local history stays.
    pub fn clear_pending(&mut self) -> Res<()> {
        self.data.pending.clear();
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier};

    fn draft(fix: &str, outcome: Outcome) -> Draft {
        Draft { fix_id: fix.into(), game_id: "g".into(), build: "abc".into(), outcome, applied_ok: true, ran_secs: 900, hw_group: "nvidia-win11".into(), play_hours: 3.5 }
    }

    #[test]
    fn nothing_is_queued_or_signed_without_consent() {
        let d = tempfile::tempdir().unwrap();
        let mut q = Queue::open(d.path()).unwrap();
        let id = Identity::load_or_create(d.path()).unwrap();
        q.record(draft("a", Outcome::Worked), &Consent::default(), 1).unwrap();
        assert_eq!(q.pending(), 0);
        assert!(q.requests(&id, &Consent::default(), 5).is_empty());
        assert!(q.mine("a", "abc").is_some(), "the player still sees their own result");
        let on = Consent { share_fix_results: true };
        q.record(draft("b", Outcome::Worked), &on, 2).unwrap();
        assert_eq!(q.requests(&id, &on, 5).len(), 1);
        assert!(q.requests(&id, &Consent::default(), 5).is_empty(), "turning it off stops sending at once");
    }

    #[test]
    fn newer_outcome_replaces_the_queued_one_and_sent_entries_leave_the_queue() {
        let d = tempfile::tempdir().unwrap();
        let on = Consent { share_fix_results: true };
        let id = Identity::load_or_create(d.path()).unwrap();
        let mut q = Queue::open(d.path()).unwrap();
        q.record(draft("a", Outcome::Worked), &on, 1).unwrap();
        q.record(draft("a", Outcome::Broke), &on, 2).unwrap();
        assert_eq!(q.pending(), 1);
        let reqs = q.requests(&id, &on, 9);
        assert!(reqs[0].1.body.contains("\"broke\""));
        let idx: Vec<usize> = reqs.iter().map(|(i, _)| *i).collect();
        q.sent(&idx).unwrap();
        assert_eq!(q.pending(), 0);
        let again = Queue::open(d.path()).unwrap();
        assert_eq!(again.pending(), 0, "survives a restart");
        assert_eq!(again.mine("a", "abc").unwrap().draft.outcome, Outcome::Broke);
    }

    #[test]
    fn queue_survives_restart_when_unsent_and_can_be_withdrawn() {
        let d = tempfile::tempdir().unwrap();
        let on = Consent { share_fix_results: true };
        let mut q = Queue::open(d.path()).unwrap();
        q.record(draft("a", Outcome::Worked), &on, 1).unwrap();
        let mut q = Queue::open(d.path()).unwrap();
        assert_eq!(q.pending(), 1);
        q.clear_pending().unwrap();
        assert_eq!(Queue::open(d.path()).unwrap().pending(), 0);
    }

    #[test]
    fn identity_is_stable_and_signatures_verify() {
        let d = tempfile::tempdir().unwrap();
        let a = Identity::load_or_create(d.path()).unwrap();
        let b = Identity::load_or_create(d.path()).unwrap();
        assert_eq!(a.public(), b.public());
        assert_eq!(a.public().len(), 43);
        let r = a.sign("POST", "/v1/report", "{\"x\":1}", 1_700_000_000_000);
        let msg = "1700000000000\nPOST\n/v1/report\n{\"x\":1}".to_string();
        let sig_bytes: Vec<u8> = {
            // decode our own base64url for the check
            let s = r.sig.clone().unwrap();
            let std = s.replace('-', "+").replace('_', "/");
            let pad = "=".repeat((4 - std.len() % 4) % 4);
            decode_std(&format!("{std}{pad}"))
        };
        let sig = Signature::from_slice(&sig_bytes).unwrap();
        assert!(a.key.verifying_key().verify(msg.as_bytes(), &sig).is_ok());
        assert!(a.key.verifying_key().verify(b"other", &sig).is_err());
    }

    fn decode_std(s: &str) -> Vec<u8> {
        const A: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        let (mut buf, mut bits) = (0u32, 0);
        for c in s.chars().filter(|&c| c != '=') {
            buf = (buf << 6) | A.find(c).unwrap() as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buf >> bits) as u8);
                buf &= (1 << bits) - 1;
            }
        }
        out
    }

    #[test]
    fn proof_of_work_meets_the_requested_difficulty() {
        let id = Identity::from_seed([7u8; 32]);
        let nonce = id.proof_of_work(10);
        let h = Sha256::digest(format!("{}:{}", id.public(), nonce).as_bytes());
        assert!(leading_zero_bits(&h) >= 10);
    }

    #[test]
    fn fingerprints_and_hardware_groups_reveal_nothing_specific() {
        assert_eq!(build_fingerprint(100, 5, "1.0"), build_fingerprint(100, 5, " 1.0 "));
        assert_ne!(build_fingerprint(100, 5, "1.0"), build_fingerprint(101, 5, "1.0"));
        assert_eq!(build_fingerprint(1, 2, "3").len(), 16);
        assert_eq!(hw_group("NVIDIA GeForce RTX 4060 Laptop GPU", "Windows 11 Home"), "nvidia-win11");
        assert_eq!(hw_group("AMD Radeon(TM) Graphics", "Windows 10"), "amd-win10");
        assert_eq!(hw_group("Some Unknown Card 9000", "TempleOS"), "other-other");
        assert!(hw_group("x", "y").chars().all(|c| c.is_ascii_lowercase() || c == '-'));
        assert_eq!(round_play_hours(5400), 1.5);
        assert_eq!(round_play_hours(100), 0.0);
    }

    #[test]
    fn history_is_capped_and_pending_indices_stay_right() {
        let d = tempfile::tempdir().unwrap();
        let on = Consent { share_fix_results: true };
        let mut q = Queue::open(d.path()).unwrap();
        for i in 0..(MAX_HISTORY + 5) {
            q.record(Draft { fix_id: format!("fix{i}"), ..draft("x", Outcome::Worked) }, &on, i as u64).unwrap();
        }
        assert_eq!(q.data.history.len(), MAX_HISTORY);
        let id = Identity::from_seed([1u8; 32]);
        let reqs = q.requests(&id, &on, 1);
        assert!(reqs.iter().any(|(_, r)| r.body.contains(&format!("fix{}", MAX_HISTORY + 4))));
        assert!(q.pending() <= MAX_HISTORY);
    }
}
