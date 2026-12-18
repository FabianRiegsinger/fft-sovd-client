use sovd_client::SovdClient;
use tokio::sync::RwLock;

use crate::error::{CommandError, CommandResult};

#[derive(Default)]
pub struct AppState {
    client: RwLock<Option<SovdClient>>,
}

impl AppState {
    pub async fn set_client(&self, client: Option<SovdClient>) {
        *self.client.write().await = client;
    }

    /// Clone of the connected client; cheap because `SovdClient` is a handle.
    pub async fn client(&self) -> CommandResult<SovdClient> {
        self.client
            .read()
            .await
            .clone()
            .ok_or(CommandError::NotConnected)
    }

    pub async fn is_connected(&self) -> bool {
        self.client.read().await.is_some()
    }
}
