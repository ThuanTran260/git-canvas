//! Texts that come from outside, each holding what ends the text shaper, taken the way the app
//! takes them and laid out in every step: a folder and what git says of it, the saved settings,
//! replies of `gh` and the network, and errors. What a person types or pastes is not here.
//!
//! A panic of the shaper poisons the font system of the whole process: after one failure here
//! other tests of this program fail too. The first one that failed names the source.

use std::path::Path;
use std::sync::Arc;

use git_canvas_core::browse::patch::unsafe_to_draw;
use git_canvas_core::models::{
    CommitEntryInput, ConfigAndStatusResponse, GitHubRepoSummary, PickFolderResponse,
};
use git_canvas_core::services::{
    commits_preview_service, repo_get_config_service, repo_init_service, repo_save_config_service,
    validate_picked_folder_path, AppServices,
};
use git_canvas_core::workflow::StepId;
use iced::Size;

use crate::app::tests::{gh_account, sample_config_and_status, synced_ready_app, tick_frames};
use crate::app::{App, Message};
use crate::ui_audit_tests::measure_and_audit;
use crate::views::steps::step_repo::RepoPickOption;
use crate::views::update_card::test_support::services_in;

/// Two paragraphs of different direction that iced takes for one line.
const HOSTILE: &str = "ab\u{2029}\u{5d0}\u{5d1}";
/// The same with a space where the separator was.
const CLEANED: &str = "ab \u{5d0}\u{5d1}";

/// Lays out every step and returns the texts that were drawn.
fn draw_every_step(app: &mut App) -> Vec<String> {
    let steps = [StepId::Sync, StepId::Repo, StepId::Paint, StepId::Commits, StepId::Push];
    let mut drawn = Vec::new();
    for step in steps {
        let _ = app.update(Message::SelectStep(step));
        tick_frames(app, 60);
        let (_, seen, _) = measure_and_audit(app.view(), Size::new(1360.0, 860.0), "outside");
        drawn.extend(seen.texts.into_iter().map(|(_, text)| text));
    }
    drawn
}

/// Under `target`: the system's own temporary folder is one the app refuses.
fn folder() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp-shaper");
    std::fs::create_dir_all(&base).expect("base");
    // So is the `\\?\` form that `canonicalize` gives.
    let base = base.canonicalize().expect("base").to_string_lossy().into_owned();
    tempfile::tempdir_in(base.trim_start_matches(r"\\?\")).expect("folder")
}

type Folders = (tempfile::TempDir, tempfile::TempDir);

fn block_on<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(work)
}

/// A booted app that has `loaded` as its settings, past the boot screen.
fn app_with(services: &Arc<AppServices>, loaded: Result<ConfigAndStatusResponse, String>) -> App {
    let (mut app, _) = App::boot(Arc::clone(services));
    let _ = app.update(Message::RepoConfigLoaded(loaded));
    let _ = app.update(Message::AccountStatusLoaded(gh_account(None)));
    tick_frames(&mut app, 25);
    app
}

/// A repository whose `.git` says `head` and `config`, bound as step 2 binds it.
fn bound(head: &str, config: &str) -> (Folders, Arc<AppServices>, ConfigAndStatusResponse) {
    // The app's own folder is one it refuses, so the repository has another.
    let (state, work) = (folder(), folder());
    let services = services_in(state.path());
    let path = work.path().join("repo");
    let typed = path.to_string_lossy().into_owned();
    let reply = block_on(async {
        repo_init_service(&services, Some(typed.clone())).await.expect("init");
        std::fs::write(path.join(".git/HEAD"), format!("ref: refs/heads/{head}\n")).expect("HEAD");
        let kept = std::fs::read_to_string(path.join(".git/config")).expect("config");
        std::fs::write(path.join(".git/config"), kept + config).expect("config");
        repo_save_config_service(&services, Some(typed), None, None, None, None)
            .await
            .expect("bound")
    });
    ((state, work), services, reply)
}

/// The branch, the author and the origin, when the folder is bound and at the next start.
#[test]
fn texts_of_a_bound_folder_are_drawn() {
    let config = format!(
        "[user]\n\tname = {HOSTILE}\n\temail = {HOSTILE}\n[remote \"origin\"]\n\turl = {HOSTILE}\n"
    );
    let (_folders, services, reply) = bound(HOSTILE, &config);
    let mut app = app_with(&services, Ok(sample_config_and_status(r"E:\Repo", 0)));
    let _ = app.update(Message::RepoConfigUpdated(Ok(reply)));
    let drawn = draw_every_step(&mut app);
    assert!(drawn.iter().any(|text| text.contains(CLEANED)), "the branch is drawn");

    // Nothing of the first run is left but its files.
    let mut next = app_with(&services, block_on(repo_get_config_service(&services)));
    let drawn = draw_every_step(&mut next);
    assert!(drawn.iter().any(|text| text.contains(CLEANED)), "the branch is drawn again");
}

