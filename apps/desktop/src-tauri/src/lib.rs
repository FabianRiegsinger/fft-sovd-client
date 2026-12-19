//! Tauri shell for fft-sovd-client.
//!
//! Conventions for adding features:
//! - Commands live in `commands/<area>.rs`, are `async`, return
//!   `Result<T, CommandError>` and are registered in [`run`].
//! - Long-running work reports progress with events named
//!   `sovd://<area>/<event>` (e.g. `sovd://updates/progress`).
//! - Shared state is [`state::AppState`], held in Tauri's managed state.

mod commands;
mod error;
mod state;

/// Starts the desktop app.
///
/// # Panics
/// If the Tauri runtime fails to start, there is nothing to recover to.
#[allow(clippy::expect_used)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state::AppState::default())
        .manage(commands::flash::FlashState::default())
        .invoke_handler(tauri::generate_handler![
            commands::connection::connect,
            commands::connection::disconnect,
            commands::connection::connection_status,
            commands::connection::log_file_path,
            commands::connection::reveal_log_file,
            commands::entities::list_components,
            commands::entities::list_entities,
            commands::entities::entity_details,
            commands::entities::list_data,
            commands::entities::read_data,
            commands::entities::list_faults,
            commands::entities::get_fault,
            commands::flash::flash_start,
            commands::flash::flash_cancel,
            commands::flash::component_software_version,
        ])
        .run(tauri::generate_context!())
        .expect("error while running fft-sovd-client");
}
