#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tauri::webview::PageLoadEvent;
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;

pub mod commands;
pub mod gh_cli;
pub mod git;
pub mod github;
pub mod models;
pub mod path_guard;
pub mod storage;

/// Longest the main window stays hidden when the first page load never reports completion.
const WINDOW_REVEAL_FALLBACK: Duration = Duration::from_secs(3);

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

/// Compares two directories regardless of spelling (`\\?\` prefix, case, short names).
fn is_same_dir(a: &Path, b: &Path) -> bool {
    let key = |p: &Path| {
        let real = path_guard::canonicalize_clean(p).unwrap_or_else(|_| p.to_path_buf());
        path_guard::normalize_for_compare(&real)
    };
    key(a) == key(b)
}

/// Returns the repo-guard roots: `(app_root, extra_roots)`.
///
/// `app_root` is blocked itself (plus the source folders when it is a dev checkout), while every
/// entry of `extra_roots` is blocked together with all of its descendants. A release build can sit
/// anywhere (Documents, the home folder, a drive root), so the exe folder is only blocked itself.
pub(crate) fn resolve_protected_roots(
    is_debug: bool,
    exe_dir: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    storage_dir: &Path,
) -> (PathBuf, Vec<PathBuf>) {
    let app_root = if is_debug {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .or_else(|| exe_dir.clone())
            .unwrap_or_else(|| storage_dir.to_path_buf())
    } else {
        exe_dir
            .clone()
            .or_else(|| resource_dir.clone())
            .unwrap_or_else(|| storage_dir.to_path_buf())
    };

    let mut extra_roots = vec![storage_dir.to_path_buf()];
    // Tauri reports the exe folder as the resource folder on Windows.
    if let Some(dir) = resource_dir {
        if !exe_dir.as_deref().is_some_and(|exe| is_same_dir(exe, &dir)) {
            extra_roots.push(dir);
        }
    }

    (app_root, extra_roots)
}

/// Resolves once the first page load is signalled, or after `timeout` at the latest.
pub(crate) async fn wait_for_page_load_or_timeout(
    page_loaded: &tokio::sync::Notify,
    timeout: Duration,
) {
    let _ = tokio::time::timeout(timeout, page_loaded.notified()).await;
}

/// Reports a failed window call; swallowing it would leave a windowless process without a trace.
fn log_window_failure<E: std::fmt::Display>(
    out: &mut impl std::io::Write,
    action: &str,
    result: Result<(), E>,
) {
    if let Err(err) = result {
        let _ = writeln!(out, "Failed to {action} the main window: {err}");
    }
}

fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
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
        .plugin(
            // The injected link-click script would call an opener command the UI is not granted.
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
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
            let (app_root, extra_roots) = resolve_protected_roots(
                cfg!(debug_assertions),
                exe_dir,
                resource_dir,
                &storage_dir,
            );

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
            let page_loaded = Arc::new(tokio::sync::Notify::new());
            let page_loaded_signal = page_loaded.clone();
            let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &win_cfg)?
                .on_page_load(move |_window, payload| {
                    if payload.event() == PageLoadEvent::Finished {
                        page_loaded_signal.notify_one();
                    }
                })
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

            // The window starts hidden (anti-flash). The UI normally reveals it through
            // `show_main_window`; this covers a bundle that never gets that far.
            tauri::async_runtime::spawn(async move {
                wait_for_page_load_or_timeout(&page_loaded, WINDOW_REVEAL_FALLBACK).await;
                log_window_failure(&mut std::io::stderr(), "show", window.show());
                let _ = window.set_focus();
            });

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
        .run(app_context())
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

    fn guarded_storage(is_debug: bool, exe_dir: &Path, storage_dir: &Path) -> storage::StorageService {
        // On Windows Tauri's resource_dir is the exe directory, spelled as the canonical
        // (`\\?\C:\...`) path of the running binary.
        let resource_dir = std::fs::canonicalize(exe_dir).unwrap_or_else(|_| exe_dir.to_path_buf());
        let (app_root, extra_roots) = resolve_protected_roots(
            is_debug,
            Some(exe_dir.to_path_buf()),
            Some(resource_dir),
            storage_dir,
        );
        storage::StorageService::new(
            storage::StoragePaths {
                config_file: storage_dir.join(".tool-config.json"),
                history_file: storage_dir.join(".tool-history.json"),
                default_repo_path: exe_dir.join("ContributionFiller").join("contribution-repo"),
            },
            app_root,
            extra_roots,
        )
    }

    // Temp dirs under %TEMP% sit in AppData, which the guard blocks on its own.
    fn guard_tempdir() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tmp-lib-tests");
        std::fs::create_dir_all(&base).expect("create tmp-lib-tests dir");
        tempfile::tempdir_in(&base).expect("create tempdir in target/tmp-lib-tests")
    }

    #[test]
    fn exe_dir_descendant_is_allowed_but_exe_dir_itself_is_blocked() {
        let tmp = guard_tempdir();
        let exe_dir = tmp.path().join("Documents");
        let storage_dir = tmp.path().join("app-data");
        std::fs::create_dir_all(&exe_dir).expect("exe dir");
        std::fs::create_dir_all(&storage_dir).expect("storage dir");
        let storage = guarded_storage(false, &exe_dir, &storage_dir);

        assert!(storage.validate_path(&exe_dir.to_string_lossy()).is_err());
        for descendant in [
            r"ContributionFiller\contribution-repo",
            r"docs\repo",
            r"src\my-repo",
        ] {
            let candidate = exe_dir.join(descendant);
            let res = storage.validate_path(&candidate.to_string_lossy());
            assert!(res.is_ok(), "{descendant} must be allowed, got {res:?}");
        }

        // App data stays protected including everything below it.
        assert!(storage.validate_path(&storage_dir.to_string_lossy()).is_err());
        assert!(storage
            .validate_path(&storage_dir.join("nested").to_string_lossy())
            .is_err());
    }

    #[test]
    fn debug_build_still_protects_the_source_checkout() {
        let tmp = guard_tempdir();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace parent");
        let exe_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("debug");
        let storage = guarded_storage(true, &exe_dir, tmp.path());

        for blocked in [
            workspace.to_path_buf(),
            workspace.join("src").join("x"),
            workspace.join("docs"),
            exe_dir.clone(),
            exe_dir.join("repo"),
        ] {
            assert!(
                storage.validate_path(&blocked.to_string_lossy()).is_err(),
                "{blocked:?} must stay blocked in debug builds"
            );
        }
    }

    #[tokio::test]
    async fn window_reveal_waits_no_longer_than_the_fallback_timeout() {
        let never_loaded = tokio::sync::Notify::new();
        let timeout = Duration::from_millis(50);
        let started = std::time::Instant::now();
        tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_page_load_or_timeout(&never_loaded, timeout),
        )
        .await
        .expect("fallback must fire even when the page never loads");
        assert!(started.elapsed() >= timeout);
    }

    #[tokio::test]
    async fn window_reveal_fires_as_soon_as_the_page_loaded() {
        let loaded = tokio::sync::Notify::new();
        // Signalled before anyone waits: the permit must not be lost.
        loaded.notify_one();
        tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_page_load_or_timeout(&loaded, Duration::from_secs(60)),
        )
        .await
        .expect("page load must reveal the window without waiting for the fallback");
    }

    // Source-level check: building the opener plugin for `Wry` inside the test binary makes it
    // fail to load (STATUS_ENTRYPOINT_NOT_FOUND), and its builder exposes no getter.
    #[test]
    fn opener_plugin_does_not_inject_the_link_click_script() {
        let source = include_str!("lib.rs");
        let (production, _) = source
            .split_once("#[cfg(test)]")
            .expect("test module marker");
        let code: String = production
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect();

        assert!(
            code.contains(
                "tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build()"
            ),
            "the opener plugin must be built with open_js_links_on_click(false)"
        );
        assert_eq!(
            code.matches("tauri_plugin_opener::").count(),
            2,
            "expected only the OpenerExt import and that one builder"
        );
    }

    #[test]
    fn window_reveal_failure_is_logged() {
        let mut log = Vec::new();
        log_window_failure(&mut log, "show", Ok::<(), &str>(()));
        assert!(log.is_empty(), "success must stay silent");

        log_window_failure(&mut log, "show", Err::<(), &str>("window is gone"));
        assert_eq!(
            String::from_utf8(log).expect("utf8"),
            "Failed to show the main window: window is gone\n"
        );
    }

    fn registered_command_names() -> Vec<&'static str> {
        let source = include_str!("lib.rs");
        let (_, rest) = source
            .split_once("tauri::generate_handler![")
            .expect("generate_handler! block");
        let (block, _) = rest.split_once(']').expect("end of generate_handler!");
        block
            .split(',')
            .map(str::trim)
            .filter_map(|item| item.strip_prefix("commands::"))
            .collect()
    }

    #[test]
    fn acl_allows_exactly_the_app_commands_on_the_main_window() {
        use tauri::ipc::Origin;

        let mut context = app_context();
        let authority = context.runtime_authority_mut();
        let commands = registered_command_names();
        assert_eq!(commands.len(), 16, "parsed commands: {commands:?}");

        for command in &commands {
            assert!(
                authority
                    .resolve_access(command, "main", "main", &Origin::Local)
                    .is_some(),
                "{command} must be allowed for the main window"
            );
            assert!(
                authority
                    .resolve_access(command, "other", "other", &Origin::Local)
                    .is_none(),
                "{command} must be denied outside the main window"
            );
            let remote = Origin::Remote {
                url: tauri::Url::parse("https://evil.example/").expect("url"),
            };
            assert!(
                authority
                    .resolve_access(command, "main", "main", &remote)
                    .is_none(),
                "{command} must be denied for remote origins"
            );
        }

        for plugin_command in [
            "plugin:app|version",
            "plugin:event|listen",
            "plugin:event|emit",
            "plugin:path|resolve_directory",
            "plugin:window|inner_size",
            "plugin:webview|internal_toggle_devtools",
            "plugin:menu|new",
            "plugin:tray|new",
            "plugin:dialog|open",
            "plugin:opener|open_url",
        ] {
            assert!(
                authority
                    .resolve_access(plugin_command, "main", "main", &Origin::Local)
                    .is_none(),
                "{plugin_command} must not be granted to the UI"
            );
        }
    }

    #[test]
    fn bundle_version_comes_from_package_json() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["version"], "../package.json");

        let package: serde_json::Value =
            serde_json::from_str(include_str!("../../package.json")).expect("package.json");
        assert_eq!(
            package["version"].as_str(),
            Some(app_context().package_info().version.to_string().as_str())
        );
    }
}
