//! Prova 1: lê, por uma cópia, o banco deixado pelo aplicativo anterior.

mod old_db;

use old_db::{DatabaseInfo, DeckSummary};
use tauri::{AppHandle, Manager};

fn data_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_decks(app: AppHandle) -> Result<Vec<DeckSummary>, String> {
    old_db::list_decks(&data_dir(&app)?)
}

#[tauri::command]
fn database_info(app: AppHandle) -> Result<DatabaseInfo, String> {
    old_db::database_info(&data_dir(&app)?)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![list_decks, database_info])
        .run(tauri::generate_context!())
        .expect("o Tauri não iniciou");
}
