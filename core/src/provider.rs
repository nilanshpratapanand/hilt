//! What a mod source must supply. No network provider is implemented yet.

use serde::{Deserialize, Serialize};

use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageMeta {
    pub provider: String,
    pub id: String,
    pub version: String,
    pub source_url: String,
    pub sha256: Option<String>,
    pub dependencies: Vec<String>,
}

pub trait Provider {
    fn name(&self) -> &'static str;
    /// The only hosts that may ever receive this provider's credentials.
    fn credential_hosts(&self) -> &'static [&'static str];
    fn lookup(&self, id: &str) -> Result<PackageMeta>;
}

/// True only for HTTPS to an exactly listed host, with no user info or port tricks.
pub fn may_send_credentials(provider: &dyn Provider, url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    provider.credential_hosts().iter().any(|h| authority.eq_ignore_ascii_case(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Provider for Fake {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn credential_hosts(&self) -> &'static [&'static str] {
            &["api.example.com"]
        }
        fn lookup(&self, _: &str) -> Result<PackageMeta> {
            Err(crate::Error::msg("none"))
        }
    }

    #[test]
    fn credentials_stay_on_listed_hosts() {
        assert!(may_send_credentials(&Fake, "https://API.example.com/v1?x=1"));
        for url in [
            "http://api.example.com/",
            "https://api.example.com.evil.net/",
            "https://api.example.com@evil.net/",
            "https://evil.net/?u=https://api.example.com",
            "https://api.example.com:8443/",
        ] {
            assert!(!may_send_credentials(&Fake, url), "{url}");
        }
    }
}
