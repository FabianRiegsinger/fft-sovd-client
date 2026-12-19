//! Tokens in the operating system's secret store instead of the settings
//! file: the macOS Keychain, the Secret Service on Linux (GNOME Keyring,
//! `KWallet`), or the Windows Credential Manager. The settings then hold a reference such as `keyring:default`
//! or `keyring:server/lab` in place of the token.
//!
//! Set `FFT_SOVD_NO_KEYRING=1` (or `connection.keyring` to false) to keep
//! tokens in the settings file, e.g. on a headless machine without a
//! Secret Service.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};

/// Service name the entries are stored under.
pub const SERVICE: &str = "fft-sovd-client";
/// Prefix of a token that refers to the secret store.
pub const PREFIX: &str = "keyring:";

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("no secret store on this platform")]
    Unsupported,
    #[error("the token {0} is not in the {store}", store = store_name())]
    Missing(String),
    #[error("{store}: {0}", store = store_name())]
    Store(#[from] keyring_core::Error),
}

/// What people call the secret store here.
#[must_use]
pub fn store_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS Keychain"
    } else if cfg!(windows) {
        "Windows Credential Manager"
    } else {
        "keyring"
    }
}

/// Whether `token` is a reference to the secret store.
#[must_use]
pub fn is_ref(token: &str) -> bool {
    token.starts_with(PREFIX)
}

/// The reference for `account`, e.g. `keyring:default`.
#[must_use]
pub fn reference(account: &str) -> String {
    format!("{PREFIX}{account}")
}

/// Whether the environment allows using the secret store at all.
#[must_use]
pub fn allowed() -> bool {
    std::env::var_os("FFT_SOVD_NO_KEYRING").is_none_or(|v| v.is_empty() || v == "0")
        && cfg!(any(target_os = "macos", target_os = "linux", windows))
}

#[cfg(target_os = "macos")]
fn store() -> Result<Arc<CredentialStore>, SecretError> {
    let s: Arc<CredentialStore> = apple_native_keyring_store::keychain::Store::new()?;
    Ok(s)
}

#[cfg(target_os = "linux")]
fn store() -> Result<Arc<CredentialStore>, SecretError> {
    let s: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new()?;
    Ok(s)
}

#[cfg(windows)]
fn store() -> Result<Arc<CredentialStore>, SecretError> {
    let s: Arc<CredentialStore> = windows_native_keyring_store::Store::new()?;
    Ok(s)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn store() -> Result<Arc<CredentialStore>, SecretError> {
    Err(SecretError::Unsupported)
}

fn entry(account: &str) -> Result<Entry, SecretError> {
    Ok(Entry::new_in_store(&store()?, SERVICE, account)?)
}

/// Stores `secret` for `account` and returns its reference.
///
/// # Errors
/// No secret store, or it refused (locked, no Secret Service running).
pub fn put(account: &str, secret: &str) -> Result<String, SecretError> {
    entry(account)?.set_password(secret)?;
    Ok(reference(account))
}

/// The token itself: `token` unless it is a reference, then the secret it
/// refers to.
///
/// # Errors
/// A reference whose secret cannot be read.
pub fn resolve(token: &str) -> Result<String, SecretError> {
    let Some(account) = token.strip_prefix(PREFIX) else {
        return Ok(token.to_owned());
    };
    match entry(account)?.get_password() {
        Ok(secret) => Ok(secret),
        Err(keyring_core::Error::NoEntry) => Err(SecretError::Missing(token.to_owned())),
        Err(e) => Err(e.into()),
    }
}

/// Deletes the secret a reference points to; plain tokens are ignored.
///
/// # Errors
/// The store refused; a missing entry is not an error.
pub fn forget(token: &str) -> Result<(), SecretError> {
    let Some(account) = token.strip_prefix(PREFIX) else {
        return Ok(());
    };
    match entry(account)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_tokens_pass_through() {
        assert_eq!(resolve("abc").unwrap(), "abc");
        assert!(forget("abc").is_ok());
        assert!(is_ref(&reference("server/lab")));
        assert!(!is_ref("abc"));
    }
}
