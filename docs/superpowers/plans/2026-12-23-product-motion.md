# Product Motion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every change in section 5 of the spec gets a transition with the rules of section 4, so that the whole app moves like Explore, and the app is still when nobody touches it.

**Architecture:** Widgets keep their own springs in the widget tree and ask for their own frames. What the app must know (drawer, modal, step change, Explore open, counters, flights, hand-over) lives in small pure modules stepped by `AnimationTick`. Content fades "through glass": the shell draws the same glass over it with an opacity, on the GPU only.

**Tech Stack:** Rust 1.100.1, iced 0.14.2 (wgpu and the vendored tiny-skia). Package `git-canvas-desktop`, sources in `crates/desktop/src`.

**Spec:** `docs/superpowers/specs/2026-12-23-product-motion-design.md`. Mockup: `docs/superpowers/mockups/2026-12-23-product-motion.html` (level "Vừa", "Đứng yên").

## Global Constraints

- `#![forbid(unsafe_code)]`; no new dependency; nothing in `crates/core` changes; no workflow rule, text or layout at rest changes.
- UI text is Vietnamese; code, comments, tests and commit messages are English. Colours only in `theme.rs`.
- Springs are critically damped, no overshoot. Stiffness: 130 panels, blocks, rows, banners; 170 zoom-like growth; 380 selection bars; 420 switches and marks; 300 opening and 500 closing of drawer, modal and menus. A new target keeps the present place and speed.
- Blocks travel at most 24 px sideways and 18 px up or down. Things that arrive together follow each other by 28 ms, at most 8 of them; the rest comes with the eighth.
- What arrives takes input from its first drawn frame, at the place where it is drawn. What leaves takes no input from its first frame.
- Reduced motion: every change is immediate. First layout, window resize, restored state: nothing travels.
- Software renderer (`App.software_gpu`, or `Renderer::Secondary` in a widget): rows 6, 7, 8, 12, 13, 14, the tick of row 10 and the block slide of row 3 move; rows 1, 2, 4, 5, 9, 11 and the light of row 10 show their end state at once.
- At rest nothing asks for a frame. Nothing asks for frames off screen or minimised.
- Text has its contrast floors at rest and once it has arrived; fading text may be below them for at most 250 ms.
- Hold-to-confirm rules and all disabled states stay exactly as they are.
- `app.rs` has 8130 lines: new logic goes into its own module with its own tests; `app.rs` only wires it.
- One cargo command at a time per worktree, always `--locked`: the focused test while working, then once before the commit `cargo test -p git-canvas-desktop --locked` and `cargo clippy -p git-canvas-desktop --all-targets --locked -- -D warnings`.

## Review Focus

- Clicking Explore, a step and Explore again within 200 ms: turns round from where things are, no jump, no panel left half faded (Tasks 7, 8).
- A second press on "Tạo commit" while the ticks run: never starts a second batch (Task 10).
- Clearing or auto-filling hundreds of days: no freeze, and the list is right afterwards (Task 6).
- Resizing across the 1280 px rail width, minimising, or switching "Giảm chuyển động" on in the middle of a transition: lands on the end state (Tasks 7, 8, 11).
- A banner that appears between press and release of the button below it: the click still lands on that button (Task 5).

## Lanes and order

| Wave | product-motion (`motion/product`) | explore-lane-b (`motion/lane-a`) | explore-lane-c (`motion/lane-b`) |
|---|---|---|---|
| 0 | Task 1 | | |
| 1 | Task 2, then 7, then 8 | Task 3, then 4 | Task 5, then 6 |
| 2 | | Task 9 | Task 10 |
| 3 | Task 11, then measuring | | |

A lane is merged into `motion/product` after its review is clean. After Task 11 the whole branch gets a final review.

---

### Task 1: Shared springs, drawer, modal, counters, still background

**Files:** Modify `motion.rs`, `anim.rs`, `app.rs` (default of `motion_background`), tests that count on the old times or the old default.

**Interfaces — Produces** (in `motion.rs`):

