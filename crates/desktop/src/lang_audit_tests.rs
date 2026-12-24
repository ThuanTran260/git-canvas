//! The interface in English: nothing left in Vietnamese, nothing that no longer fits.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use git_canvas_core::gh_cli::GhService;
use git_canvas_core::github::build_http_client;
use git_canvas_core::lang::{self, with_lang, Lang};
use git_canvas_core::services::AppServices;
use git_canvas_core::storage::{StoragePaths, StorageService};
use git_canvas_core::workflow::StepId;
use iced::Size;

use crate::app::tests::settled_boot_app;
use crate::app::Message;
use crate::theme::{UI_FONT, UI_FONT_SEMIBOLD};
use crate::ui_audit_tests::{
    build_audit_states, measure_and_audit, without_tests, COMPACT_DEFAULT_VIEWPORT,
    DEFAULT_VIEWPORT, MIN_VIEWPORT,
};
use crate::views::inspector::ACTION_H;
use crate::views::paint_toolbar::{draft_action_row, DraftActionProps, ExecuteBlocker, NextAction};
use crate::widgets::hold_button::HoldConfirmState;

/// Letters Vietnamese has and English does not.
fn vietnamese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, 'À'..='Ý' | 'à'..='ý' | 'Ă' | 'ă' | 'Đ' | 'đ' | 'Ĩ' | 'ĩ' | 'Ũ' | 'ũ' | 'Ơ' | 'ơ' | 'Ư' | 'ư' | 'Ạ'..='ỹ')
            && !matches!(c, '×' | '÷')
    })
}

#[test]
fn every_state_is_english_and_fits() {
    with_lang(Lang::En, || {
        let mut problems = Vec::new();
        for (name, app) in &build_audit_states() {
            for size in [DEFAULT_VIEWPORT, COMPACT_DEFAULT_VIEWPORT, MIN_VIEWPORT] {
                let (_, op, violations) = measure_and_audit(app.view(), size, name);
                problems.extend(violations);
                // The toasts of that state are written by the test itself.
                if *name != "toast_stack_error" {
                    problems.extend(
                        op.texts
                            .iter()
                            .filter(|(_, text)| vietnamese(text))
                            .map(|(_, text)| format!("[{name}] still Vietnamese: {text:?}")),
                    );
                }
            }
        }
        problems.sort();
        problems.dedup();
        assert!(problems.is_empty(), "{}:\n{}", problems.len(), problems.join("\n"));
    });
}

/// Labels that stand on one line in Vietnamese do so in English.
#[test]
fn short_labels_do_not_wrap() {
    let tall = |lang| {
        with_lang(lang, || {
            let mut found = Vec::new();
            for (name, app) in &build_audit_states() {
                for size in [DEFAULT_VIEWPORT, MIN_VIEWPORT] {
                    let (_, op, _) = measure_and_audit(app.view(), size, name);
                    found.extend(
                        op.texts
                            .into_iter()
                            .filter(|(bounds, text)| bounds.height > 24.0 && text.chars().count() < 30)
                            .map(|(bounds, text)| format!("[{name} @ {}] {text:?} {bounds:?}", size.width)),
                    );
                }
            }
            found
        })
    };
    let (vi, en) = (tall(Lang::Vi), tall(Lang::En));
    assert!(en.len() <= vi.len(), "Vietnamese:\n{}\nEnglish:\n{}", vi.join("\n"), en.join("\n"));
}