/// The warning names the key.
#[test]
fn a_refused_config_key_is_drawn() {
    let (_folders, services, reply) = bound("main", &format!("[a \"{HOSTILE}\"]\n\tb = c\n"));
    assert!(reply.status.unsafe_config_key.is_some(), "refused");
    let mut app = app_with(&services, Ok(sample_config_and_status(r"E:\Repo", 0)));
    let _ = app.update(Message::RepoConfigUpdated(Ok(reply)));
    let drawn = draw_every_step(&mut app);
    assert!(drawn.iter().any(|text| text.contains(CLEANED)), "the key is drawn");
}

/// The folder window gives a name that the path field of step 2 would show.
#[test]
fn a_picked_folder_with_such_a_name_is_refused() {
    let parent = folder();
    let chosen = parent.path().join(HOSTILE);
    std::fs::create_dir(&chosen).expect("folder");
    let state = folder();
    let services = services_in(state.path());
    let mut app = synced_ready_app();
    let reply = validate_picked_folder_path(&services.storage, Some(chosen));
    assert_eq!(reply.path, None);
    assert!(reply.error.as_deref().is_some_and(|said| said.contains("ký tự điều khiển")));
    let _ = app.update(Message::FolderPicked(reply));
    assert_eq!(app.repo_path_draft, None);
    draw_every_step(&mut app);
}

#[test]
fn saved_settings_with_such_texts_are_drawn() {
    let state = folder();
    // JSON takes the separator as it is, and reads the `\n` as a line break.
    let saved = format!(
        r#"{{"githubUsername":"{HOSTILE}","messageTemplates":["{HOSTILE}","two\nlines {{date}}"]}}"#
    );
    std::fs::write(state.path().join(".tool-config.json"), saved).expect("settings");
    let services = services_in(state.path());
    let loaded = block_on(repo_get_config_service(&services)).expect("loaded");
    assert_eq!(loaded.config.github_username, CLEANED);
    assert_eq!(loaded.config.message_templates, [CLEANED, "two lines {date}"]);

    let mut app = app_with(&services, Ok(loaded));
    let _ = app.update(Message::ToggleScheduleSettings);
    draw_every_step(&mut app);

    // The preview takes its messages from the saved templates.
    let day = CommitEntryInput { date: "2026-01-02".to_string(), count: 8 };
    let preview = block_on(commits_preview_service(&services, vec![day], None, None, None));
    app.preview = Some(preview.expect("preview"));
    draw_every_step(&mut app);
}

/// Words of git, `gh`, the network and Windows, in every reply that can carry them.
#[test]
fn errors_of_replies_are_drawn() {
    type Reply = fn(String) -> Message;
    let replies: [(&str, Reply); 11] = [
        ("settings", |text| Message::RepoConfigLoaded(Err(text))),
        ("repository", |text| Message::RepoConfigUpdated(Err(text))),
        ("status", |text| Message::RepoStatusUpdated(Err(text))),
        ("schedule", |text| Message::ScheduleSaved(Err(text))),
        ("preview", |text| Message::PreviewCompleted(Err(text))),
        ("create", |text| Message::ExecuteCommitsCompleted(Err(text))),
        ("undo", |text| Message::UndoCommitsCompleted(Err(text))),
        ("push", |text| Message::PushCompleted(Err(text))),
        ("fetch", |text| Message::SyncCompleted(Err(text))),
        ("licenses", |text| Message::LicensesShown(Err(text))),
        ("folder window", |text| {
            Message::FolderPicked(PickFolderResponse { path: None, error: Some(text) })
        }),
    ];
    for (name, reply) in replies {
        let mut app = synced_ready_app();
        println!("{name}");
        let _ = app.update(reply(HOSTILE.to_string()));
        let drawn = draw_every_step(&mut app);
        // Words of the licenses come inside a sentence, so the text is looked for, not compared.
        assert!(drawn.iter().all(|text| !text.contains(unsafe_to_draw)), "{name}");
    }
}

