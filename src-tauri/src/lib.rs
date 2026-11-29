#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_opener::OpenerExt;

pub mod commands;
pub mod gh_cli;
pub mod git;
pub mod github;
pub mod models;
pub mod path_guard;
pub mod storage;

/// Shared backend state injected into all Tauri IPC command handlers.
pub struct AppState {
    pub storage: storage::StorageService,
    pub gh: gh_cli::GhService,
    pub http_client: reqwest::Client,
    pub repo_mutex: Arc<tokio::sync::Mutex<()>>,
}

/// Locks WebView navigation strictly to Tauri internal origins (plus Vite dev server in debug builds).
pub fn is_allowed_app_url(url: &tauri::Url, is_debug: bool) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }

    let Some(host) = url.host_str() else {
        return false;
    };

    match url.scheme() {
        "tauri" => host.eq_ignore_ascii_case("localhost") && url.port().is_none(),
        "http" | "https" => {
            if host.eq_ignore_ascii_case("tauri.localhost") && url.port().is_none() {
                return true;
            }
            is_debug
                && url.scheme() == "http"
                && (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
                && url.port() == Some(5173)
        }
        _ => false,
    }
}

/// Allows opening external browser URLs strictly for HTTPS `github.com` / `docs.github.com` without creds or custom ports.
pub fn is_allowed_external_url(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(url.host_str(), Some("github.com" | "docs.github.com"))
}

pub(crate) fn resolve_storage_dir(app_data_dir: &Path, is_debug: bool) -> PathBuf {
    if !is_debug {
        return app_data_dir.to_path_buf();
    }
    match (
        app_data_dir.parent(),
        app_data_dir.file_name().and_then(|n| n.to_str()),
    ) {
        (Some(parent), Some(dir_name)) if !dir_name.is_empty() => {
            parent.join(format!("{dir_name}-dev"))
        }
        _ => app_data_dir.join("dev"),
    }
}