#[test]
fn the_action_row_fits_in_english() {
    let blocked = |blocker| NextAction::ExecuteBlocked { blocker, has_preview: true };
    let hold = HoldConfirmState::new(Duration::from_millis(900));
    with_lang(Lang::En, || {
        for (action, label) in [
            (NextAction::PreviewDraft(540), "Preview 540 commits →"),
            (NextAction::PreviewDraft(1), "Preview 1 commit →"),
            (NextAction::ExecuteReady(540), "Create 540 commits"),
            (blocked(ExecuteBlocker::NeedReloadStatus), "Reload the status first"),
            (blocked(ExecuteBlocker::NeedRepoSetup), "Check the repo (Step 2)"),
            (blocked(ExecuteBlocker::NeedSyncFetch), "Fetch the graph (Step 1)"),
            (NextAction::GoToPush(540), "Next: push 540 commits →"),
        ] {
            for width in [288.0, 268.0] {
                let row = draft_action_row(DraftActionProps {
                    next_action: action.clone(),
                    selected_step: StepId::Commits,
                    busy: false,
                    clear_draft_hold: &hold,
                    on_clear_draft_hold_start: (),
                    on_clear_draft_hold_cancel: (),
                    on_proceed_to_commits: (),
                    on_back_to_edit_draft: (),
                    on_execute_commits: (),
                    on_go_to_push: (),
                    on_select_step: |_| (),
                });
                let (node, op, violations) =
                    measure_and_audit(row, Size::new(width, 80.0), "english_action_row");
                assert!(violations.is_empty(), "{violations:?}");
                assert_eq!(node.size().height, ACTION_H);
                let texts: Vec<_> = op.texts.iter().filter(|(_, text)| !text.is_empty()).collect();
                assert!(texts.iter().any(|(_, text)| text == label), "{label:?} in {texts:?}");
                for (bounds, text) in &texts {
                    assert!(bounds.height < 20.0, "{width}: {text:?} wraps: {bounds:?}");
                    if text == label {
                        let wants = natural_width(text, bounds.height, UI_FONT_SEMIBOLD);
                        assert!(wants <= bounds.width + 1.0, "{text:?} wants {wants}: {bounds:?}");
                    }
                    assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= width, "{text:?}: {bounds:?}");
                }
                for pair in texts.windows(2) {
                    assert!(pair[0].0.x + pair[0].0.width < pair[1].0.x, "{width}: {pair:?}");
                }
            }
        }
    });
}

/// The width `text` wants on one line. The size comes from the height of the line: iced's 1.3,
/// or the 16 px line of the 11 px captions.
fn natural_width(text: &str, height: f32, font: iced::Font) -> f32 {
    use iced::advanced::text::{self as raw, Paragraph as _};
    <iced::Renderer as raw::Renderer>::Paragraph::with_text(raw::Text {
        content: text,
        bounds: Size::INFINITE,
        size: iced::Pixels(if height == 16.0 { 11.0 } else { height / 1.3 }),
        line_height: raw::LineHeight::default(),
        font,
        align_x: raw::Alignment::Left,
        align_y: iced::alignment::Vertical::Top,
        shaping: raw::Shaping::Advanced,
        wrapping: raw::Wrapping::None,
    })
    .min_width()
}

/// A label that may not wrap keeps the width it was given and is drawn past it, so its bounds
/// look right. Its own width tells, here in the lightest weight the interface uses.
#[test]
fn no_label_is_wider_than_its_place() {
    let wide = |lang| {
        with_lang(lang, || {
            let mut found = Vec::new();
            for (name, app) in &build_audit_states() {
                for size in [DEFAULT_VIEWPORT, MIN_VIEWPORT] {
                    let (_, op, _) = measure_and_audit(app.view(), size, name);
                    for (bounds, text) in op.texts {
                        let wants = natural_width(&text, bounds.height, UI_FONT);
                        if bounds.height < 24.0 && wants > bounds.width + 1.0 {
                            found.push(format!("[{name} @ {}] {text:?} wants {wants}: {bounds:?}", size.width));
                        }
                    }
                }
            }
            found
        })
    };
    let (vi, en) = (wide(Lang::Vi), wide(Lang::En));
    assert!(en.is_empty(), "Vietnamese:\n{}\nEnglish:\n{}", vi.join("\n"), en.join("\n"));
}

fn services_in(dir: &Path) -> Arc<AppServices> {
    let paths = StoragePaths {
        config_file: dir.join(".tool-config.json"),
        history_file: dir.join(".tool-history.json"),
        default_repo_path: dir.join("repo"),
    };
    Arc::new(AppServices {
        storage: StorageService::new(paths, dir.join("app"), Vec::new()),
        gh: GhService::new(),
        http_client: build_http_client().expect("http client"),
        repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
    })
}

