/// App commands the ACL knows about. Each one gets an `allow-<command>` permission that must be
/// listed in `capabilities/default.json` before the UI may invoke it.
const APP_COMMANDS: &[&str] = &[
    "commits_preview",
    "commits_execute",
    "commits_undo",
    "commits_history",
    "github_account",
    "github_repos",
    "github_contributions",
    "repo_get_config",
    "repo_save_config",
    "repo_status",
    "repo_init",
    "repo_author",
    "repo_remote",
    "repo_push",
    "pick_repo_folder",
    "show_main_window",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
