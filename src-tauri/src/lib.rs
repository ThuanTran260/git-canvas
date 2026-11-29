#![forbid(unsafe_code)]

pub mod gh_cli;
pub mod git;
pub mod github;
pub mod models;
pub mod path_guard;
pub mod storage;

/// Entry point for the Tauri v2 desktop runtime.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
