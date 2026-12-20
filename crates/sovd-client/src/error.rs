//! Error type for all client calls.

use std::time::Duration;

use reqwest::StatusCode;

use crate::models::GenericError;

/// Result alias used throughout the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong talking to a SOVD server.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The base URL could not be parsed or cannot carry a path.
    #[error("invalid URL {url:?}: {reason}")]
    InvalidUrl { url: String, reason: String },

    /// The server answered with an error status. `body` holds the SOVD
    /// `GenericError` when the server sent one, `raw` the body text otherwise.
    #[error("SOVD server returned {status}{}", describe(.body.as_deref(), .raw.as_deref()))]
    Status {
        status: StatusCode,
        body: Option<Box<GenericError>>,
        raw: Option<String>,
    },

    /// The request did not finish within the configured timeout.
    #[error("request timed out after {0:?}")]
    Timeout(Duration),

    /// TLS settings that cannot be used (unreadable or invalid PEM).
    #[error("TLS: {0}")]
    Tls(String),

    /// Connection, TLS or other transport failure.
    #[error("transport error: {0}")]
    Transport(#[source] reqwest::Error),

    /// The response body was not the JSON shape this crate expects.
    #[error("could not decode response from {url}: {source}")]
    Decode {
        url: String,
        #[source]
        source: serde_json::Error,
    },

    /// A local file could not be written, e.g. a download target.
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),

    /// The server's `version-info` listed no SOVD version the caller accepts.
    #[error("server offers no matching SOVD version (offered: {offered:?})")]
    NoMatchingVersion { offered: Vec<String> },
}

impl Error {
    /// HTTP status, if the server answered with an error status.
    #[must_use]
    pub fn status(&self) -> Option<StatusCode> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// The SOVD error body, if the server sent one.
    #[must_use]
    pub fn sovd_error(&self) -> Option<&GenericError> {
        match self {
            Self::Status { body, .. } => body.as_deref(),
            _ => None,
        }
    }

    /// `true` for a 404, whether the entity or the resource is missing.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(StatusCode::NOT_FOUND)
    }

    /// `true` when trying again later may succeed: timeouts, connection
    /// failures, `408`, `429` and any `5xx`.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Timeout(_) | Self::Transport(_) => true,
            Self::Status { status, .. } => {
                status.is_server_error()
                    || *status == StatusCode::REQUEST_TIMEOUT
                    || *status == StatusCode::TOO_MANY_REQUESTS
            }
            _ => false,
        }
    }
}

fn describe(body: Option<&GenericError>, raw: Option<&str>) -> String {
    match (body, raw) {
        (Some(e), _) => match &e.vendor_code {
            Some(code) => format!(": {} ({code})", e.message),
            None => format!(": {}", e.message),
        },
        (None, Some(raw)) if !raw.is_empty() => format!(": {raw}"),
        _ => String::new(),
    }
}
