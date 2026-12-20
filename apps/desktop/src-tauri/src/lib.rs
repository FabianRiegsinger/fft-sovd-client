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

use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, Runtime};

/// Event that opens the Settings window in the frontend.
pub const OPEN_SETTINGS_EVENT: &str = "app://open-settings";
const SETTINGS_MENU_ID: &str = "settings";

/// The standard menu with "Settings…" (Cmd+,) after "About" in the app menu,
/// where macOS users look for it. Other platforms have no menu bar; the
/// frontend opens Settings on Ctrl+, and from the gear button.
fn macos_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::default(app)?;
    let settings = MenuItem::with_id(
        app,
        SETTINGS_MENU_ID,
        "Settings…",
        true,
        Some("CmdOrCtrl+,"),
    )?;
    if let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() {
        app_menu.insert_items(&[&PredefinedMenuItem::separator(app)?, &settings], 1)?;
    }
    Ok(menu)
}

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
        .setup(|app| {
            if cfg!(target_os = "macos") {
                app.set_menu(macos_menu(app.handle())?)?;
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == SETTINGS_MENU_ID {
                let _ = app.emit(OPEN_SETTINGS_EVENT, ());
            }
        })
        .manage(commands::flash::FlashState::default())
        .manage(commands::blocks::BlockSetState::default())
        .invoke_handler(tauri::generate_handler![
            commands::connection::connect,
            commands::connection::disconnect,
            commands::connection::connection_status,
            commands::connection::log_file_path,
            commands::connection::reveal_log_file,
            commands::connection::read_activity,
            commands::entities::compare_snapshot,
            commands::bulk_data::list_bulk_data,
            commands::bulk_data::download_bulk_data,
            commands::bulk_data::upload_bulk_data,
            commands::bulk_data::delete_bulk_data,
            commands::bulk_data::delete_bulk_data_category,
            commands::entities::list_components,
            commands::entities::list_entities,
            commands::entities::entity_details,
            commands::entities::list_data,
            commands::entities::read_data,
            commands::entities::read_values,
            commands::entities::list_faults,
            commands::entities::get_fault,
            commands::entities::clear_faults,
            commands::operations::list_operations,
            commands::operations::start_operation,
            commands::operations::operation_status,
            commands::operations::stop_operation,
            commands::entities::save_snapshot,
            commands::entities::list_children,
            commands::batch::batch_open,
            commands::batch::batch_save,
            commands::batch::batch_start,
            commands::blocks::blocks_open,
            commands::blocks::path_kind,
            commands::flash::flash_start,
            commands::flash::flash_cancel,
            commands::flash::component_software_version,
            commands::flash::package_info,
            commands::updates::list_updates,
            commands::updates::delete_update,
            commands::updates::prune_updates,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::reset_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running fft-sovd-client");
}
