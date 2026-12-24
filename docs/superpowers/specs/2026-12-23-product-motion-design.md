# Design: one motion for the whole app

**Date:** 2026-12-23
**Status:** approved by the owner on 2026-12-23; read by a fresh builder before, whose questions are settled below. The owner tried the mockup and chose the level "Vừa" and a background that stands still at rest. Lines marked **[call]** are the coordinator's, not the owner's.
**Mockup:** `docs/superpowers/mockups/2026-12-23-product-motion.html` (switches: "Mới", "Vừa", "Đứng yên"). Where this text and the mockup differ, this text wins.
**Supersedes:** in `2026-12-18-liquid-glass-motion-design.md`: "Nền chuyển động" on by default, and the fixed 250/167 ms of drawer and modal. Its anti-goals, wave strengths and limits stay in force, and its contrast floors with the one exception in section 7. `2026-12-22-refresh-motion-design.md` stays as it is.

## 1. Intent

The owner likes how Explore moves and wants the older parts of the app brought in line with it, and motion wherever the person uses or clicks something, so that the app feels like one product. Today Explore moves on springs and grows out of what was clicked. Around it many things still change at once, or run on fixed times.

## 2. Goals

1. Every change in section 5 has a transition, and all of them share the rules of section 4.
2. Motion says where something came from: it starts at the control the person used.
3. It never slows anyone down: what is new can be used at once, also while it still moves.
4. Nothing moves while nobody touches the app and no work runs.
5. Frame times keep the limits of Explore: p95 16.7 ms on the GPU, 33 ms on tiny-skia.

**Non-goals:** new features; changes to `crates/core`, workflow rules, texts or layout; new motion inside Explore's map and cards; the boot screen; sound; new dependencies.

**Anti-goals:** a click that has to wait for an animation; text that bends or is hard to read while it moves; tiring motion while painting many cells; a hold-to-confirm that becomes easier to trigger; frames asked for at rest.

## 3. Approaches

**How much motion** (the owner picked from the mockup):

1. "Nhẹ": only the sudden changes get a transition. Least risk, but the difference is hard to see.
2. **"Vừa" (chosen).** Also: panels turn into one another, things come out of the clicked place, a painted cell flies to the total, a finished step hands over to the next.
3. "Rõ": longer ways and softer springs. Tiring when painting many cells.

**How it is built [call]:**

1. **Springs inside the widgets (chosen).** Each widget keeps its springs in the widget tree and asks for its own frames, as `selection_bar`, `pressable` and Explore's map do. No message and no rebuilt view per frame, and a view rebuild does not cut a motion.
2. One animator in the app, driven by `AnimationTick`. Easy to follow, but it rebuilds the whole view on every frame.
3. Copies of old and new content animated on a layer above. General, but doubles the drawing and loses focus and input.

`AnimState` stays for what the app itself must know (drawer, modal and step change), with springs in the place of times.

## 4. Shared rules

- **Springs:** critically damped, no overshoot, from `motion::Spring`. A new target keeps the present place and speed.
- **Stiffness:** 130 for panels, blocks, rows and banners; 170 for zoom-like growth; 380 for selection bars (as now); 420 for switches and marks; 300 to open and 500 to close drawer, modal and menus. They live as named constants in `motion.rs`.
- **Way:** blocks travel at most 24 px sideways and 18 px up or down. Panels travel as far as they must.
- **Order:** things that arrive together follow each other by 28 ms, at most 8 of them; the rest comes with the eighth.
- **Leaving is quicker than arriving,** and what leaves takes no input from its first frame.
- **Input at once:** what arrives takes clicks and keys from its first frame, at the place where it is drawn.
- **Two exceptions, for safety [call]:** "Tạo N commit" comes up where "Xem trước" was pressed, so for 500 ms after that press it takes no click: the second half of a double click must not create commits. And a frame adds at most 100 ms to a hold, so a window that stood still cannot push, undo or clear by itself.
- **Origin:** the point of the last action (`motion::note_action`). The app does not know a place for most keyboard actions (its buttons take no focus); then things arrive from the direction of travel only, or out of their own centre.
- **Reduced motion:** every change is immediate, as in Explore. Every row of section 5 passes through this switch.
- **Software renderer [call]:** rows 6, 7, 8, 12, 13, 14, the tick of row 10, and the block slide of today for row 3. Rows 1, 2, 4, 5, 9, 11 and the light of row 10 show their end state at once: they redraw large areas on the CPU.
- **Window resize, first layout, restored sessions:** nothing travels; things are put in place.

## 5. What moves

