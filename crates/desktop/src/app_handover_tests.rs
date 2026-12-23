//! Finished steps hand over, and new commits get their ticks before step 5 arrives.

use iced::keyboard::{self, key::Named};
use iced::{mouse, Event, Point, Size};

use super::tests::{
    app_with_ready_repo_and_draft, days_ago, pin_mid_year, sample_config_and_status,
    sample_execute_response, sample_repo_status_for_app, sample_sync, settled_boot_app,
    test_services, tick_frames,
};
use super::*;
use crate::views::guide_zone::overlay_harness;
use crate::widgets::test_rig::Rig;

const INSPECTOR: Size = Size::new(344.0, 836.0);
const DETAIL: Size = Size::new(760.0, 520.0);

/// Step 4 with a dry run of `rows` commits on screen and the batch just sent off.
fn creating(rows: usize) -> App {
    let (mut app, date) = app_with_ready_repo_and_draft();
    app.only_empty_cells = false;
    // The boot screen is long gone.
    app.anim.skip_boot_splash();
    app.boot_splash_dismissed = true;
    let _ = app.update(Message::SelectStep(StepId::Commits));
    let _ = app.update(Message::GeneratePreview);
    // Every commit is of the painted day, so the reply takes the whole draft.
    let mut commit = super::tests::sample_preview_with_commit().commits.remove(0);
    commit.date = date;
    let _ = app.update(Message::PreviewCompleted(Ok(PreviewResponse {
        total_commits: rows,
        commits: (0..rows)
            .map(|n| git_canvas_core::models::PlannedCommit {
                message: format!("chore: log {n}"),
                ..commit.clone()
            })
            .collect(),
        ..super::tests::sample_preview_with_commit()
    })));
    tick_frames(&mut app, 80);
    let _ = app.update(Message::ExecuteCommits);
    assert_eq!(app.session.running_activity(), Some(ActivityKind::Execute));
    tick_frames(&mut app, 40);
    app
}

fn reply(app: &mut App) {
    let _ = app.update(Message::ExecuteCommitsCompleted(Ok(sample_execute_response())));
}

/// [`creating`] with the reply in: the ticks run.
fn ticking(rows: usize) -> App {
    let mut app = creating(rows);
    reply(&mut app);
    assert!(app.commit_ticks.is_some(), "the ticks run");
    app
}

/// Whether step 5 is what is shown, with nothing of the ticks left.
fn arrived_at_push(app: &App) -> bool {
    app.shown_step() == StepId::Push && app.commit_ticks.is_none()
}

#[test]
fn ticks_run_then_step_5_arrives() {
    let mut app = ticking(30);
    // The state has moved on at once.
    assert_eq!(app.session.selected_step_id, StepId::Push);
    assert!(app.preview.is_none() && app.draft_counts.is_empty());
    assert_eq!(app.shown_step(), StepId::Commits);
    assert!(app.needs_animation_frames());
    assert_eq!(app.commit_ticks.as_ref().map(|t| t.row(0)), Some(0.0));

    tick_frames(&mut app, 12);
    assert_eq!(app.shown_step(), StepId::Commits);
    let ticks = app.commit_ticks.as_ref().expect("still ticking");
    assert!(ticks.row(0) > 0.8 && ticks.row(0) > ticks.row(4), "{}", ticks.row(0));

    // 0.6 s later step 4 leaves, still drawn from its preview, and step 5 arrives.
    tick_frames(&mut app, 28);
    assert!(app.commit_ticks.as_ref().is_none_or(CommitTicks::is_over));
    tick_frames(&mut app, 12);
    assert!(arrived_at_push(&app));
}

#[test]
fn step_4_leaves_from_the_kept_preview() {
    let mut app = ticking(30);
    let _ = app.update(Message::EndCommitTicks);
    assert!(app.anim.is_stage_leaving(), "the hand-over runs");
    assert_eq!(app.shown_step(), StepId::Commits);
    let held = app.step_commits_props();
    assert!(held.preview.is_some() && held.busy, "as it was on screen");
    assert_eq!(app.stage_activity(), Some(ActivityKind::Execute));
    tick_frames(&mut app, 8);
    assert!(arrived_at_push(&app));
    assert_eq!(app.stage_activity(), None);
}

