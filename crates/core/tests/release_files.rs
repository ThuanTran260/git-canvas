//! The files a release is made from, held to what the app expects of them.

use std::fs;
use std::path::PathBuf;

use git_canvas_core::update::{setup_file_name, Notes, Version};

fn repository_path(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// release.yml as the shell reads its commands: without comments, continued lines joined.
fn workflow_commands() -> String {
    fs::read_to_string(repository_path(".github/workflows/release.yml"))
        .expect("read release.yml")
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("\\\n", " ")
}

#[test]
fn the_workflow_checks_the_latest_releases_keys_before_publishing() {
    let commands = workflow_commands();
    let at = |command: &str| {
        commands
            .find(command)
            .unwrap_or_else(|| panic!("release.yml lacks: {command}"))
    };
    // Installed apps trust the keys their release was built with, not the keys of this tag.
    let list = at("git cat-file blob FETCH_HEAD:packaging/update-keys.txt > \"$list\"");
    let verify = at("UPDATE_KEYS_FILE=\"$list\" bash packaging/sign-release.sh --verify ");
    let publish = at("gh release create");
    assert!(
        list < verify && verify < publish,
        "release.yml publishes before it checks the latest release's keys"
    );
}

#[test]
fn the_workflow_publishes_the_name_the_app_asks_for() {
    let commands = workflow_commands();
    // Only the files of the release itself count: no pull request runs that step.
    let publish = commands
        .lines()
        .find(|line| line.contains("gh release create"))
        .expect("release.yml creates a release");

    let version = Version::parse("1.2.3").expect("a version");
    let setup = setup_file_name(version).replace("1.2.3", "$VERSION");
    for name in [setup.clone(), format!("{setup}.minisig")] {
        // With its quotes, so that the signature's name does not stand in for the exe's.
        assert!(
            publish.contains(&format!("\"assets/{name}\"")),
            "release.yml does not upload {name}"
        );
    }

    // With the files and without --draft, gh itself keeps the release a draft until every file is
    // up, and deletes it if one fails. A draft of our own, made public by tag afterwards, has
    // neither guard: a second run could publish the incomplete draft of the first.
    assert!(
        !commands.contains("--draft") && !publish.split_whitespace().any(|word| word == "-d"),
        "release.yml makes its own draft"
    );
    assert!(
        !commands.contains("gh release edit"),
        "release.yml edits a release after creating it"
    );
}

/// What stands between `before` and the next `"`.
fn quoted_after<'a>(source: &'a str, before: &str) -> &'a str {
    source
        .split_once(before)
        .and_then(|(_, rest)| rest.split_once('"'))
        .unwrap_or_else(|| panic!("a source lacks: {before}"))
        .0
}