```rust
pub const GLIDE_STIFFNESS: f32 = 130.0;
pub const GROW_STIFFNESS: f32 = 170.0;
pub const MARK_STIFFNESS: f32 = 420.0;
pub const OPEN_STIFFNESS: f32 = 300.0;
pub const CLOSE_STIFFNESS: f32 = 500.0;
pub const ARRIVE_X: f32 = 24.0;
pub const ARRIVE_Y: f32 = 18.0;
pub const ARRIVE_STEP_SECS: f32 = 0.028;
pub const ARRIVE_MAX: usize = 8;
impl Spring { pub fn set_stiffness(&mut self, stiffness: f32); }   // value and velocity stay
/// A spring over a share of a way, `0.0..=1.0`. Lands within 0.0005 of its target when slower than 0.01 per second.
pub struct Progress;                                               // Debug Clone Copy PartialEq
impl Progress {
    pub fn new(at: f32, stiffness: f32) -> Self;
    pub fn aim(&mut self, target: f32);
    pub fn aim_with(&mut self, target: f32, stiffness: f32);
    pub fn step(&mut self, dt: f32);
    pub fn snap(&mut self);
    pub fn value(&self) -> f32;                                    // clamped to 0..=1
    pub fn target(&self) -> f32;
    pub fn is_settled(&self) -> bool;
}
/// Share of the way of the `index`-th thing that arrives, `secs` after the first one started.
pub fn arrived(secs: f32, index: usize, stiffness: f32) -> f32;    // 1 - (1 + wt)e^(-wt), t = secs - 0.028 * min(index, 7)
/// Seconds after which all of `ARRIVE_MAX` things are within 0.0005 of their place.
pub fn arrival_secs(stiffness: f32) -> f32;
```

`AnimState`: `drawer` and `modal` are `Progress`, opened with 300 and closed with 500; `drawer_eased()` / `modal_eased()` return `value()`, `is_drawer_visible()` / `is_modal_visible()` stay. The four fields `drawer_progress`, `drawer_target`, `modal_progress`, `modal_target` go. `commits` and `ahead` counters are `Spring` with 130, in place of `COUNTER_LERP_RATE`. `OVERLAY_IN_SECS` and `OVERLAY_OUT_SECS` stay for toasts and the hold button. `motion_background` starts `false`.

- [ ] **Step 1: Failing tests** in `motion.rs`:

```rust
#[test] fn progress_lands_exactly_and_never_overshoots()        // 0 -> 1 at 130, 16 ms steps: monotone, <= 1.0, == 1.0 and settled within 1.2 s
#[test] fn progress_turned_round_keeps_place_and_speed()        // after 100 ms aim(0): value differs from the previous frame by < 0.03 and first keeps rising or stops, never jumps
#[test] fn progress_is_the_same_at_30_and_144_hz()              // |a - b| < 0.001 after 300 ms
#[test] fn arrivals_follow_by_28_ms_and_the_ninth_comes_with_the_eighth()  // arrived(t, 8, k) == arrived(t, 7, k); arrived(0.028, 1, k) == 0.0; arrived(t, 0, k) == arrived(t + 0.028, 1, k)
```
and in `anim.rs`: `drawer_opens_and_closes_on_a_spring_without_a_jump_when_reversed`, `modal_...` the same, `closing_is_quicker_than_opening` (time to `value` within 0.05 of the end), `counters_run_on_a_spring_and_land_on_the_number`, `reduced_motion_snaps_drawer_modal_and_counters`; in `app.rs`: `the_background_stands_still_by_default` (`!App::...motion_background`, `!drift_running()`, `surface_needs_frames()` false) and `the_drift_can_be_switched_on`.
- [ ] **Step 2:** run them, see them fail. **Step 3:** implement. **Step 4:** adapt older tests that pinned 250/167 ms or drift on by default; a test that is about drift switches it on first. Name each adapted test in the report. **Step 5:** whole suite, clippy, commit `feat(desktop): run drawer, modal and counters on springs and keep the background still`.

### Task 2: Fading through glass

