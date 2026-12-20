# Design: living liquid glass and one motion system

**Date:** 2026-12-18
**Status:** owner asked on 2026-12-18 to go ahead and finish the product (Sonnet implements, Opus does the final review). Calls marked "my call" were not stated by the owner.
**Supersedes:** in `2026-12-17-apple-glass-redesign-design.md`, the 25 MB RAM budget, the ban on motion without a user action, and the rejection of approach 3 (GPU). Layout, tokens, contrast floors and safety rules of that document stay in force.
**Reference previews (interactive HTML, chat scratch folder):** `paint-ripple-preview-b1.html`, `selection-pill-preview-c1.html`.

## 1. Intent

The owner finds the app janky and its glass static. They want a smooth, glossy interface that behaves like water under Apple's Liquid Glass, where every interaction is connected, and 60 fps motion in every detail.

Today: the glass is one image drawn on resize; a drawer frame costs 14.6 ms on the CPU (median, 1360x860, without presenting); button, segment, selection, modal and toast changes snap.

## 2. Goals

1. One full-window surface: wallpaper, panels, light and waves are computed together every frame, so each interaction acts on the same water.
2. 60 fps or better: p95 frame time at most 16.7 ms at 1360x860 on the owner's machine (RTX 4070, i5-12600KF, 200 Hz), during drawer, step change, paint drag and idle drift.
3. Every state change in section 5 has a transition; none snaps except where reduced motion is on.
4. The action row lines up with the panel content.

**Non-goals:** light mode; real water physics; new features; changes to `crates/core` or workflow rules.
**Anti-goals:** text that bends, moves with a wave, or falls under its contrast floor; weaker hold-to-confirm safety; a window that keeps drawing when minimised or unfocused.

## 3. Approaches

1. **GPU (chosen, my call).** iced's wgpu renderer with one fragment shader under the widgets. It can do everything here and has vsync. Cost: memory. An earlier measurement was about 110 MB against 13.7 MB now; the owner was told this twice and then asked to finish the product. Task 0 measures it again before anything else is built.
2. **CPU.** Keeps memory under 25 MB, but a full-window wave or moving wallpaper means redrawing everything each frame. Not chosen.

The CPU renderer stays as the fallback when no GPU is available: static glass, no waves, transitions still work.

## 4. The surface

- The wallpaper is the existing analytic function (`glass_scene.rs`), with slow drift. Softening its edges gives the frosted look, so the panels need no blur pass.
- Panels: frosted body, 13 px refracting rim, highlight from the upper left, plus light near the pointer. Body luminance stays at or under the existing `MAX_BODY_LUMINANCE`, also at the peak of a wave.
- Waves: at most 6 at once. Each has an origin, an age and a strength. A wave is one ring that bends what is seen through the glass, lights the rims it crosses, and reaches the farthest corner in 0.95 s.
- Glass is for panels, controls, drawer and modal. Heatmap cells, text, tables and inputs stay solid; cells only react as a wave passes.

## 5. One system: strength follows importance

| Interaction | Effect | Strength |
|---|---|---|
| Pointer move | light follows with a spring | no wave |
| Hover | 83 ms fade | no wave |
| Press a button, toggle, segment | presses to 0.97 and springs back; small local wave | 0.15 |
| Change step | selection bar slides (section 6); wave from the bar | 0.35 |
| Drawer, modal | 250 ms in, 167 ms out; wave from the opening edge | 0.35 |
| Paint by drag | at most 3 waves per second | 0.55 |
| Paint one cell | full-window wave | 1.0 |
| Push succeeded | full-window wave with the existing celebration | 1.0 |

- The frequent interactions stay quiet because Apple advises against motion on them.
- Never more than 3 full-window waves in any second (WCAG 2.3.1).
- Motion can always be interrupted: a new target starts from the current position and speed.
- Text does not move or bend.

## 6. Selection bar (owner's bug report)

In the preview the bar was two shapes on two springs. Over four steps it grew from 36 to 88 px and split 16 px apart, and the focus ring arrived before it. Required:

- One shape with one critically damped spring (stiffness 380); no overshoot; settled within 450 ms for any distance.
- Stretch comes from speed: `10 * (1 - exp(-|v| / 500))` px, so the bar is never longer than 46 px. It narrows by 0.22 of the stretch on each side, and never leaves the list.
- The focus ring is drawn inside the row and only once the bar has arrived.
- The same rules apply to the icon rail, and horizontally to the year, source and drawer-tab segments.

## 7. Action row

- 16 px side padding, 8 px gap.
- A single button fills the row.
- With two buttons the primary is right-aligned with one fixed width in every step, so it never moves. Target 176 px; the width must fit every label at the 300 px inspector, proven by a test that measures text. Labels may be shortened where they do not fit; the meaning must stay.

## 8. Control and accessibility

- The existing reduced-motion switch stops drift, waves, pointer light and springs at once. On first run it follows the Windows "Animation effects" setting if that can be read without unsafe code in this crate; otherwise it stays off (my call).
- A second switch, "Nền chuyển động", pauses only the drift, because WCAG 2.2.2 asks for a way to pause motion longer than 5 seconds. Default on (my call: the owner asked for living glass).
- Nothing is drawn while the window is minimised. Drift stops when the window loses focus and eases back in.
- Text keeps 4.5:1 (secondary 4.5:1, tertiary 3:1) at the brightest moment of a wave and any drift phase.

## 9. Acceptance

- Release build, 1360x860, three runs each: p95 frame time in the scenes of goal 2; private working set after 12 s; CPU use at idle with drift on, and unfocused.
- Full test suite and clippy pass.
- Screenshots of all five steps, the drawer and the modal.
- Final whole-branch review by Opus.