/// Entry point for the Tauri v2 desktop runtime.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let storage_dir = resolve_storage_dir(&app_data_dir, cfg!(debug_assertions));
            std::fs::create_dir_all(&storage_dir)?;

            let default_repo_path = app
                .path()
                .document_dir()
                .or_else(|_| app.path().home_dir().map(|h| h.join("Documents")))
                .unwrap_or_else(|_| std::env::temp_dir())
                .join("ContributionFiller")
                .join("contribution-repo");

            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf));
            let resource_dir = app.path().resource_dir().ok();
            let app_root = if cfg!(debug_assertions) {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .map(Path::to_path_buf)
                    .or_else(|| std::env::current_dir().ok())
                    .or_else(|| exe_dir.clone())
                    .unwrap_or_else(|| storage_dir.clone())
            } else {
                exe_dir
                    .clone()
                    .or_else(|| resource_dir.clone())
                    .unwrap_or_else(|| storage_dir.clone())
            };

            let mut extra_roots = vec![storage_dir.clone()];
            if let Some(dir) = exe_dir {
                extra_roots.push(dir);
            }
            if let Some(dir) = resource_dir {
                extra_roots.push(dir);
            }

            let storage = storage::StorageService::new(
                storage::StoragePaths {
                    config_file: storage_dir.join(".tool-config.json"),
                    history_file: storage_dir.join(".tool-history.json"),
                    default_repo_path,
                },
                app_root,
                extra_roots,
            );

            let http_client = github::build_http_client().map_err(std::io::Error::other)?;

            app.manage(AppState {
                storage,
                gh: gh_cli::GhService::new(),
                http_client,
                repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
            });

            let win_cfg = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or_else(|| std::io::Error::other("Missing main window configuration"))?;

            let app_handle = app.handle().clone();
            tauri::WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?
                .on_navigation(|url| is_allowed_app_url(url, cfg!(debug_assertions)))
                .on_new_window(move |url, _features| {
                    if is_allowed_external_url(&url) {
                        let opener_handle = app_handle.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = opener_handle.opener().open_url(url.as_str(), None::<&str>);
                        });
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                .build()?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::commits_preview,
            commands::commits_execute,
            commands::commits_undo,
            commands::commits_history,
            commands::github_account,
            commands::github_repos,
            commands::github_contributions,
            commands::repo_get_config,
            commands::repo_save_config,
            commands::repo_status,
            commands::repo_init,
            commands::repo_author,
            commands::repo_remote,
            commands::repo_push,
            commands::pick_repo_folder,
            commands::show_main_window,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_is_allowed_app_url() {
        let parse = |s: &str| tauri::Url::parse(s).expect("valid url");

        // Release mode
        assert!(is_allowed_app_url(&parse("http://tauri.localhost/"), false));
        assert!(is_allowed_app_url(&parse("https://tauri.localhost/"), false));
        assert!(is_allowed_app_url(
            &parse("https://tauri.localhost/index.html?x=1"),
            false
        ));
        assert!(is_allowed_app_url(&parse("tauri://localhost/"), false));
        assert!(is_allowed_app_url(
            &parse("tauri://localhost/assets/app.js"),
            false
        ));

        assert!(!is_allowed_app_url(
            &parse("http://127.0.0.1:5173/"),
            false
        ));
        assert!(!is_allowed_app_url(&parse("http://localhost:5173/"), false));
        assert!(!is_allowed_app_url(&parse("https://github.com/"), false));
        assert!(!is_allowed_app_url(&parse("file:///C:/foo"), false));
        assert!(!is_allowed_app_url(
            &parse("http://tauri.localhost:8080/"),
            false
        ));
        assert!(!is_allowed_app_url(
            &parse("https://user:pass@tauri.localhost/"),
            false
        ));
        assert!(!is_allowed_app_url(&parse("http://evil.localhost/"), false));
        assert!(!is_allowed_app_url(&parse("javascript:alert(1)"), false));

        // Debug mode
        assert!(is_allowed_app_url(&parse("http://tauri.localhost/"), true));
        assert!(is_allowed_app_url(&parse("https://tauri.localhost/"), true));
        assert!(is_allowed_app_url(&parse("tauri://localhost/"), true));
        assert!(is_allowed_app_url(&parse("http://127.0.0.1:5173/"), true));
        assert!(is_allowed_app_url(&parse("http://localhost:5173/"), true));

        assert!(!is_allowed_app_url(
            &parse("http://127.0.0.1:3001/"),
            true
        ));
        assert!(!is_allowed_app_url(
            &parse("http://localhost:3001/"),
            true
        ));
        assert!(!is_allowed_app_url(
            &parse("https://127.0.0.1:5173/"),
            true
        ));
        assert!(!is_allowed_app_url(&parse("https://evil.com/"), true));
        assert!(!is_allowed_app_url(&parse("file:///C:/foo"), true));
        assert!(!is_allowed_app_url(
            &parse("http://user:pass@127.0.0.1:5173/"),
            true
        ));
    }

    #[test]
    fn test_is_allowed_external_url() {
        let parse = |s: &str| tauri::Url::parse(s).expect("valid url");

        assert!(is_allowed_external_url(&parse(
            "https://github.com/owner/repo"
        )));
        assert!(is_allowed_external_url(&parse(
            "https://docs.github.com/en/get-started/quickstart"
        )));

        assert!(!is_allowed_external_url(&parse(
            "http://github.com/owner/repo"
        )));
        assert!(!is_allowed_external_url(&parse(
            "https://github.com:8443/owner/repo"
        )));
        assert!(!is_allowed_external_url(&parse(
            "https://user:pass@github.com/owner/repo"
        )));
        assert!(!is_allowed_external_url(&parse(
            "https://user@github.com/owner/repo"
        )));
        assert!(!is_allowed_external_url(&parse("https://evil.com/")));
        assert!(!is_allowed_external_url(&parse(
            "https://sub.github.com/owner/repo"
        )));
        assert!(!is_allowed_external_url(&parse("file:///C:/foo")));
        assert!(!is_allowed_external_url(&parse("javascript:alert(1)")));
    }

    #[test]
    fn test_resolve_storage_dir_dev_isolation() {
        let base = PathBuf::from(r"C:\Users\Admin\AppData\Roaming\com.thuantran.github-contribution-filler");
        assert_eq!(resolve_storage_dir(&base, false), base);
        assert_eq!(
            resolve_storage_dir(&base, true),
            PathBuf::from(r"C:\Users\Admin\AppData\Roaming\com.thuantran.github-contribution-filler-dev")
        );
    }
}
