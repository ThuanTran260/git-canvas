//! The files a release is made from, held to what the app expects of them.

use std::fs;
use std::path::PathBuf;

use git_canvas_core::update::{setup_file_name, Notes, Version};

fn repository_path(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

#[test]
fn the_workflow_publishes_the_name_the_app_asks_for() {
    let workflow = fs::read_to_string(repository_path(".github/workflows/release.yml"))
        .expect("read release.yml");
    // Only the file list of the release counts: no pull request runs that step.
    let uploaded = workflow
        .split_once("gh release create")
        .and_then(|(_, rest)| rest.split_once("gh release edit"))
        .map(|(files, _)| files)
        .expect("release.yml creates a release, then makes it public");

    let version = Version::parse("1.2.3").expect("a version");
    let setup = setup_file_name(version).replace("1.2.3", "$VERSION");
    for name in [setup.clone(), format!("{setup}.minisig")] {
        // With its quotes, so that the signature's name does not stand in for the exe's.
        assert!(
            uploaded.contains(&format!("\"assets/{name}\"")),
            "release.yml does not upload {name}"
        );
    }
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
        // The app shows only so many lines, so long: what is written must arrive whole.
        for line in body.lines().filter_map(|line| line.trim().strip_prefix("- ")) {
            assert!(
                notes.vi.iter().chain(&notes.en).any(|shown| shown == line.trim()),
                "{name}: the app cuts or drops this line: {line}"
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "docs/releases holds no X.Y.Z.md");
}