/// The detail area and the inspector above its action row, as drawn.
fn step_shot(app: &App) -> (Vec<u8>, Vec<u8>) {
    crate::theme::register_bundled_fonts_for_test();
    let step = app.shown_step();
    let detail = Rig::new(DETAIL.width, DETAIL.height).frame(0, app.view_detail_area(step));
    let inspector = Rig::new(INSPECTOR.width, INSPECTOR.height).frame(0, app.view_inspector(step));
    let above_actions = (INSPECTOR.width as usize) * (INSPECTOR.height as usize - 90) * 4;
    (detail.pixels().to_vec(), inspector.pixels()[..above_actions].to_vec())
}

#[test]
fn nothing_on_step_4_changes_when_the_reply_is_in() {
    for large in [false, true] {
        let mut app = creating(4);
        if large {
            // A batch over the threshold, confirmed by its box.
            if let Some(preview) = app.preview.as_mut() {
                preview.exceeds_safe_threshold = true;
                preview.threshold = 2;
            }
            app.confirmed_large_batch = Some((app.current_preview_input_key(), 4));
        }
        let before = step_shot(&app);
        reply(&mut app);
        assert!(app.commit_ticks.is_some());
        let after = step_shot(&app);
        assert!(before.0 == after.0, "the detail area changed (large batch: {large})");
        assert!(before.1 == after.1, "the inspector changed (large batch: {large})");
    }
}

#[test]
fn nothing_on_the_shown_step_4_can_be_used() {
    let mut app = creating(4);
    app.schedule_expanded = true;
    if let Some(preview) = app.preview.as_mut() {
        preview.exceeds_safe_threshold = true;
    }
    reply(&mut app);
    // Whatever the state says now.
    app.status_unconfirmed = true;
    if let Some(status) = app.repo_status.as_mut() {
        status.author_name.clear();
    }
    crate::theme::register_bundled_fonts_for_test();
    let step = app.shown_step();
    let detail = overlay_harness::click_each(
        app.view_detail_area(step),
        DETAIL,
        overlay_harness::grid(0..760, 0..520),
    );
    assert!(detail.is_empty(), "{detail:?}");
    let inspector = overlay_harness::click_each(
        app.view_inspector(step),
        INSPECTOR,
        overlay_harness::grid(0..344, 0..740),
    );
    assert!(inspector.is_empty(), "{inspector:?}");
}

/// Where "Tạo 4 commit (Local)" stands on `app`: the primary button of the action row.
fn create_button(app: &App) -> Point {
    crate::theme::register_bundled_fonts_for_test();
    let texts = overlay_harness::layout_with_texts(app.view_action_row(), INSPECTOR).1;
    let label = texts.iter().find(|(_, text)| text.starts_with("Tạo 4 commit"));
    let (button, _) = label.unwrap_or_else(|| panic!("no button in {texts:?}"));
    button.center()
}

/// The action row with the pointer on `at`, its widgets kept from frame to frame.
fn action_row_under(app: &App, at: Point) -> Rig {
    let mut rig = Rig::new(INSPECTOR.width, INSPECTOR.height);
    rig.point(at.x, at.y);
    rig.frame(0, app.view_action_row());
    rig
}

/// Sends `event` to the action row and hands what it publishes to the app; returns it.
fn on_action_row(app: &mut App, rig: &mut Rig, event: mouse::Event) -> Vec<String> {
    let (messages, _) = rig.send(app.view_action_row(), &[Event::Mouse(event)]);
    let published = messages.iter().map(|m| format!("{m:?}")).collect();
    for message in messages {
        let _ = app.update(message);
    }
    published
}

const PRESS: mouse::Event = mouse::Event::ButtonPressed(mouse::Button::Left);
const RELEASE: mouse::Event = mouse::Event::ButtonReleased(mouse::Button::Left);

