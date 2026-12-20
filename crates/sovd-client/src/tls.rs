//! TLS settings for servers that use a private CA or want a client
//! certificate (mutual TLS), as diagnostic gateways often do.

use crate::{Error, Result};

/// How to set up TLS. The default trusts the platform's usual roots (the
/// Mozilla set bundled with rustls) and sends no client certificate.
#[derive(Debug, Clone, Default)]
pub struct TlsOptions {
    /// Extra CA certificates (PEM, one or more) to trust.
    pub ca_pem: Option<Vec<u8>>,
    /// Client certificate chain and its private key, both PEM, in one buffer.
    pub identity_pem: Option<Vec<u8>>,
    /// Trust only `ca_pem`, not the built-in roots. Pins the server to a
    /// private CA.
    pub custom_ca_only: bool,
}

fn tls_err(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Tls(format!("{what}: {e}"))
}

impl TlsOptions {
    /// Reads the PEM files. Empty paths are skipped. `key` may be empty when
    /// `cert` holds the key too.
    ///
    /// # Errors
    /// [`Error::Tls`] when a file cannot be read, or `custom_ca_only` is set
    /// without a CA.
    pub fn from_files(ca: &str, cert: &str, key: &str, custom_ca_only: bool) -> Result<Self> {
        let read = |p: &str, what: &str| -> Result<Option<Vec<u8>>> {
            let p = p.trim();
            if p.is_empty() {
                return Ok(None);
            }
            std::fs::read(p)
                .map(Some)
                .map_err(|e| tls_err(&format!("{what} {p}"), e))
        };
        let ca_pem = read(ca, "CA certificate")?;
        let identity_pem = match (read(cert, "client certificate")?, read(key, "client key")?) {
            (Some(mut c), Some(k)) => {
                c.push(b'\n');
                c.extend_from_slice(&k);
                Some(c)
            }
            (Some(c), None) => Some(c),
            (None, Some(_)) => {
                return Err(Error::Tls("a client key needs a client certificate".into()))
            }
            (None, None) => None,
        };
        if custom_ca_only && ca_pem.is_none() {
            return Err(Error::Tls(
                "trusting only a custom CA needs a CA certificate".into(),
            ));
        }
        Ok(Self {
            ca_pem,
            identity_pem,
            custom_ca_only,
        })
    }

    /// Nothing differs from the defaults.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.ca_pem.is_none() && self.identity_pem.is_none() && !self.custom_ca_only
    }

    /// An HTTP client with these settings.
    ///
    /// # Errors
    /// [`Error::Tls`] for PEM data that does not parse.
    pub fn http_client(&self) -> Result<reqwest::Client> {
        let mut b = reqwest::Client::builder().use_rustls_tls();
        if let Some(pem) = &self.ca_pem {
            let certs = reqwest::Certificate::from_pem_bundle(pem)
                .map_err(|e| tls_err("CA certificate", e))?;
            if certs.is_empty() {
                return Err(Error::Tls(
                    "CA certificate: no certificate in the file".into(),
                ));
            }
            for c in certs {
                b = b.add_root_certificate(c);
            }
        }
        if self.custom_ca_only {
            b = b.tls_built_in_root_certs(false);
        }
        if let Some(pem) = &self.identity_pem {
            let id = reqwest::Identity::from_pem(pem)
                .map_err(|e| tls_err("client certificate/key", e))?;
            b = b.identity(id);
        }
        b.build().map_err(|e| tls_err("TLS setup", e))
    }
}

/// `true` when a token would travel unencrypted: plain `http` to a host
/// other than this machine.
#[must_use]
pub fn token_in_clear(url: &str, has_token: bool) -> bool {
    if !has_token {
        return false;
    }
    let Ok(u) = url::Url::parse(url.trim()) else {
        return false;
    };
    if u.scheme() != "http" {
        return false;
    }
    match u.host() {
        Some(url::Host::Domain(d)) => !d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => !ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => !ip.is_loopback(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_token_detection() {
        assert!(token_in_clear("http://10.0.0.5:7690/sovd", true));
        assert!(token_in_clear("http://gateway.local/sovd", true));
        assert!(!token_in_clear("http://10.0.0.5:7690/sovd", false));
        assert!(!token_in_clear("https://10.0.0.5/sovd", true));
        assert!(!token_in_clear("http://127.0.0.1:7690/sovd", true));
        assert!(!token_in_clear("http://localhost:7690/sovd", true));
        assert!(!token_in_clear("http://[::1]:7690/sovd", true));
    }

    #[test]
    fn defaults_build_and_bad_pem_fails() {
        assert!(TlsOptions::default().is_default());
        assert!(TlsOptions::default().http_client().is_ok());
        let bad = TlsOptions {
            ca_pem: Some(b"not a cert".to_vec()),
            ..TlsOptions::default()
        };
        assert!(matches!(bad.http_client(), Err(Error::Tls(_))));
        assert!(TlsOptions::from_files("", "", "", true).is_err());
        assert!(TlsOptions::from_files("", "", "/x.key", false).is_err());
        assert!(TlsOptions::from_files("/no/such/ca.pem", "", "", false).is_err());
    }
}

#[cfg(test)]
mod pem_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn accepts_generated_ca_and_client_identity() {
        let ca = rcgen::generate_simple_self_signed(vec!["sovd-ca".into()]).unwrap();
        let client = rcgen::generate_simple_self_signed(vec!["tester".into()]).unwrap();
        let dir = std::env::temp_dir().join(format!("fft-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(p("ca.pem"), ca.cert.pem()).unwrap();
        std::fs::write(p("client.pem"), client.cert.pem()).unwrap();
        std::fs::write(p("client.key"), client.signing_key.serialize_pem()).unwrap();
        let opts =
            TlsOptions::from_files(&p("ca.pem"), &p("client.pem"), &p("client.key"), true).unwrap();
        assert!(!opts.is_default());
        opts.http_client().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