| # | Where | Today | New |
|---|---|---|---|
| 1 | Open "Khám phá" | panels are replaced at once | the heatmap panel grows over the detail and right panels until it is the map; those two fade while moving away by at most 60 px; the map fades in as it was left; the first time in a session its nodes come out of "GitHub", as they do now |
| 2 | Leave "Khám phá" | replaced at once | the same way back, from wherever it is |
| 3 | Change step | blocks slide 16 px in 240 ms; the old content is gone at once | the old blocks fade in the direction of travel; the new ones arrive from the side of the new step and slightly from the height of the clicked row |
| 4 | Lists: painted days, dry run | rows appear, vanish and jump | a new row opens its place and fades in; a removed one fades and the others close up |
| 5 | Banners, warnings, results | appear at once and push what is below | the place opens with a spring while the text fades in; the reverse when it goes |
| 6 | Switches and checkboxes | change at once | the knob glides, the colour fades, the tick is drawn |
| 7 | Dropdowns | open at once | open out of their field in place, 0.94 to 1 in size, with a fade; closing is quicker |
| 8 | Buttons | press dips to 0.97 | the dip stays; on hover the surface lifts by 1 px; the label keeps its place |
| 9 | Paint a cell | pop, wave, count | also a small square in the cell's colour flies to the badge "Nháp: N commit", whose number starts counting when it lands |
| 10 | A step becomes done | the mark changes at once | the tick is drawn, and one point of light runs down to the next step; the four marks of the push checklist draw theirs too |
| 11 | Dry run becomes commits | the list is gone and step 5 shows at once | the ticks run down the visible rows, 28 ms apart, then step 5 arrives |
| 12 | Drawer, modal | fixed times | springs, so opening and closing can be reversed smoothly |
| 13 | Text fields | focus changes at once | border and glow fade in 83 ms |
| 14 | Counters of the repository card and the draft badge | the card counts, the badge jumps | the same spring for all of them |

Selection bars, waves, toasts, the hold button, the refresh veil and the existing cell effects already follow the rules and stay.

### Details that matter

- **1 and 2.** The map is laid out once, at its final size; only the glass, the clip and the opacity move. The step, the scroll positions and the half-filled fields are as they were when the person comes back. (Today the scroll positions are lost, because Explore replaces the widget trees of the steps; this has to be built.) Going there and back quickly turns round in mid-way without a jump. In a narrow window the sidebar shows as a rail in the steps and in full in Explore: it widens with the same spring.
- **4.** At most 24 rows that are on screen move; all others are put in place. "Xóa nháp" on hundreds of days fades the visible rows together. Rows are told apart by their date or commit, not by their position.
- **5.** The control under the pointer must not slip away between press and release: a banner that opens above a pressed button waits for the release **[call]**.
- **9.** The mockup sent the square to the big total. In the app that number is what GitHub reports, and painting must not change it, so the square goes to the draft badge **[call]**. When the draft was empty, the badge grows in where the square lands. Squares come from painting by click, drag or keyboard, not from erasing, the wheel or Auto-fill, which has its own cascade. While dragging, at most one starts every 300 ms and at most 4 are under way **[call]**. The draft itself is always right at once; only the badge's display counts.
- **10.** The step one is on shows a dot, not a tick, and step 3 counts as done from its first cell. So the hand-over plays when the mark turns from dot to tick: when the person or the app leaves the finished step, or at once for a step that is not selected **[call]**. It plays once, and again only after the step was undone in between. It needs an action of the person, also one whose answer comes later (sync, choosing the repository, commit, push). What is done already at the start, after a reload or by the first fetch just shows its tick.
- **11.** It starts only once the commits really exist; a failure shows no tick. The app's state moves on at once as today. Only the view stays on step 4 for the ticks, at most 0.6 s, and any click, key or scroll ends that wait at once **[call]**. The controls of step 4 are dead from the moment the commits exist, so a second click can never create them again; a click elsewhere (another step, Explore, a cell) does what it always does. The mockup waited about 0.75 s here.
- **14.** The big total keeps its count-up after a refresh (450 ms, timed to the reveal), as the refresh design says.

## 6. The background at rest

- The glass stands still. Waves, the pointer light and everything in section 5 still move when the person acts.
- "Nền chuyển động" stays in the drawer, now off by default, for whoever wants the drift back **[call]**. It lasts for the session, as today.
- Spinners, the shimmer bar and the refresh sheen keep running while work runs: they tell that the app is busy.

## 7. Constraints

- `#![forbid(unsafe_code)]`, no new dependency, colours only in `theme.rs`, texts in Vietnamese as they are.
- iced's own switch, checkbox, dropdown and text field have no animation (`iced_widget` 0.14.2). They need widgets of our own or wrappers that behave the same: the same keys, focus, `operate` and disabled looks.
- Text keeps its contrast floors at rest and once it has arrived. Text that is fading in or out may be below them for at most 250 ms **[call]**; the older design allowed no such moment.
- At most 3 full-window waves in any second, as now.
- Nothing asks for frames when it has settled, when it is off screen or when the window is minimised.

## 8. Acceptance

- Each row of section 5 has tests that see the start, the middle, a reversal in mid-way and the end, and that reduced motion gives the end state in the first frame.
- After every transition the app asks for no more frames, with the drift off. A random walk through the app checks this after each session.
- A click on something that is still arriving works, and one on something that is leaving does nothing.
- After a visit to Explore the scroll positions of the step and of the right panel are the same as before.
- Frame times on the owner's machine with a script like Explore's: opening and leaving Explore five times, all step changes, painting by dragging, clearing 300 days, opening drawer and modal; GPU at 1360x860 and 1900x980, software at 1360x860. The limits for heat, pauses and number of runs are those of the Explore measurements, and the owner is told before windows open.
- The whole suite, clippy, and a final review of the branch by a fresh reviewer.

## 9. Order of work **[call]**

1. Shared constants and helpers, the drift default, drawer and modal on springs.
2. In parallel: controls (6, 7, 8, 13); lists and banners (4, 5); panels and steps (1, 2, 3).
3. Paint and step hand-over (9, 10, 11, 14).
4. Measuring, then the final review.

If the time limits are missed, in this order: fewer rows move, the fading of old content goes, the panels cross-fade instead of growing. The owner is told which applied.

## 10. Left to the builder

Names, files, how fading is drawn, and exact easing of colours, as long as sections 4 and 5 hold.