/// The place is step 5's hold at once, and a hold started there pushes: it creates nothing.
#[test]
fn a_press_held_on_the_buttons_place_does_not_create_again() {
    let mut app = creating(4);
    let at = create_button(&app);
    reply(&mut app);
    let mut rig = action_row_under(&app, at);
    assert_eq!(on_action_row(&mut app, &mut rig, PRESS), ["ActionHoldStart"]);
    let _ = app.update(Message::AnimationTick(Instant::now() + Duration::from_millis(1150)));
    assert_eq!(app.session.running_activity(), Some(ActivityKind::Push));
    assert!(app.executing_counts.is_empty(), "no second batch");
}

#[test]
fn a_press_begun_before_the_reply_starts_nothing() {
    let mut app = creating(4);
    let at = create_button(&app);
    let mut rig = action_row_under(&app, at);
    assert!(on_action_row(&mut app, &mut rig, PRESS).is_empty(), "the button is busy");
    reply(&mut app);
    rig.frame(16, app.view_action_row());
    let released = on_action_row(&mut app, &mut rig, RELEASE);
    assert!(
        released.iter().all(|m| m != "ActionHoldStart" && m != "ExecuteCommits"),
        "{released:?}"
    );
    assert!(!app.action_hold.is_holding());
    let _ = app.update(Message::AnimationTick(Instant::now() + Duration::from_millis(1150)));
    assert_eq!(app.session.running_activity(), None);
    // The same place does take a press made now.
    assert_eq!(on_action_row(&mut app, &mut rig, PRESS), ["ActionHoldStart"]);
}

#[test]
fn a_second_press_on_create_does_not_create_again() {
    let mut app = creating(4);
    let at = create_button(&app);
    reply(&mut app);
    assert_eq!(app.session.selected_step_id, StepId::Push);

    let _ = app.update(Message::ExecuteCommits);
    assert_eq!(app.session.running_activity(), None, "no second batch");

    let messages = overlay_harness::click_each(app.view_action_row(), INSPECTOR, [at]);
    assert!(!messages.iter().any(|m| matches!(m, Message::ExecuteCommits)), "{messages:?}");
    for message in messages {
        let _ = app.update(message);
    }
    assert_eq!(app.session.running_activity(), None);
    assert!(app.executing_counts.is_empty());
}

#[test]
fn any_press_key_or_wheel_ends_the_ticks() {
    let window = iced::window::Id::unique();
    let status = iced::event::Status::Captured;
    let key = keyboard::Key::Named(Named::Shift);
    let events = [
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
        }),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::ShiftLeft),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        }),
        Event::Touch(iced::touch::Event::FingerPressed {
            id: iced::touch::Finger(0),
            position: Point::ORIGIN,
        }),
    ];
    for event in events {
        assert!(
            matches!(commit_ticks_event(event.clone(), status, window), Some(Message::EndCommitTicks)),
            "{event:?}"
        );
    }
    for quiet in [
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        Event::Mouse(mouse::Event::CursorMoved { position: Point::ORIGIN }),
        Event::Touch(iced::touch::Event::FingerLifted {
            id: iced::touch::Finger(0),
            position: Point::ORIGIN,
        }),
    ] {
        assert!(commit_ticks_event(quiet, status, window).is_none());
    }

    let mut app = ticking(30);
    tick_frames(&mut app, 4);
    let _ = app.update(Message::EndCommitTicks);
    assert!(app.commit_ticks.as_ref().is_some_and(CommitTicks::is_over));
    tick_frames(&mut app, 8);
    assert!(arrived_at_push(&app));
}

/// The press does what it does anyway: here it opens another step, from step 4 as seen.
#[test]
fn a_step_picked_during_the_ticks_takes_over_from_step_4() {
    for target in [StepId::Paint, StepId::Commits] {
        let mut app = ticking(30);
        let _ = app.update(Message::SelectStep(target));
        assert_eq!(app.session.selected_step_id, target);
        assert!(app.anim.is_stage_leaving());
        assert_eq!(app.shown_step(), StepId::Commits, "{target:?}");
        let _ = app.update(Message::EndCommitTicks);
        tick_frames(&mut app, 8);
        assert_eq!(app.shown_step(), target);
        assert!(app.commit_ticks.is_none(), "{target:?}");
        // Step 4 opened again reads the live state.
        assert!(app.step_commits_props().preview.is_none());
        assert!(!app.step_commits_props().busy);
    }
}

