//! The license texts the exe carries, and the file they are read from.

use std::io;
use std::path::Path;
use std::sync::Arc;

use git_canvas_core::storage::save_license_file;

/// This app's license, then those of everything compiled into it.
pub const TEXT: &str = concat!(
    include_str!("../../../LICENSE"),
    "\n",
    include_str!("../../../THIRD-PARTY-LICENSES.txt")
);

/// Opens a file with the program Windows uses for it.
pub type Open = dyn Fn(&Path) -> io::Result<()> + Send + Sync;

/// The opener of the app. A test build opens no program.
pub fn system_opener() -> Arc<Open> {
    if cfg!(test) {
        return Arc::new(|_| Err(io::Error::other("a test opens no program")));
    }
    Arc::new(|file| open::that_detached(file))
}

/// Writes the text into the storage folder and opens it. Blocks on the disk.
pub fn show(storage_dir: &Path, open: &Open) -> Result<(), String> {
    let file = save_license_file(storage_dir, TEXT)?;
    open(&file).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Duration;

    use git_canvas_core::gh_cli::GhService;
    use git_canvas_core::github::build_http_client;
    use git_canvas_core::lang::{with_lang, Lang};
    use git_canvas_core::services::AppServices;
    use git_canvas_core::storage::{StoragePaths, StorageService};
    use git_canvas_core::workflow::ActivityKind;
    use iced::futures::StreamExt;
    use iced::mouse::{Button, Event as Mouse, ScrollDelta};
    use iced::{Event, Size, Task};
    use iced_runtime::Action;

    use crate::app::tests::{settled_boot_app, tick_frames};
    use crate::app::{App, Message};
    use crate::ui_audit_tests::MIN_VIEWPORT;
    use crate::views::guide_zone::{overlay_harness, DrawerTab, DRAWER_WIDTH_PX};
    use crate::widgets::test_rig::Rig;
    use crate::widgets::toast::ToastKind;

    type Opened = Arc<Mutex<Vec<PathBuf>>>;

    /// An app whose storage folder is `dir` and whose opener only notes the file, or refuses.
    fn app_in(dir: &Path, refusal: Option<&'static str>) -> (App, Opened) {
        let mut app = settled_boot_app();
        app.services = Arc::new(AppServices {
            storage: StorageService::new(
                StoragePaths {
                    config_file: dir.join(".tool-config.json"),
                    history_file: dir.join(".tool-history.json"),
                    default_repo_path: dir.join("repo"),
                },
                dir.join("app-root"),
                Vec::new(),
            ),
            gh: GhService::new(),
            http_client: build_http_client().expect("http client"),
            repo_mutex: Arc::new(tokio::sync::Mutex::new(())),
        });
        let opened: Opened = Arc::default();
        let log = opened.clone();
        app.open_file = Arc::new(move |file: &Path| {
            log.lock().expect("opened").push(file.to_path_buf());
            refusal.map_or(Ok(()), |words| Err(io::Error::other(words)))
        });
        (app, opened)
    }

    /// Runs the task of a press to its end, for at most 10 s, and hands the answer to the app.
    fn answer(app: &mut App, task: Task<Message>) {
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let said = runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(10), stream.next()).await.expect("an answer")
        });
        if let Some(Action::Output(message @ Message::LicensesShown(_))) = said {
            let _ = app.update(message);
        }
    }

    fn press(app: &mut App) {
        let task = app.update(Message::ShowLicenses);
        answer(app, task);
    }

    fn toasts(app: &App) -> Vec<(ToastKind, String)> {
        app.toasts.items().iter().map(|toast| (toast.kind, toast.message.clone())).collect()
    }

    #[test]
    fn the_exe_carries_the_license_of_the_app_and_then_those_of_the_others() {
        let own = include_str!("../../../LICENSE");
        let others = include_str!("../../../THIRD-PARTY-LICENSES.txt");
        assert!(TEXT.starts_with(own), "starts with: {:?}", TEXT.chars().take(40).collect::<String>());
        assert!(TEXT.ends_with(others));
        assert_eq!(TEXT.len(), own.len() + 1 + others.len());
    }

    #[test]
    fn a_press_writes_the_text_off_the_ui_thread_and_opens_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (mut app, opened) = app_in(dir.path(), None);
        let file = dir.path().join("licenses.txt");
        let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
        tick_frames(&mut app, 45);
        assert!(!file.exists(), "nothing is written before the press");

        let task = app.update(Message::ShowLicenses);
        assert!(!file.exists(), "written by the task, not by the update");
        answer(&mut app, task);

        assert_eq!(std::fs::read_to_string(&file).expect("written"), TEXT);
        assert_eq!(*opened.lock().expect("opened"), [file]);
        assert_eq!(toasts(&app), []);
    }

    #[test]
    fn a_file_that_cannot_be_written_says_why_and_opens_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("licenses.txt")).expect("in the way");
        let (mut app, opened) = app_in(dir.path(), None);

        press(&mut app);

        let toasts = toasts(&app);
        assert_eq!(toasts.len(), 1, "{toasts:?}");
        assert_eq!(toasts[0].0, ToastKind::Error);
        let expected = "Không thể mở giấy phép: Không thể ghi tệp giấy phép: ";
        assert!(toasts[0].1.starts_with(expected), "{toasts:?}");
        assert!(opened.lock().expect("opened").is_empty());
    }

    #[test]
    fn a_write_that_fails_names_the_license_file_in_both_languages() {
        for (lang, expected) in [
            (Lang::Vi, "Không thể ghi tệp giấy phép: "),
            (Lang::En, "Could not write the license file: "),
        ] {
            with_lang(lang, || {
                let dir = tempfile::tempdir().expect("temp dir");
                std::fs::create_dir(dir.path().join("licenses.txt")).expect("in the way");

                // On this thread, where the language of the test holds.
                let err = show(dir.path(), &|_| Ok(())).expect_err("cannot be written");

                assert!(err.starts_with(expected), "{err}");
                // It is not the settings that could not be saved.
                assert!(!err.contains("cấu hình") && !err.contains("settings"), "{err}");
            });
        }
    }

    /// Makes `licenses.txt` read-only around a press, and writable again for the clean-up.
    fn press_on_a_read_only_file(contents: &str) -> (Vec<(ToastKind, String)>, Vec<PathBuf>, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("licenses.txt");
        std::fs::write(&file, contents).expect("write");
        let mut permissions = std::fs::metadata(&file).expect("metadata").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions.clone()).expect("read-only");
        let (mut app, opened) = app_in(dir.path(), None);

        press(&mut app);

        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&file, permissions).expect("writable");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), contents, "left as it was");
        let opened = opened.lock().expect("opened").clone();
        (toasts(&app), opened, file)
    }

    #[test]
    fn a_read_only_file_that_holds_this_text_already_is_opened() {
        let (toasts, opened, file) = press_on_a_read_only_file(TEXT);

        assert_eq!(toasts, []);
        assert_eq!(opened, [file]);
    }

    #[test]
    fn a_read_only_file_with_another_text_is_an_error_and_is_not_opened() {
        let (toasts, opened, _) = press_on_a_read_only_file("the text of an older version");

        assert_eq!(toasts.len(), 1, "{toasts:?}");
        assert_eq!(toasts[0].0, ToastKind::Error);
        assert!(opened.is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_opened_says_why_in_both_languages() {
        for (lang, expected) in [
            (Lang::Vi, "Không thể mở giấy phép: no program for it"),
            (Lang::En, "Could not open the licenses: no program for it"),
        ] {
            with_lang(lang, || {
                let dir = tempfile::tempdir().expect("temp dir");
                let (mut app, _) = app_in(dir.path(), Some("no program for it"));

                press(&mut app);

                assert_eq!(toasts(&app), [(ToastKind::Error, expected.to_string())]);
            });
        }
    }

    #[test]
    fn a_press_works_during_a_repository_operation_and_leaves_it_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (mut app, opened) = app_in(dir.path(), None);
        app.session.activity_start(ActivityKind::Execute);
        let step = app.session.selected_step_id;

        press(&mut app);

        assert_eq!(opened.lock().expect("opened").len(), 1);
        assert!(app.session.is_repo_busy());
        assert_eq!(app.session.selected_step_id, step);
    }

    #[test]
    fn on_the_smallest_window_the_line_scrolls_into_view_in_both_languages() {
        // The arrow says that it opens outside the app, as "Open on GitHub" does.
        for (lang, label) in [(Lang::Vi, "Giấy phép ↗"), (Lang::En, "Licenses ↗")] {
            with_lang(lang, || {
                let mut app = settled_boot_app();
                let _ = app.update(Message::WindowResized(MIN_VIEWPORT));
                let _ = app.update(Message::ToggleDrawer(DrawerTab::Guide));
                tick_frames(&mut app, 45);

                // On one line, inside the drawer.
                let (_, texts) = overlay_harness::layout_with_texts(app.view(), MIN_VIEWPORT);
                let (bounds, _) = texts.iter().find(|(_, text)| text == label).expect(label);
                let left = MIN_VIEWPORT.width - DRAWER_WIDTH_PX;
                assert!(bounds.height < 20.0, "{bounds:?}");
                assert!(bounds.x >= left && bounds.x + bounds.width <= MIN_VIEWPORT.width, "{bounds:?}");

                let Size { width, height } = MIN_VIEWPORT;
                let mut rig = Rig::new(width, height);
                rig.point(left + 100.0, 300.0);
                let wheel = Event::Mouse(Mouse::WheelScrolled {
                    delta: ScrollDelta::Lines { x: 0.0, y: -40.0 },
                });
                let _ = rig.send(app.view(), &[wheel]);
                let click = [
                    Event::Mouse(Mouse::ButtonPressed(Button::Left)),
                    Event::Mouse(Mouse::ButtonReleased(Button::Left)),
                ];
                // Down the drawer, past its header and short of the switches pinned at the bottom.
                let mut pressed = 0;
                for y in (60..540).step_by(6) {
                    rig.point(left + 40.0, y as f32);
                    let (messages, _) = rig.send(app.view(), &click);
                    pressed += messages.iter().filter(|m| matches!(m, Message::ShowLicenses)).count();
                }
                assert!(pressed > 0, "{label}: not in view after scrolling to the end");
            });
        }
    }
}