/// The name and the addresses of the account fill the author fields, so their direction marks,
/// which the shaper takes, stay.
#[test]
fn direction_marks_of_the_account_name_and_addresses_stay() {
    const MARKED: &str = "\u{200f}\u{5d0}\u{5d1}\u{200e} a";
    let mut app = synced_ready_app();
    let mut account = gh_account(Some("octo"));
    account.name = Some(MARKED.to_string());
    account.noreply_email = Some(MARKED.to_string());
    account.verified_emails = vec![MARKED.to_string()];
    let _ = app.update(Message::AccountStatusLoaded(account));

    let account = app.account_status.clone().expect("account");
    assert_eq!(account.name.as_deref(), Some(MARKED));
    assert_eq!(account.noreply_email.as_deref(), Some(MARKED));
    assert_eq!(account.verified_emails, [MARKED]);
    draw_every_step(&mut app);
}

/// The account and its repositories, whose texts also go into fields.
#[test]
fn texts_of_the_account_and_its_repositories_are_drawn() {
    let mut app = synced_ready_app();
    let mut account = gh_account(Some(HOSTILE));
    account.name = Some(HOSTILE.to_string());
    account.noreply_email = Some(HOSTILE.to_string());
    account.verified_emails = vec![HOSTILE.to_string()];
    account.error = Some(HOSTILE.to_string());
    let _ = app.update(Message::AccountStatusLoaded(account));
    let _ = app.update(Message::StartEditOrigin);
    let listed = GitHubRepoSummary {
        full_name: HOSTILE.to_string(),
        name: HOSTILE.to_string(),
        private: false,
        default_branch: HOSTILE.to_string(),
        html_url: "https://github.com/me/r".to_string(),
        clone_url: HOSTILE.to_string(),
        updated_at: String::new(),
    };
    let _ = app.update(Message::ReposLoaded(app.repos_seq, Ok(vec![listed])));

    let account = app.account_status.clone().expect("account");
    let kept = [&account.login, &account.name, &account.noreply_email, &account.error];
    assert_eq!(kept.map(|text| text.as_deref()), [Some(CLEANED); 4]);
    assert_eq!(account.verified_emails, [CLEANED]);
    let repo = app.repos[0].clone();
    assert_eq!(
        [&repo.full_name, &repo.name, &repo.default_branch, &repo.clone_url],
        [CLEANED; 4]
    );
    draw_every_step(&mut app);

    // Picked from the list, and the noreply address taken: both fill fields.
    let _ = app.update(Message::SelectGhRepo(RepoPickOption {
        full_name: repo.full_name,
        private: repo.private,
        clone_url: repo.clone_url,
    }));
    let _ = app.update(Message::AuthorNameInput(String::new()));
    let _ = app.update(Message::UseNoreplyEmail(account.noreply_email.expect("noreply")));
    draw_every_step(&mut app);

    // The list could not be loaded.
    let _ = app.update(Message::StartEditOrigin);
    let _ = app.update(Message::ReposLoaded(app.repos_seq, Err(HOSTILE.to_string())));
    let drawn = draw_every_step(&mut app);
    assert!(drawn.iter().any(|text| text == CLEANED), "the error is drawn");
}

/// Only the separators end the shaper, so a folder name may keep a direction mark.
#[test]
fn direction_marks_do_not_end_the_shaper() {
    let marks = "\u{61c}\u{200e}\u{200f}\u{2028}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\
                 \u{2066}\u{2067}\u{2068}\u{2069}";
    for mark in marks.chars() {
        let between = format!("a{mark}\u{5d0}");
        let before = format!("\u{5d0}{mark}a");
        for words in [between, before, format!("{mark}\u{5d0}{mark}a{mark}")] {
            let words = iced::widget::text(words);
            let _ = measure_and_audit::<()>(words.into(), Size::new(400.0, 100.0), "mark");
        }
    }
}

/// Fails when the library is mended: the filters then have nothing left to guard against.
#[test]
#[ignore = "ends the text shaper of the whole process"]
fn the_text_shaper_still_ends_on_a_paragraph_separator_between_directions() {
    let shape = |words: &str| {
        let words = iced::widget::text(words.to_string());
        measure_and_audit::<()>(words.into(), Size::new(400.0, 100.0), "text").1.texts.len()
    };
    assert_eq!(shape(CLEANED), 1);
    assert_eq!(shape("a\u{2029}b"), 1, "one direction only");
    assert!(std::panic::catch_unwind(|| shape(HOSTILE)).is_err(), "the library has been mended");
}