#[test]
fn a_failed_batch_shows_no_tick() {
    let mut app = creating(4);
    let _ = app.update(Message::ExecuteCommitsCompleted(Err("git error".to_string())));
    assert!(app.commit_ticks.is_none());
    assert_eq!(app.shown_step(), StepId::Commits);
    assert_eq!(app.handover.light(), None);
    assert!(!app.handover.is_active());
}

#[test]
fn going_to_explore_ends_the_ticks() {
    let mut app = ticking(30);
    let _ = app.update(Message::Explore(explore::Message::Enter));
    assert!(app.explore.is_open());
    assert!(app.commit_ticks.as_ref().is_none_or(CommitTicks::is_over));
    tick_frames(&mut app, 8);
    assert!(app.commit_ticks.is_none());

    // A reply that comes while Explore is open ticks nothing.
    let mut app = creating(4);
    let _ = app.update(Message::Explore(explore::Message::Enter));
    reply(&mut app);
    assert!(app.commit_ticks.is_none());
}

#[test]
fn software_and_reduced_motion_go_straight_to_step_5() {
    type Change = fn(&mut App);
    let changes: [(&str, Change); 4] = [
        ("reduced motion", |app| {
            let _ = app.update(Message::ToggleReducedMotion);
        }),
        ("software renderer", |app| {
            let _ = app.update(Message::AdaptersProbed { software_only: true });
        }),
        ("minimised", |app| {
            let _ = app.update(Message::WindowResized(Size::new(0.0, 0.0)));
        }),
        ("another step", |app| {
            let _ = app.update(Message::SelectStep(StepId::Paint));
            tick_frames(app, 40);
        }),
    ];
    for (name, change) in changes {
        // Before the reply.
        let mut app = creating(4);
        change(&mut app);
        let selected = app.session.selected_step_id;
        reply(&mut app);
        assert!(app.commit_ticks.is_none(), "{name}");
        if name != "another step" {
            assert_eq!(app.shown_step(), StepId::Push, "{name} {selected:?}");
        }
    }
    // In the middle of the ticks: they land on the end state.
    for change in [
        Message::ToggleReducedMotion,
        Message::WindowResized(Size::new(0.0, 0.0)),
        Message::WindowResized(Size::new(1200.0, 800.0)),
        Message::AdaptersProbed { software_only: true },
    ] {
        let mut app = ticking(30);
        let name = format!("{change:?}");
        let _ = app.update(change);
        assert!(app.commit_ticks.is_none(), "{name}");
        assert_eq!(app.shown_step(), StepId::Push, "{name}");
        assert_eq!(app.handover.light(), None, "{name}");
    }
}

#[test]
fn after_it_no_frames() {
    let mut app = ticking(30);
    tick_frames(&mut app, 120);
    assert!(arrived_at_push(&app));
    assert!(!app.handover.is_active() && !app.anim.is_active());
    assert!(!app.needs_animation_frames());
}

#[test]
fn a_created_batch_hands_step_4_over_to_step_5() {
    let mut app = ticking(4);
    assert_eq!(app.handover.tick(StepId::Commits), 0.0);
    assert_eq!(app.handover.light(), Some((StepId::Commits, StepId::Push, 0.0)));
    tick_frames(&mut app, 10);
    assert!(app.handover.tick(StepId::Commits) > 0.5);
    assert!(app.handover.light().is_some_and(|(_, _, share)| share > 0.0));
    tick_frames(&mut app, 40);
    assert_eq!(app.handover.light(), None);
}

#[test]
fn the_software_renderer_ticks_the_mark_with_no_light() {
    let mut app = creating(4);
    app.software_gpu = true;
    reply(&mut app);
    assert_eq!(app.handover.tick(StepId::Commits), 0.0);
    assert_eq!(app.handover.light(), None);
}

