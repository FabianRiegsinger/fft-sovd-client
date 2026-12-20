use serde::Serialize;

/// Error returned by every Tauri command. Serialises as `{ kind, message }`
/// so the frontend can branch on `kind` and show `message`.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum CommandError {
    #[error("not connected to a SOVD server")]
    NotConnected,
    #[error("{0}")]
    Sovd(String),
}

impl CommandError {
    /// Any other error, by its message.
    #[allow(clippy::needless_pass_by_value)] // used as map_err(CommandError::other)
    pub fn other(e: impl std::fmt::Display) -> Self {
        Self::Sovd(e.to_string())
    }
}

impl From<sovd_client::Error> for CommandError {
    fn from(e: sovd_client::Error) -> Self {
        Self::Sovd(e.to_string())
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_kind_and_message() {
        let v = serde_json::to_value(CommandError::Sovd("boom".into())).unwrap();
        assert_eq!(v, serde_json::json!({ "kind": "sovd", "message": "boom" }));
        let v = serde_json::to_value(CommandError::NotConnected).unwrap();
        assert_eq!(v, serde_json::json!({ "kind": "not_connected" }));
    }
}