**Files:** Create `widgets/veil.rs`; modify `views/glass.wgsl`, `views/glass_gpu.rs`, `views/shell.rs`, `widgets/mod.rs`.

iced has no opacity for a group. On the GPU the shell can draw its own glass over content once more, only where something fades, with an opacity (as the boot screen's cover does). That fades texts, icons and controls together. One extra pass per frame for all veils together, and none when there is no veil.

**Interfaces — Produces:**

```rust
// widgets/veil.rs
pub const MAX_VEILS: usize = 24;
pub struct Veil { pub bounds: Rectangle, pub alpha: f32 }          // window coordinates; alpha 1.0 hides
/// Content seen at `opacity` (0..=1). At 1 it adds nothing; at 0 it draws nothing. Layout and input are the content's own.
pub fn faded<'a, M: 'a>(content: impl Into<Element<'a, M>>, opacity: f32) -> Element<'a, M>;
/// For widgets that fade themselves: veil `bounds` (layout coordinates, scroll and translation resolved by the caller) in this frame.
pub fn push(bounds: Rectangle, opacity: f32);
pub fn take() -> Vec<Veil>;                                        // the shell, after drawing its children
// views/glass_gpu.rs
impl Uniforms { pub fn with_panel_opacity(self, opacity: &[f32]) -> Self; }   // default 1.0 each
pub fn draw_veils(renderer: &mut Renderer, bounds: Rectangle, uniforms: Uniforms, veils: &[Veil]);
```

Rules: veils are cut to the viewport of the scrollable they are in; past `MAX_VEILS` content is shown at full; the software renderer draws content at full for any opacity above 0; a panel's opacity fades its glass, rim and shadow together; the wallpaper noise and waves are the same in both passes, so a veil at 1 over nothing changes no pixel by more than 1 of 255.

- [ ] **Step 1: Failing tests.** `glass_gpu`: `the_shader_parses_and_validates` and the byte-layout test cover the new fields; with the existing offscreen renderer in `tests/render`: `a_full_veil_gives_back_the_bare_glass` (white quad under a veil of 1.0: every pixel within 1/255 of the glass without the quad), `half_a_veil_lets_half_through`, `outside_the_veil_nothing_changes`, `a_panel_at_opacity_zero_is_wallpaper`. `veil.rs`: `past_24_veils_content_is_shown`, `a_veil_in_a_scrollable_is_cut_to_the_viewport`, `at_full_opacity_no_veil_is_pushed`, `clicks_reach_faded_content`. `shell.rs`: `no_veil_no_extra_pass`, `veils_do_not_leak_into_the_next_frame`.
- [ ] **Step 2:** see them fail. **Step 3:** implement; add a second instance of the pipeline's uniform slot for the veil pass (the boot cover keeps its own). **Step 4:** suite, clippy, commit `feat(desktop): fade content through the glass`.

### Task 3: Buttons, switch and checkbox

**Files:** Create `widgets/tick.rs`, `widgets/switch.rs`, `widgets/check.rs`; modify `widgets/pressable.rs`, `widgets/hold_button.rs`, `views/guide_zone.rs`, `views/autofill_modal.rs`, `views/paint_toolbar.rs`, `views/steps/step_commits.rs`.

**Interfaces — Produces:**

```rust
/// The tick, drawn up to `progress` of its length, short arm first, inside `bounds`.
pub fn draw_tick(renderer: &mut Renderer, bounds: Rectangle, progress: f32, color: Color, width: f32);   // tick.rs
pub fn switch<'a, M: Clone + 'a>(on: bool, on_toggle: Option<M>) -> Switch<'a, M>;          // .size(f32) as toggler
pub fn check<'a, M: Clone + 'a>(on: bool, label: &'a str, on_toggle: Option<M>) -> Check<'a, M>;  // .size, .spacing, .text_size, .font
```

- Hover lifts the surface of a `pressable` and a `hold_button` by 1 px (spring 420); the label and the layout stay; a pressed or disabled button is not lifted; `ButtonKind::Row` and `Segment` lie on a sliding bar and do not lift.
- The switch knob glides (420) and its track colour fades (`FADE_SECS`); the tick is drawn with 420 and undrawn when switched off; box colour fades. Same size, colours at rest, click area (label included), touch, `operate`, disabled looks and wave rim as today's `acted(toggler | checkbox)`; both note the place of the action.
- [ ] **Step 1: Failing tests** with `widgets/test_rig.rs`: `hover_lifts_the_surface_by_one_pixel_and_not_the_label`, `a_disabled_button_does_not_lift`, `the_knob_glides_and_turns_round_mid_way`, `the_tick_is_drawn_in_order`, `a_click_on_the_label_toggles`, `disabled_takes_no_click`, `rest_asks_for_no_frame` (switch, check, button), `reduced_motion_jumps`, `at_rest_the_pixels_equal_the_old_control` (iced's toggler and checkbox with the app's styles, largest channel difference 8).
- [ ] **Step 2:** fail. **Step 3:** implement and replace all call sites of `toggler(` and `checkbox(` outside tests. **Step 4:** suite, clippy, commit `feat(desktop): lift buttons and draw switches and ticks in motion`.

### Task 4: Dropdown and text field

**Files:** Create `widgets/dropdown.rs`, `widgets/field.rs`; modify `views/hero.rs`, `views/steps/step_repo.rs`, `views/steps/step_sync.rs`, `views/steps/step_commits.rs`, `views/autofill_modal.rs`.

**Interfaces — Produces:**

```rust
pub fn dropdown<'a, T, M>(options: Vec<T>, selected: Option<T>, on_select: impl Fn(T) -> M + 'a) -> Dropdown<'a, T, M>
where T: ToString + PartialEq + Clone + 'a, M: Clone + 'a;   // builders as pick_list uses them today: placeholder, padding, text_size, font, width, style, menu_style
/// iced's text_input or text_editor with its border and glow drawn by us, so that focus, hover and disabled fade in 83 ms.
pub fn field<'a, M: 'a>(input: impl Into<Element<'a, M>>, enabled: bool) -> Element<'a, M>;
```

- The menu opens out of its field: scale 0.94 to 1 from the edge next to the field, 8 px of way, fade, spring 300; closing 500 with the rows still drawn and dead to input. It opens upwards when there is more room above, scrolls when long, closes on a choice, a click outside or Escape. The click outside does not also hit what is under it, as today. Ctrl+wheel over the field steps the choice, as iced does.
- `field` keeps ids, focus, Tab order, selection, clipboard and IME: it wraps, it does not replace.
- [ ] **Step 1: Failing tests:** `opens_from_the_edge_of_its_field`, `turned_round_mid_way_it_does_not_jump`, `a_choice_on_the_first_frame_is_published`, `a_closing_menu_takes_no_click`, `opens_upwards_at_the_bottom_of_the_window`, `escape_and_a_click_outside_close_it`, `hundreds_of_options_scroll`, `focus_fades_the_border_in_83_ms`, `focus_by_id_still_works` (`REPO_PATH_INPUT_ID`), `rest_asks_for_no_frame`, `reduced_motion_jumps`, `at_rest_the_pixels_equal_the_old_control`.
- [ ] **Step 2:** fail. **Step 3:** implement, replace every `pick_list(` and wrap every `text_input(` and `text_editor(` outside tests. **Step 4:** suite, clippy, commit `feat(desktop): open dropdowns out of their field and fade field focus`.

### Task 5: Banners that open their place

**Files:** Create `widgets/notice.rs`; modify `views/steps/{mod,step_sync,step_repo,step_paint,step_commits,step_push}.rs`, `views/autofill_modal.rs`.

**Interfaces — Produces:**

```rust
pub struct Notice { pub text: String, pub accent: Color }
/// `content` with a banner under it, `gap` px apart, while `notice` is some. Always the same tree shape, so it can open and close.
pub fn with_notice<'a, M: 'a>(content: Option<Element<'a, M>>, notice: Option<Notice>, gap: f32) -> Element<'a, M>;
```

- Looks at rest exactly as `banner(...)` does now, also its place and the spacing around it. The height opens on 130 and pushes what is below; the text and fill fade in over 0.2 s drawn with their own alpha (no veil). When the notice goes, its last text stays while the place closes. A changed text cross-fades in place; the height glides to the new one.
- First layout, a step just entered, resize: at its end state.
- While a mouse button or finger is down anywhere, a place that is about to open or close waits for the release.
- Applies to every `banner(` call site, "Nguồn"/result strips that come and go in `step_push.rs`, and `activity_status_strip` in the inspector.
- [ ] **Step 1: Failing tests:** `opens_its_place_and_pushes_what_is_below`, `closes_with_its_last_text`, `turned_round_mid_way`, `present_at_the_first_layout_it_is_simply_there`, `waits_for_the_release_of_a_press` (press on a button below, notice arrives, release: the button publishes), `at_rest_the_pixels_equal_banner`, `rest_asks_for_no_frame`, `reduced_motion_jumps`, `software_renderer_jumps`.
- [ ] **Step 2:** fail. **Step 3:** implement and replace call sites. **Step 4:** suite, clippy, commit `feat(desktop): let banners open and close their place`.

### Task 6: Lists whose rows move

**Files:** Create `widgets/moving_list.rs`; modify `views/steps/step_paint.rs` (`draft_list`), `views/steps/step_commits.rs` (`commits_detail` rows).

**Interfaces — Produces:**

```rust
pub struct Cell { pub text: String, pub font: Font, pub size: f32, pub color: Color, pub width: Length, pub wrap: bool }
pub struct Row { pub key: u64, pub cells: Vec<Cell>, pub ticked: Option<f32> }   // ticked: Task 10 sets the progress of a tick at the right edge
pub fn moving_list<'a, M: 'a>(rows: Vec<Row>, look: Look) -> Element<'a, M>;
pub enum Look { Grouped, Table }        // the paddings and hairlines of grouped_list, and of the dry-run table
pub fn row_key(parts: &[&str]) -> u64;
```

- The widget draws its texts itself, so a removed row can still be drawn and every row has its own alpha. Keys: the date; for the dry run date, time and a running number among equals.
- A new row opens its height (130) and fades in; a removed one fades and its place closes; rows between glide. Arrivals 28 ms apart, at most 8 steps. Only rows that are on screen before or after the change move, at most 24; everything else is put in place in the same frame. More than 24 changes at once: visible rows fade together, no order.
- Texts are shaped once per row and width, not every frame; 1000 rows lay out without shaping again when nothing changed.
- The empty message and the list swap through a fade.
- [ ] **Step 1: Failing tests:** `a_new_row_opens_its_place`, `a_removed_row_fades_and_the_rest_close_up`, `rows_are_known_by_key_not_by_place`, `at_most_24_rows_move`, `clearing_400_rows_lands_right` (final layout height equals a fresh list's, no removed row left in the state), `two_changes_in_a_row_mid_way`, `off_screen_rows_do_not_ask_for_frames`, `rows_with_the_same_key_twice_do_not_panic`, `unchanged_rows_are_not_shaped_again` (count through a test counter), `at_rest_the_pixels_equal_the_old_list` for both looks, `reduced_motion_jumps`, `software_renderer_jumps`.
- [ ] **Step 2:** fail. **Step 3:** implement, replace both lists. **Step 4:** suite, clippy, commit `feat(desktop): move list rows to their new places`.

### Task 7: Step change

**Files:** Create `stage.rs`; modify `anim.rs`, `views/steps/mod.rs` (`Stagger`), `app.rs` (`view_detail_area`, `view_inspector`, calls of `start_stage_transition`).

**Interfaces — Consumes:** `veil::faded`, `motion::{arrived, arrival_secs, ARRIVE_*}`. **Produces:**

```rust
pub const LEAVE_SECS: f32 = 0.08;
pub struct StageChange;                       // in AnimState as `stage: Option<StageChange>`
impl StageChange {
    pub fn new(from: StepId, sign: f32, from_y: Option<f32>, seen: f32) -> Self;   // seen: opacity of the old content now
    pub fn shown(&self, target: StepId) -> StepId;        // `from` during the first LEAVE_SECS, then `target`
    pub fn block(&self, index: usize) -> BlockPose;       // BlockPose { x, y, opacity }
    pub fn step(&mut self, dt: f32) -> bool;              // false when over
}
impl AnimState { pub fn start_stage_transition(&mut self, from: StepId, direction: Direction, from_y: Option<f32>); }
```

- Old blocks leave towards `-sign` by at most 24 px and fade in 80 ms; then the new ones come from `24 * sign` px with 130, 28 ms apart, fading in within 200 ms; `y` starts at `(clicked y - block y) * 0.1`, at most 18 px either way, 0 without a click. `Stagger::block` takes the pose; opacity through `veil::faded`. The title of the inspector fades with block 0.
- The action row at the bottom of the inspector belongs to the new step from the first frame and does not move. The old content is inert.
- A change in the middle of another starts from what is seen. A change to the same step does nothing. Software renderer: today's slide, no leaving phase.
- [ ] **Step 1: Failing tests:** `old_content_leaves_then_new_arrives`, `blocks_come_from_the_side_of_the_new_step`, `the_clicked_row_sets_the_height_they_come_from`, `a_change_mid_way_starts_from_what_is_seen`, `three_quick_changes_end_on_the_last_step`, `the_action_row_is_the_new_steps_at_once`, `old_content_takes_no_click`, `a_click_on_an_arriving_block_works` (click at its drawn, shifted place), `after_the_change_no_frames`, `reduced_motion_has_no_change`, `software_renderer_only_slides`.
- [ ] **Step 2:** fail. **Step 3:** implement. **Step 4:** suite, clippy, commit `feat(desktop): hand one step over to the next in motion`.

### Task 8: Explore grows out of the heatmap

**Files:** Modify `views/shell.rs`, `anim.rs`, `app.rs` (`view`, `needs_animation_frames`, entering and leaving), split the shell's layout maths into a new `views/shell_stage.rs`. The Explore bench and tests that call `two_column` move to `shell` too.

**Interfaces — Consumes:** Task 2's `with_panel_opacity`, `veil`. **Produces:**

```rust
// one shell in place of three_column and two_column
pub struct ShellProps<'a, M> { pub sidebar: Element<'a, M>, pub rail: Element<'a, M>,
    pub steps: Option<(Element<'a, M>, Element<'a, M>)>,          // center, inspector
    pub map: Option<Element<'a, M>>, pub stage: f32,              // 0 steps, 1 Explore
    pub scale: f32, pub surface: SurfaceInput<'a> }
pub fn shell<'a, M: 'a>(props: ShellProps<'a, M>) -> Element<'a, M>;
// shell_stage.rs, pure
pub struct Pose { pub rect: Rectangle, pub glass: f32, pub content: f32 }
pub fn poses(size: Size, hero_h: f32, stage: f32) -> StagePoses;  // side, hero_or_map, detail, inspector: Pose each; which of hero and map is drawn
impl AnimState { pub fn set_exploring(&mut self, open: bool); pub fn explore_stage(&self) -> f32; }  // Progress, 170
```

- The view passes `steps` while `stage < 1` and `map` while `stage > 0`; at rest only one is built. A slot that is `None` keeps its widget tree, so scroll positions, focus and the like survive a visit to Explore.
- The hero panel's rectangle goes to the map's. Its content fades out over `stage` 0 to 0.35; the map, laid out once at its final size and place and cut to the growing rectangle, fades in over 0.35 to 0.8. Detail moves down and inspector right by at most 60 px, glass and content gone by 0.35. Leaving is the same way back.
- Below 1280 px the side column widens from 64 to 232 with `stage`; rail and sidebar swap through a fade at 0.35.
- Input goes to the target of the change from its first drawn frame and to nothing that leaves; `SelectStep` during opening turns round. Explore's own `is_open` stays the truth for messages.
- Resize, first layout, reduced motion, software renderer: `stage` is 0 or 1 at once.
- [ ] **Step 1: Failing tests:** `poses_at_0_and_1_equal_the_old_columns` (old widths for 1024, 1279, 1280, 1360, 1900 px), `the_hero_grows_without_a_step` (each edge moves one way only, at most 60 px a frame at 60 Hz on 1360x860), `turned_round_mid_way_no_edge_jumps`, `scroll_positions_survive_explore` (detail and inspector), `a_half_filled_field_keeps_text_and_focus_state`, `leaving_panels_take_no_click`, `the_map_is_laid_out_once` (its size never changes during the change), `at_rest_only_one_side_is_built`, `resize_mid_way_lands`, `reduced_motion_mid_way_lands`, `after_the_change_no_frames`, `glass_panels_never_exceed_max_panels`.
- [ ] **Step 2:** fail. **Step 3:** implement; remove `three_column` and `two_column`. **Step 4:** suite, clippy, commit `feat(desktop): grow Explore out of the heatmap panel`.

### Task 9: The painted square flies to the draft badge

**Files:** Create `flight.rs` (state and layer widget); modify `motion.rs` (places), `anim.rs` (draft counter), `views/hero.rs`, `app.rs` (`HeatmapPaint`, badge, `view`).

**Interfaces — Produces:**

```rust
// motion.rs
pub enum Place { DraftBadge }
pub fn note_place(place: Place, bounds: Rectangle);     // as drawn, window coordinates
pub fn place(place: Place) -> Option<Rectangle>;
// flight.rs
pub const MAX_FLIGHTS: usize = 4;
pub const DRAG_GAP: Duration = Duration::from_millis(300);
impl Flights { pub fn launch(&mut self, now: Instant, from: Point, to: Rectangle, color: Color, drag: bool) -> bool;
    pub fn step(&mut self, now: Instant) -> usize /* landed */; pub fn is_empty(&self) -> bool; pub fn clear(&mut self) }
pub fn flight_layer<'a, M: 'a>(flights: &'a Flights) -> Element<'a, M>;   // takes no input
```

- The square starts at the cell's size and place in the colour of its new level, travels on 110 to the badge, shrinks to half and fades to 0.2 as it lands. Launched by `HeatmapPaint` (click, keyboard, drag), not by erase, wheel, Auto-fill or a paint that changed nothing.
- The badge's number runs on `Spring` 130. Its target is the draft's true total whenever no square is in the air or one has just landed. Tooltip, buttons, caption and all logic use the true total.
- The badge grows from 0.94 with a fade when the draft was empty and leaves the same way; the place is noted also while it is empty.
- The repository card's counters already run on the same spring (Task 1).
- [ ] **Step 1: Failing tests:** `a_click_launches_one_square`, `a_drag_launches_at_most_one_in_300_ms_and_four_at_once`, `erase_wheel_autofill_launch_none`, `the_number_counts_when_the_square_lands`, `the_true_total_is_right_at_once`, `erasing_counts_down_at_once`, `the_first_square_has_a_place_to_go`, `leaving_for_explore_clears_flights`, `none_on_the_software_renderer`, `none_with_reduced_motion`, `after_landing_no_frames`.
- [ ] **Step 2:** fail. **Step 3:** implement. **Step 4:** suite, clippy, commit `feat(desktop): send painted cells to the draft badge`.

### Task 10: Finished steps hand over, commits get their ticks

**Files:** Create `handover.rs`, `commit_ticks.rs`; modify `views/sidebar.rs`, `views/steps/step_push.rs`, `app.rs`.

**Interfaces — Consumes:** `tick::draw_tick`, `moving_list::Row.ticked`, `AnimState::start_stage_transition`. **Produces:**

```rust
// handover.rs
impl HandOver { pub fn arm(&mut self, step: StepId); pub fn observe(&mut self, marks: [StepGlyph; 5]) ; pub fn step(&mut self, dt: f32);
    pub fn tick(&self, step: StepId) -> f32; pub fn light(&self) -> Option<(StepId, StepId, f32)>; pub fn is_active(&self) -> bool; pub fn snap(&mut self) }
// commit_ticks.rs
pub const MOST_SECS: f32 = 0.6;
impl CommitTicks { pub fn new(preview: PreviewResponse) -> Self; pub fn row(&self, index: usize) -> f32; pub fn step(&mut self, dt: f32) -> bool /* false: over */ }
```

- A step is armed by an action of the person: fetch by the person (not the boot fetch), binding or initialising a repository and saving the origin or author, painting or Auto-fill, creating commits, pushing. When the mark of an armed step turns to `StepGlyph::Done`, its tick is drawn (420) and one point of light runs from its row to the next (60, at most 0.6 s); then it is disarmed. Every other change to `Done` just shows. Step 5 has no next: tick only. The rail shows the tick and no light.
- The four marks of the push checklist draw their tick when their state turns good while on screen.
- After `ExecuteCommitsCompleted(Ok)` state changes as today, at once. `App.commit_ticks` keeps the preview that was on screen, and the view shows step 4's detail and inspector, inert, with ticks 28 ms apart on the visible rows; then `start_stage_transition(Commits, Forward, ..)` runs. It ends after at most 0.6 s, or at once on any mouse press, wheel or key (`Message::EndCommitTicks` from a listener that only exists meanwhile); that event does what it does anyway, except on the inert content.
- No ticks: a failed batch, not on step 4 (or in Explore) when the reply came, reduced motion, software renderer. Then as today.
- [ ] **Step 1: Failing tests:** `a_mark_that_turns_done_by_the_person_draws_and_hands_over`, `boot_and_reload_only_show_ticks`, `step_3_waits_until_it_is_left`, `undone_and_done_again_plays_again`, `step_5_has_no_light`, `ticks_run_then_step_5_arrives`, `a_second_press_on_create_does_not_create_again` (send `ExecuteCommits` and click the button's place while ticks run: one service call), `any_press_key_or_wheel_ends_the_ticks`, `a_failed_batch_shows_no_tick`, `at_most_600_ms_for_100_rows`, `going_to_explore_ends_the_ticks`, `software_and_reduced_motion_go_straight_to_step_5`, `after_it_no_frames`.
- [ ] **Step 2:** fail. **Step 3:** implement. **Step 4:** suite, clippy, commit `feat(desktop): hand finished steps over and tick created commits`.

### Task 11: A walk through the whole app, and the bench

**Files:** Create `motion_walk_tests.rs`, `motion_bench.rs`; modify `main.rs`, `Cargo.toml` only if a feature flag is needed (reuse `explore-bench`), `README.md` (one line on "Nền chuyển động" being off by default, if it says otherwise).

- The walk: fixed seeds, `MOTION_WALK_SEEDS` (default 12) x `MOTION_WALK_STEPS` (default 120), under a minute in debug. Steps, Explore, drawer, modal, painting, erasing, clearing, Auto-fill, preview, successful and failed commit and push replies, errors that open banners, sizes on both sides of 1280, minimise and restore, reduced motion on and off, 0 to 400 ms between actions. After every action: no panic, the view builds and lays out, the shown step is the session's or a leaving one. After every session, 3 s of frames later: `needs_animation_frames()` is false, `surface_needs_frames()` is false, a redraw of the real view asks for no further frame, and pixels and layout equal those of a fresh view of the same state.
- The bench: `git-canvas-desktop --motion-bench <csv> [--software] [--size WxH]`, the real `App` with sample data, a temporary storage folder, no `gh`, no network, never the owner's settings. Phases: Explore in and out five times, all step changes forth and back, painting by dragging, clearing 300 days, drawer five times, modal five times, rest. Same CSV columns, 60 s hard stop and self-closing as `explore/bench`. Rest phase: 0 frames.
- [ ] **Step 1:** write the walk; see it find or not find faults; fix what it finds at its root, each with a focused test. **Step 2:** the bench with tests for its script (total under 60 s, phases in order) and `the_bench_never_touches_the_owners_folders`. Do not run it: the coordinator does. **Step 3:** suite, clippy with and without `--all-features`, commit `test(desktop): walk through the whole app and measure its motion`.

After Task 11 the coordinator measures, then a fresh reviewer reads the whole branch.