#[test]
fn the_switch_changes_the_words_and_is_remembered() {
    with_lang(Lang::Vi, || {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut app = settled_boot_app();
        app.services = services_in(dir.path());
        let file = lang::file_in(app.services.storage.storage_dir());
        let says = |app: &crate::app::App, word: &str| {
            let (_, op, _) = measure_and_audit(app.view(), DEFAULT_VIEWPORT, "switch");
            op.texts.iter().any(|(_, text)| text == word)
        };
        assert!(says(&app, "Tô biểu đồ") && says(&app, "VI") && says(&app, "EN"));

        let _ = app.update(Message::SetLanguage(Lang::En));
        assert!(says(&app, "Paint graph") && !says(&app, "Tô biểu đồ"));
        assert_eq!(lang::load(&file), Some(Lang::En));

        let _ = app.update(Message::SetLanguage(Lang::Vi));
        assert!(says(&app, "Tô biểu đồ") && !says(&app, "Paint graph"));
        assert_eq!(lang::load(&file), Some(Lang::Vi));
    });
}

/// `(start, text)` of every string literal; comments and characters are passed over.
fn literals(source: &str) -> Vec<(usize, &str)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &source[at..];
        let skip = |end: &str, from: usize| rest[from..].find(end).map_or(rest.len(), |i| from + i + end.len());
        let raw = rest.strip_prefix('r').map(|r| r.len() - r.trim_start_matches('#').len());
        let word_before = at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let step = if rest.starts_with("//") {
            skip("\n", 0)
        } else if rest.starts_with("/*") {
            skip("*/", 2)
        } else if let Some(hashes) = raw.filter(|n| !word_before && rest[1 + n..].starts_with('"')) {
            let end = skip(&format!("\"{}", "#".repeat(hashes)), 2 + hashes);
            found.push((at, &rest[..end]));
            end
        } else if bytes[at] == b'"' {
            let mut end = 1;
            while end < rest.len() && rest.as_bytes()[end] != b'"' {
                end += if rest.as_bytes()[end] == b'\\' { 2 } else { 1 };
            }
            found.push((at, &rest[..(end + 1).min(rest.len())]));
            end + 1
        } else if rest.starts_with("'\\") {
            skip("'", 3)
        } else if bytes[at] == b'\'' {
            // A character, or a lifetime, which has no closing quote.
            let c = rest[1..].chars().next().map_or(0, char::len_utf8);
            if rest[1 + c..].starts_with('\'') { c + 2 } else { 1 }
        } else {
            rest.chars().next().map_or(1, char::len_utf8)
        };
        at += step;
    }
    found
}

#[test]
fn literals_are_found_past_raw_strings_comments_and_characters() {
    let source = r###"a("x\"y") // "no"
        '"' r#"raw "in" it"# 'a "last" /* "no" */ '\'' "end""###;
    let found: Vec<_> = literals(source).into_iter().map(|(_, text)| text).collect();
    assert_eq!(found, [r#""x\"y""#, r##"r#"raw "in" it"#"##, "\"last\"", "\"end\""]);
}

/// A Vietnamese text outside `t!` and `tf!` would show in the English interface.
#[test]
fn no_vietnamese_text_stands_alone() {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&desktop.join("src"), &mut files);
    walk(&desktop.join("../core/src"), &mut files);

    let (mut seen, mut alone) = (0, Vec::new());
    for path in files {
        let name = path.to_string_lossy().replace('\\', "/");
        let own = name.rsplit("/src/").next().unwrap_or_default();
        // Tests, and what only the benches show.
        if !own.ends_with(".rs") || ["test", "bench", "sample.rs"].iter().any(|part| own.contains(part)) {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("read source").replace("\r\n", "\n");
        let source = without_tests(&source);
        let source = source.split("\npub mod tests {").next().unwrap_or(source);
        for (at, text) in literals(source).into_iter().filter(|(_, text)| vietnamese(text)) {
            seen += 1;
            let before = source[..at].trim_end();
            if !before.ends_with("t!(") && !before.ends_with("tf!(") {
                alone.push(format!("{own}:{} {text}", source[..at].matches('\n').count() + 1));
            }
        }
    }
    assert!(seen > 400, "the scan found only {seen} texts");
    assert!(alone.is_empty(), "{}", alone.join("\n"));
}