#[test]
fn the_persons_fetch_hands_step_1_over_and_the_boot_fetch_only_shows_its_tick() {
    // The boot fetch: the step is finished with no one's doing.
    let (mut app, _) = App::boot(test_services());
    pin_mid_year(&mut app);
    let account = super::tests::gh_account(Some("me"));
    let _ = app.update(Message::RepoConfigLoaded(Err("io".to_string())));
    let _ = app.update(Message::AccountStatusLoaded(account));
    assert!(app.sync_loading, "the boot fetch is out");
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
    let _ = app.update(Message::SelectStep(StepId::Repo));
    assert_eq!(app.step_rows()[0].glyph, StepGlyph::Done);
    assert_eq!(app.handover.tick(StepId::Sync), 1.0);
    assert_eq!(app.handover.light(), None);

    // The person's fetch, left before it answers.
    let mut app = settled_boot_app();
    let _ = app.update(Message::SyncUsernameInput("me".to_string()));
    let _ = app.update(Message::SubmitFetch);
    assert!(app.sync_loading);
    let _ = app.update(Message::SelectStep(StepId::Repo));
    assert_eq!(app.handover.light(), None, "not finished yet");
    let _ = app.update(Message::SyncCompleted(Ok(sample_sync("me", &[]))));
    assert_eq!(app.handover.light(), Some((StepId::Sync, StepId::Repo, 0.0)));
    assert!(app.needs_animation_frames());
}

#[test]
fn painting_hands_step_3_over_when_it_is_left() {
    let mut app = settled_boot_app();
    let _ = app.update(Message::SelectStep(StepId::Paint));
    let day = days_ago(&app, 3);
    let _ = app.update(Message::HeatmapPaint(day, PaintOrigin::Press));
    assert_eq!(app.handover.light(), None, "the step one is on shows a dot");
    let _ = app.update(Message::SelectStep(StepId::Sync));
    assert_eq!(app.handover.light(), Some((StepId::Paint, StepId::Commits, 0.0)));

    // Once only: coming back and leaving again shows the tick as it is.
    tick_frames(&mut app, 60);
    let _ = app.update(Message::SelectStep(StepId::Paint));
    let day = days_ago(&app, 4);
    let _ = app.update(Message::HeatmapPaint(day, PaintOrigin::Press));
    let _ = app.update(Message::SelectStep(StepId::Sync));
    assert_eq!(app.handover.light(), None);
}

/// Each thing the person can do that may finish a step.
#[test]
fn the_persons_actions_arm_their_step() {
    let mut app = super::tests::synced_ready_app();
    let _ = app.update(Message::OpenAutoFillModal);
    let _ = app.update(Message::AutoFillToggleOnlyEmptyCells(false));
    assert_eq!(app.handover.tick(StepId::Paint), 1.0);
    // Applied from another step: step 3 is done and left at once, so it hands over now.
    let _ = app.update(Message::ApplyAutoFill);
    assert_eq!(app.handover.tick(StepId::Paint), 0.0);

    let (mut app, _) = app_with_ready_repo_and_draft();
    assert!(!app.handover.is_armed(StepId::Repo));
    let _ = app.update(Message::RemoteUrlInput("https://github.com/me/log.git".to_string()));
    let _ = app.update(Message::SaveOrigin);
    assert!(app.handover.is_armed(StepId::Repo));

    let mut app = super::tests::synced_ready_app();
    let mut status = sample_execute_response().status;
    status.ahead_count = 2;
    app.repo_status = Some(status);
    let _ = app.update(Message::SelectStep(StepId::Push));
    let _ = app.update(Message::ActionHoldStart);
    assert!(!app.handover.is_armed(StepId::Push), "not before the hold is through");
    let _ = app.update(Message::AnimationTick(Instant::now() + Duration::from_millis(1150)));
    assert_eq!(app.session.running_activity(), Some(ActivityKind::Push));
    assert!(app.handover.is_armed(StepId::Push));
}

