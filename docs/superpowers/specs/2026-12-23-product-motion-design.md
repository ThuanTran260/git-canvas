# Design: one motion for the whole app

**Date:** 2026-12-23
**Status:** draft for the owner's approval. The owner tried the mockup and chose the level "Vừa" and a background that stands still at rest. Lines marked **[call]** are the coordinator's, not the owner's.
**Mockup:** `docs/superpowers/mockups/2026-12-23-product-motion.html` (switches: "Mới", "Vừa", "Đứng yên"). Where this text and the mockup differ, this text wins.
**Supersedes:** in `2026-12-18-liquid-glass-motion-design.md`: "Nền chuyển động" on by default, and the fixed 250/167 ms of drawer and modal. Its anti-goals, contrast floors, wave strengths and limits stay in force. `2026-12-22-refresh-motion-design.md` stays as it is.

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
- **Origin:** the point of the last action (`motion::note_action`). With the keyboard it is the focused control or the selected row.
- **Reduced motion:** every change is immediate, as in Explore. The software renderer shows the transitions of controls, drawer, modal and toasts as today, but none that moves a whole panel **[call]**.
- **Window resize, first layout, restored sessions:** nothing travels; things are put in place.

## 5. What moves

| # | Where | Today | New |
|---|---|---|---|
| 1 | Open "Khám phá" | panels are replaced at once | the heatmap panel grows over the detail and right panels until it is the map; those two fade while moving away by at most 60 px; the first nodes come out of "GitHub" |
| 2 | Leave "Khám phá" | replaced at once | the same way back, from wherever it is |
| 3 | Change step | blocks slide 16 px in 240 ms; the old content is gone at once | the old blocks fade in the direction of travel; the new ones arrive from the side of the new step and slightly from the height of the clicked row |
| 4 | Lists: painted days, dry run, checklist | rows appear, vanish and jump | a new row opens its place and fades in; a removed one fades and the others close up |
| 5 | Banners, warnings, results | appear at once and push what is below | the place opens with a spring while the text fades in; the reverse when it goes |
| 6 | Switches and checkboxes | change at once | the knob glides, the colour fades, the tick is drawn |
| 7 | Dropdowns | open at once | open out of their field in place, 0.94 to 1 in size, with a fade; closing is quicker |
| 8 | Buttons | press dips to 0.97 | the dip stays; on hover the surface lifts by 1 px; the label keeps its place |
| 9 | Paint a cell | pop, wave, count | also a small square in the cell's colour flies to the total, which starts counting when it lands |
| 10 | A step becomes done | the mark changes at once | the tick is drawn, and one point of light runs down to the next step |
| 11 | Dry run becomes commits | the list changes at once | the ticks run down the visible rows, 28 ms apart |
| 12 | Drawer, modal | fixed times | springs, so opening and closing can be reversed smoothly |
| 13 | Text fields | focus changes at once | border and glow fade in 83 ms |
| 14 | Counters of the repository card and the total | count | the same spring for all of them |

Selection bars, waves, toasts, the hold button, the refresh veil and the existing cell effects already follow the rules and stay.

### Details that matter

- **1 and 2.** The map is laid out once, at its final size; only the glass, the clip and the opacity move. The step, the scroll position and the half-filled fields are as they were when the person comes back. Going there and back quickly turns round in mid-way without a jump. In a narrow window the sidebar shows as a rail in the steps and in full in Explore: it widens with the same spring.
- **4.** At most 24 rows that are on screen move; all others are put in place. "Xóa nháp" on hundreds of days fades the visible rows together. Rows are told apart by their date or commit, not by their position.
- **5.** The control under the pointer must not slip away between press and release: a banner that opens above a pressed button waits for the release **[call]**.
- **9.** While dragging, at most one square starts every 300 ms and at most 4 are under way **[call]**. The total itself is always right at once for whoever reads the draft; only its display counts.
- **10.** Only when the person's action finished the step: not at the start, after a restart or a reload.
- **11.** It starts only once the commits really exist. A failure shows no tick.

## 6. The background at rest

- The glass stands still. Waves, the pointer light and everything in section 5 still move when the person acts.
- "Nền chuyển động" stays in the drawer, now off by default, for whoever wants the drift back **[call]**. It lasts for the session, as today.
- Spinners, the shimmer bar and the refresh sheen keep running while work runs: they tell that the app is busy.

## 7. Constraints

- `#![forbid(unsafe_code)]`, no new dependency, colours only in `theme.rs`, texts in Vietnamese as they are.
- iced's own switch, checkbox, dropdown and text field have no animation (`iced_widget` 0.14.2). They need widgets of our own or wrappers that behave the same: the same keys, focus, `operate` and disabled looks.
- Text keeps its contrast floors at rest and once it has arrived. Fading text may be below them for at most 250 ms.
- At most 3 full-window waves in any second, as now.
- Nothing asks for frames when it has settled, when it is off screen or when the window is minimised.

## 8. Acceptance

- Each row of section 5 has tests that see the start, the middle, a reversal in mid-way and the end, and that reduced motion gives the end state in the first frame.
- After every transition the app asks for no more frames, with the drift off. A random walk through the app checks this after each session.
- A click on something that is still arriving works, and one on something that is leaving does nothing.
- Frame times on the owner's machine with a script like Explore's: opening and leaving Explore five times, all step changes, painting by dragging, clearing 300 days, opening drawer and modal; GPU at 1360x860 and 1900x980, software at 1360x860. The limits for heat, pauses and number of runs are those of the Explore measurements, and the owner is told before windows open.
- The whole suite, clippy, and a final review of the branch by a fresh reviewer.

## 9. Order of work **[call]**

1. Shared constants and helpers, the drift default, drawer and modal on springs.
2. In parallel: controls (6, 7, 8, 13); lists and banners (4, 5, 11); panels and steps (1, 2, 3).
3. Paint and step hand-over (9, 10, 14).
4. Measuring, then the final review.

If the time limits are missed, in this order: fewer rows move, the fading of old content goes, the panels cross-fade instead of growing. The owner is told which applied.

## 10. Left to the builder

Names, files, how fading is drawn, and exact easing of colours, as long as sections 4 and 5 hold.