/// The names on which an installed copy and the Setup of a later release must agree, as
/// installer.nsi, main.rs and update_host.rs spell them. Lists those that differ. The product and
/// exe name are not among them: the app knows its installation by the folder alone.
fn differing_names(installer: &str, main: &str, host: &str) -> Vec<&'static str> {
    let mutex = quoted_after(installer, r#"!define APP_MUTEX ""#)
        == quoted_after(main, r#"const SINGLE_INSTANCE_ID: &str = ""#);

    let key = quoted_after(host, r#".open(format!(r""#).strip_suffix("{NAME_SUFFIX}");
    let key = Some(quoted_after(installer, r#"!define REG_KEY ""#)) == key;

    // The app reads what the installer writes, and the next Setup reads it to find the folder.
    let written = quoted_after(installer, r#"WriteRegStr HKCU "${REG_KEY}" ""#);
    let value = written == quoted_after(host, r#".get_string(""#)
        && written == quoted_after(installer, r#"InstallDirRegKey HKCU "${REG_KEY}" ""#);

    // The word the installer looks for on its command line, among those the app passes.
    let switch = quoted_after(installer, r#"${WordFindS} " $0 " " " "E/"#);
    let passed = host
        .split_once("command.args([")
        .and_then(|(_, rest)| rest.split_once("])"))
        .expect("update_host.rs passes arguments to the installer")
        .0;
    let update = passed.contains(&format!("\"{switch}\""));

    [
        ("mutex", mutex),
        ("registry key", key),
        ("registry value", value),
        ("/UPDATE", update),
    ]
    .into_iter()
    .filter_map(|(name, agrees)| (!agrees).then_some(name))
    .collect()
}

fn shared_name_sources() -> [String; 3] {
    [
        "packaging/installer.nsi",
        "crates/desktop/src/main.rs",
        "crates/desktop/src/update_host.rs",
    ]
    .map(|path| fs::read_to_string(repository_path(path)).expect(path))
}

#[test]
fn the_app_and_the_installer_share_their_names() {
    let [installer, main, host] = shared_name_sources();
    assert_eq!(differing_names(&installer, &main, &host), [""; 0]);
}

#[test]
fn a_name_renamed_on_one_side_is_reported() {
    const INSTALLER: usize = 0;
    const MAIN: usize = 1;
    const HOST: usize = 2;
    let sources = shared_name_sources();
    // What the rename changes: the text that follows this, in that source.
    let renames = [
        ("mutex", INSTALLER, r#"!define APP_MUTEX ""#),
        ("mutex", MAIN, r#"const SINGLE_INSTANCE_ID: &str = ""#),
        ("registry key", INSTALLER, r#"!define REG_KEY ""#),
        ("registry key", HOST, r#".open(format!(r""#),
        ("registry value", INSTALLER, r#"InstallDirRegKey HKCU "${REG_KEY}" ""#),
        ("registry value", INSTALLER, r#"WriteRegStr HKCU "${REG_KEY}" ""#),
        ("registry value", HOST, r#".get_string(""#),
        ("/UPDATE", INSTALLER, r#"${WordFindS} " $0 " " " "E/"#),
        ("/UPDATE", HOST, r#""/NCRC", ""#),
    ];
    let mut missed = Vec::new();
    for (name, side, before) in renames {
        let mut renamed = sources.clone();
        assert!(renamed[side].contains(before), "source {side} lacks: {before}");
        renamed[side] = renamed[side].replacen(before, &format!("{before}renamed-"), 1);
        let [installer, main, host] = &renamed;
        let said = differing_names(installer, main, host);
        if said != [name] {
            missed.push(format!("{name}, renamed after `{before}`: said {said:?}"));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn every_release_note_has_both_languages() {
    let mut checked = 0;
    for entry in fs::read_dir(repository_path("docs/releases")).expect("read docs/releases") {
        let path = entry.expect("an entry of docs/releases").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.strip_suffix(".md").and_then(Version::parse).is_none() {
            continue;
        }
        let body = fs::read_to_string(&path).expect("read the release note");
        let notes = Notes::parse(&body);
        assert!(!notes.vi.is_empty(), "{name}: no Vietnamese notes");
        assert!(!notes.en.is_empty(), "{name}: no English notes");
        // A missing part is replaced by the other, which makes the two equal.
        assert_ne!(notes.vi, notes.en, "{name}: one language part is missing");
        // The app shows only so many lines, so long: what is written must arrive whole. It takes
        // every line that is not a heading, with or without a list marker.
        let mut written: Vec<&str> = body
            .lines()
            .filter(|line| !line.starts_with("# ") && !line.starts_with("## "))
            .map(|line| {
                let line = line.trim_start();
                line.strip_prefix("- ")
                    .or_else(|| line.strip_prefix("* "))
                    .unwrap_or(line)
                    .trim()
            })
            .filter(|line| !line.is_empty())
            .collect();
        let mut shown: Vec<&str> = notes
            .vi
            .iter()
            .chain(&notes.en)
            .map(String::as_str)
            .collect();
        written.sort_unstable();
        shown.sort_unstable();
        assert_eq!(shown, written, "{name}: the app cuts or drops a line");
        checked += 1;
    }
    assert!(checked > 0, "docs/releases holds no X.Y.Z.md");
}