/// A reply that failed finished nothing, so a `Done` that comes later by itself only shows.
#[test]
fn a_failed_reply_disarms_its_step() {
    let failures = [
        (StepId::Sync, Message::SyncCompleted(Err("no".to_string()))),
        (StepId::Repo, Message::RepoConfigUpdated(Err("no".to_string()))),
        (StepId::Repo, Message::RepoStatusUpdated(Err("no".to_string()))),
        (StepId::Commits, Message::ExecuteCommitsCompleted(Err("no".to_string()))),
        (StepId::Push, Message::PushCompleted(Err("no".to_string()))),
    ];
    for (step, reply) in failures {
        let mut app = settled_boot_app();
        app.handover.arm(step);
        let _ = app.update(Message::HeatmapBlur);
        assert!(app.handover.is_armed(step), "{step:?} is not done here, so it stays armed");
        let name = format!("{reply:?}");
        let _ = app.update(reply);
        assert!(!app.handover.is_armed(step), "{name}");
    }
}

/// A reply that is `Ok` can still say the repository is refused: nothing finished, so a later
/// `Done` that comes by itself only shows.
#[test]
fn a_refused_repository_disarms_step_2() {
    let mut refused = sample_repo_status_for_app(0);
    refused.unsafe_config_key = Some("include.path".to_string());
    let mut config = sample_config_and_status(r"C:\ContribFillerTests\poisoned-repo", 0);
    config.status = refused.clone();
    let replies = [
        Message::RepoConfigUpdated(Ok(config)),
        Message::RepoStatusUpdated(Ok(refused)),
    ];
    for reply in replies {
        let mut app = settled_boot_app();
        app.handover.arm(StepId::Repo);
        let name = format!("{reply:?}");
        let _ = app.update(reply);
        assert!(!app.handover.is_armed(StepId::Repo), "{name}");
    }
}

/// The year picked during a fetch gets its own once that one is back, failed or not.
#[test]
fn the_fetch_that_follows_a_failed_one_is_armed_again() {
    let mut app = settled_boot_app();
    let _ = app.update(Message::SyncUsernameInput("me".to_string()));
    let _ = app.update(Message::SubmitFetch);
    let year = YearOption::Specific(app.today.year() - 1);
    let _ = app.update(Message::SelectYear(YearChoice { option: year }));
    let _ = app.update(Message::SyncCompleted(Err("no".to_string())));
    assert!(app.sync_loading, "the picked year is being fetched");
    assert!(app.handover.is_armed(StepId::Sync));
}

/// Earlier commits are still to be pushed: with its draft gone, step 4 reads as done.
#[test]
fn a_failed_batch_is_not_celebrated_once_its_draft_is_cleared() {
    let mut app = creating(4);
    app.repo_status = Some(sample_repo_status_for_app(2));
    let _ = app.update(Message::ExecuteCommitsCompleted(Err("git error".to_string())));
    let date = app.draft_counts.keys().next().cloned().expect("the draft is kept");
    let _ = app.update(Message::HeatmapErase(date));
    assert!(app.draft_counts.is_empty());
    let _ = app.update(Message::SelectStep(StepId::Push));
    // The next thing started takes the failed mark off step 4.
    let _ = app.update(Message::SyncUsernameInput("me".to_string()));
    let _ = app.update(Message::SubmitFetch);
    assert_eq!(app.step_rows()[StepId::Commits.index()].glyph, StepGlyph::Done);
    assert_eq!(app.handover.tick(StepId::Commits), 1.0);
    assert_eq!(app.handover.light(), None);
}

#[test]
fn cells_painted_and_erased_again_hand_nothing_over() {
    let mut app = super::tests::synced_ready_app();
    let _ = app.update(Message::SelectStep(StepId::Paint));
    let day = days_ago(&app, 3);
    let _ = app.update(Message::HeatmapPaint(day.clone(), PaintOrigin::Press));
    assert!(app.handover.is_armed(StepId::Paint));
    let _ = app.update(Message::HeatmapErase(day));
    assert!(!app.handover.is_armed(StepId::Paint));
    let _ = app.update(Message::SelectStep(StepId::Sync));
    // Commits found by a reload: step 3 reads as done with nothing painted.
    let _ = app.update(Message::RepoConfigLoaded(Ok(sample_config_and_status(
        r"C:\ContribFillerTests\default-repo",
        2,
    ))));
    assert_eq!(app.step_rows()[StepId::Paint.index()].glyph, StepGlyph::Done);
    assert_eq!(app.handover.tick(StepId::Paint), 1.0);
    assert_eq!(app.handover.light(), None);
}
