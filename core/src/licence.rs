//! Checks the signed Pro licence the account server issues. Works offline until it expires.

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Licence {
    pub email: String,
    pub device: String,
    /// Seconds since 1970. 0 when the account has never paid.
    pub pro_until: u64,
    pub issued: u64,
    /// The app must fetch a fresh licence after this.
    pub expires: u64,
}

impl Licence {
    pub fn is_pro(&self, now: u64) -> bool {
        now < self.pro_until && now < self.expires
    }
}

/// Token = hex(JSON payload) "." hex(Ed25519 signature of the payload bytes).
pub fn verify(token: &str, public_key_hex: &str, device: &str, now: u64) -> Result<Licence, &'static str> {
    let key: [u8; 32] = unhex(public_key_hex).and_then(|k| k.try_into().ok()).ok_or("bad public key")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| "bad public key")?;
    let (body, sig) = token.split_once('.').ok_or("bad licence")?;
    let body = unhex(body).ok_or("bad licence")?;
    let sig = unhex(sig).and_then(|s| Signature::from_slice(&s).ok()).ok_or("bad licence")?;
    key.verify_strict(&body, &sig).map_err(|_| "licence signature does not match")?;
    let l: Licence = serde_json::from_slice(&body).map_err(|_| "bad licence")?;
    if l.device != device {
        return Err("licence belongs to another PC");
    }
    // A day of slack for slow clocks; further back means the clock was wound back.
    if now + 86_400 < l.issued {
        return Err("PC clock is behind; correct it and reconnect");
    }
    Ok(l)
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn make() -> (String, String) {
        let k = SigningKey::from_bytes(&[7; 32]);
        let body = serde_json::to_vec(&Licence { email: "a@b.c".into(), device: "pc1".into(), pro_until: 2_000_000, issued: 1_000_000, expires: 1_600_000 }).unwrap();
        (format!("{}.{}", hex(&body), hex(&k.sign(&body).to_bytes())), hex(k.verifying_key().as_bytes()))
    }

    #[test]
    fn valid_then_expired() {
        let (t, p) = make();
        let l = verify(&t, &p, "pc1", 1_100_000).unwrap();
        assert!(l.is_pro(1_100_000));
        assert!(!l.is_pro(1_700_000));
    }

    #[test]
    fn rejects_tampering_other_pc_and_rollback() {
        let (t, p) = make();
        let mut bad = t.clone();
        bad.replace_range(4..6, "00");
        assert!(verify(&bad, &p, "pc1", 1_100_000).is_err());
        assert!(verify(&t, &p, "pc2", 1_100_000).is_err());
        assert!(verify(&t, &p, "pc1", 10).is_err());
        assert!(verify("é.00", &p, "pc1", 1_100_000).is_err());
    }
}
