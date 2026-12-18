# Design Doc: Apple-style Glass Redesign (low-RAM)

**Date:** 2026-12-17
**Status:** Builder check done (2026-12-17); owner decisions 1a, 2a, b (overlay blur) and baked edge refraction recorded; approved by owner 2026-12-17 (plan: `docs/superpowers/plans/2026-12-17-apple-glass-redesign.md`)
**Repo / base:** `E:\luyentaphe\portfolio\Tool`, branch `main` at `d6dcfc9` (Rust workspace; desktop app `crates/desktop`, iced 0.14, renderer `tiny-skia` only)
**Preview:** `%TEMP%\gcf-design-shots\preview.html` (clickable HTML mock of the target look, no real blur). Reference screenshot of today's UI: `%TEMP%\gcf-design-shots\current-main.png`.

---

## 1. Intent and why

The owner wants the app to look and feel like a modern Apple (macOS, "Liquid Glass" era) app, using an Icon Composer screenshot as the reference: a calm three-column window, translucent floating panels, one blue accent, content first.

The hard condition is memory. The app was moved to the CPU renderer `tiny-skia` (commit `d6dcfc9`) because the GPU renderer cost ~110 MB private working set versus ~15 MB on the CPU renderer (measured 2026-12-06 on the owner's NVIDIA machine). The redesign must not bring that cost back.

Problems with today's UI that the redesign also fixes (from the screenshot at 1136×779 logical):
- Three stacked cards (heatmap + toolbar, 5-step stepper, step stage) run out of height; Step 5 is cut off and needs scrolling. The stepper alone spends ~120 px on five circles.
- The heatmap uses ~60% of the width; the year list is a column of six buttons with empty space around it.
- Monospace is used for names, repo, and status pills, so the app reads as a dev tool.
- Colours are GitHub Primer names and values (`BG_CANVAS`, `ACCENT_GREEN`, …), not roles.

## 2. Goals, non-goals, anti-goals

**Goals**
1. Three-column layout: sidebar (identity, steps, target repo), center (heatmap as the hero), inspector (brush/options and the selected step's content).
2. "Simulated glass" surfaces: translucent gradient fill, 1 px top specular highlight, soft shadow, large radii, over a static coloured backdrop.
3. A role-based token system (section 4) replacing the GitHub-named colours in `theme.rs` / `glass.rs`.
4. Every step fits the default window without vertical scrolling of the main layout (the inspector may scroll internally for long content such as the dry-run table).
5. RAM stays low (section 6 budget).

**Non-goals**
- Light mode. Tokens are named by role so it can be added later, but only the dark palette ships now.
- Real backdrop blur or refraction on the column panels, or any per-frame image effect (the drawer and modal get a one-shot blur with baked edge refraction, section 5.3b).
- Changing workflow logic, step order, safety guards, or `crates/core`.
- A custom (frameless) title bar or fake macOS traffic lights; the native Windows title bar stays.
- New features (update check, stats dashboards).

**Anti-goals** (failure even if it technically works)
- RAM regression: private working set over the budget in section 6.
- Any idle repaint: `App::needs_animation_frames()` must be `false` when nothing moves (existing rule).
- A second primary accent competing with blue, or green used for buttons.
- Imitating Apple branding (no Apple logo, no SF Symbols files, no SF fonts).
- Weakening any safety interaction (see section 7).

## 3. Approaches considered

1. **Simulated glass (chosen by owner).** Static backdrop of a few layered linear gradients (iced 0.14 has no radial gradient, see 4.1) drawn once per frame by the renderer as plain fills; panels are translucent gradients with a highlight line and shadow. No blur. RAM ≈ today (~15–20 MB). Looks ~80% of the reference; panels do not blur what is behind them.
2. **One-time real blur.** Pre-blur a backdrop image at window size, recompute on resize, panels sample that image. Closer to Apple, +10–15 MB and a hitch on resize. Kept as a possible later upgrade for the window backdrop only.
2b. **One-shot blur for floating overlays only (added, owner decision "b").** Approach 1 everywhere, plus a real blurred backdrop for the drawer and modal made once per opening (section 5.3b). Temporary +~6 MB while an overlay is open.
3. **Real Liquid Glass via GPU (`wgpu` shader).** Closest look, but RAM returns to ~110 MB. Rejected: violates the owner's RAM condition.

## 4. Tokens (approved by owner)

Derived from an Apple HIG–inspired token sheet, adapted for a dark Windows desktop app. Hex values are approximations of Apple's dark-mode system colours (not Apple-official); code refers to **role names**, never raw hex outside the token module.

### 4.1 Colour roles (dark palette)

| Role | Value | Use |
|---|---|---|
| `primary` | `#0A84FF` | The single accent: primary buttons, selected step, focus ring, selected segment |
| `primary_hover` | `#409CFF` | Lighter tint of primary for text, rims and marks on dark surfaces. Never a fill under a white label (2.83:1) |
| `primary_fill_hover` | `#0071E3` | Hover/pressed fill of the primary button, the selected segment and the push hold. Darker than `primary`, so the white label keeps ≥ 3.6:1 (4.70:1) |
| `success` | `#30D158` | ✓ marks, "OK" states, done steps |
| `warning` | `#FFB340` | Guard states, >500 threshold ring, amber callouts |
| `danger` | `#FF453A` | Destructive holds (clear draft, undo), errors |
| `label` | `#FFFFFF` @ 0.95 | Primary text |
| `secondary_label` | `#EBEBF5` @ 0.62 | Secondary text, captions |
| `tertiary_label` | `#EBEBF5` @ 0.38 | Placeholders, axis labels, disabled text |
| `separator` | `#FFFFFF` @ 0.08 | Row dividers inside grouped lists |
| `glass_fill_top` / `glass_fill_bottom` | `#FFFFFF` @ 0.12 → 0.075 | Panel vertical gradient |
| `glass_edge` | `#FFFFFF` @ 0.16 | Panel 1 px border |
| `glass_highlight` | `#FFFFFF` @ 0.22 | 1 px inner top highlight |
| `inset_fill` | `#000000` @ 0.18–0.25 | Grouped lists, segmented control track, inputs |
| `backdrop_base` | `#0F1D3A` | Window background base |
| `backdrop_glows` | `#1F4E8C`, `#2C8A8F`, `#134A3A` | Soft colour washes over the base (top-left blue, top-right teal, bottom green). iced 0.14 has **linear gradients only**, so the washes are approximated with 2–3 layered diagonal linear gradients (my call); no radial gradients, no bitmap |
| `heat_0..heat_4` | `#FFFFFF`@0.07, `#0F5A37`, `#178A4A`, `#25B35C`, `#3EE07A` | Contribution levels (green stays reserved for data) |

Fills that carry a white label (`primary`, `primary_fill_hover`, the push hold's progress fill) keep ≥ 3.6:1 in every state: `primary` itself is 3.65:1 (owner-approved), and hover goes darker, never lighter (final review ruling, 2026-12-18). Small `danger` text uses the readable tint (`glass::readable_accent_text`, `#FF8078`), not `danger` itself. Scrollbars have no rail and a white thumb at 0.20 alpha (0.34 hovered, 0.46 dragged), never a palette-derived blue.

Contrast floor: `label` and `secondary_label` ≥ 4.5:1 against the composited panel colour over the darkest backdrop point; `tertiary_label` ≥ 3:1. `glass.rs` already has `contrast_ratio` / `composite_over` helpers for tests.

### 4.2 Typography

- Family: **Inter** (already bundled; SF Pro cannot be shipped on Windows under its licence). Hierarchy by size and weight only.
- **JetBrains Mono** only for data: dates, times, commit messages, counts in tables, SHAs, paths in detail rows. Not for usernames, repo names, pills, or buttons.
- Scale (px, macOS-like): `title 28/700` (heatmap headline number), `title2 20/600`, `headline 15/600` (panel titles), `body 13/400`, `callout 13/500` (buttons), `caption 12/400`, `caption2 11/500` (axis labels, legend).
- Sentence case everywhere; no ALL-CAPS labels (the Step 4 table header `NGÀY / THỜI GIAN / COMMIT MESSAGE` becomes sentence case).

### 4.3 Spacing, sizes, radii, elevation

- 8 px grid with 4 px subdivisions. Window outer padding 12, column gap 12, panel padding 16, grouped-row height ≥ 36.
- Controls: buttons 30 px high (min 28), segmented control 28, toggles 21×36, inputs 30. The 44 pt HIG touch target does **not** apply (desktop, mouse); heatmap cells are an explicit exception.
- Radii: window content panels 14, grouped lists 11, controls 9, heatmap cells 3, pills fully round.
- Elevation (my call, after builder check): the three column panels and everything inside them use **no blurred shadow** (tiny-skia draws shadows as CPU SDF work on every redraw; `glass.rs` keeps `Shadow::default()` for non-floating surfaces). Their depth comes from the translucent fill, the 1 px top highlight, the 1 px edge, and a 1 px darker bottom edge. Only floating overlays (drawer, modal, toast, boot pill, menus) keep a shadow, within the existing budget `blur_radius <= 16`. The primary button gets no glow; it stands out by colour alone.

### 4.4 Principles (Do / Don't)

- Do: one accent (blue). Green only for data and success.
- Do: let the heatmap lead; chrome recedes (fewer borders, spacing separates groups).
- Do: grouped inset lists (rows with separators) for settings and checklists, like macOS System Settings.
- Don't: monospace for UI labels; ALL-CAPS labels; a second display font.
- Don't: hardcode hex outside the token module; don't call a value "Apple's colour".
- Don't: add motion that runs without a user action, beyond what already exists (boot splash, effects, transitions).

## 5. Layout

```
┌ window (native title bar) ─────────────────────────────────────────────────┐
│ ┌ sidebar 232 ─┐ ┌ center (fill) ─────────────────────┐ ┌ inspector 320 ─┐ │
│ │ logo  name   │ │ 1.234 contribution   [2026|25|24|23]│ │ Step title     │ │
│ │ ◯ account    │ │ trong năm 2026 · 18 ô đang tô nháp  │ │ short help     │ │
│ │──────────────│ │ Th1 Th2 ... Th12                    │ │ ┌ grouped ───┐ │ │
│ │ ✓ Đồng bộ    │ │ ▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢ │ │ │ row   val  │ │ │
│ │ ✓ Repo đích  │ │ ▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢▢ │ │ └────────────┘ │ │
│ │ ● Tô biểu đồ │ │ ... 7 rows                          │ │                │ │
│ │ ○ Tạo commit │ │                  Ít ▢▢▢▢▢ Nhiều     │ │ (scrolls if    │ │
│ │ ○ Push       │ │                                     │ │  long)         │ │
│ │              │ │                                     │ │ [secondary][PRIMARY]│
│ │ repo · main  │ │                                     │ │                │ │
│ └──────────────┘ └─────────────────────────────────────┘ └────────────────┘ │
└────────────────────────────────────────────────────────────────────────────┘
```

- **Sidebar:** app mark + name; account row (avatar, login, auth mode); the five steps as a source list (number or ✓, label, optional trailing count such as pending commits); target repo card pinned to the bottom (status dot, `owner/repo`, branch, ahead count). Replaces today's slim header chips and the timeline stepper card. The Guide opens from a sidebar row (drawer behaviour stays, see 5.3).
- **Center (hero):** headline = total contributions for the year (title 28/700) with a secondary line (year, draft cell count); year **segmented control** at the top right (current year + previous years; overflow years in a small menu); month and weekday axes; the heatmap grid filling the width; legend at bottom right. Pending/awaiting markers, paint origin and all cell effects stay as they are.
- **Inspector:** content of the selected step. For Paint it holds what `paint_toolbar` holds today (brush swatches, count, "Chỉ tô ô trống", Auto-fill, draft stats). For every step the primary action lives at the **bottom of the inspector** in a fixed action row (secondary left, primary right). The existing 0-px-travel state machine of the paint toolbar CTA (spec 2026-12-15 §2.1: states A, B, C, D, D2, Idle, fixed width) moves into this action row unchanged in behaviour.
- The stats row shown under the heatmap in the HTML preview is **not** part of this design (my call: it competes with the heatmap and repeats sidebar data).
- **Center detail area (owner decision):** below the hero panel the center column holds a second glass panel, the **detail area** of the selected step, filling the remaining height and scrolling internally. It shows the step's long content: Step 4's dry-run preview table (up to 250 rows + truncation note) and schedule/template editor, the draft cell list on the Paint step, the 2×2 safety checklist on Push, sync details on Step 1, repo details on Step 2. The inspector then holds only the step's controls (brush, toggles, inputs, short help) and the action row. Rule: anything that is a list or table goes to the detail area; anything you set or press goes to the inspector.
- **Painting from another step (owner decision):** the heatmap stays paintable on every step. The first paint or erase stroke made while another step is selected switches `selected_step_id` to the Paint step (same slide transition as a step click), so the brush is visible in the inspector. The stroke itself still applies, and it still invalidates a frozen preview exactly as today. Keyboard painting follows the same rule.

### 5.0 Inspector action row per step (my call, after builder check)

The row is at most two buttons: secondary on the left, primary on the right (fixed 196 px, as in spec 2026-12-15 §2.1). Buttons move; their messages, guards and hold behaviour do not change.

| Step | Secondary (left) | Primary (right) |
|---|---|---|
| Đồng bộ GitHub | — | `Tải lại biểu đồ` (existing fetch message) |
| Repo đích | — | the repo step's existing main action (bind / init / save, whichever it shows today) |
| Tô biểu đồ, Tạo commit | the draft state machine's secondary slot (`Xóa draft` hold or `← Sửa nháp`) | the draft state machine's primary slot (states A, B, C, D, Idle from spec 2026-12-15 §2.1, unchanged) |
| Push lên GitHub | — | `Giữ để Push` hold (moved from the step body; state D2's status pill is dropped because the hold itself is now in the row) |

`Giữ để Undo` stays inside the Commits step body, away from the primary, as a separate danger hold. Every push entry point still goes through `action_hold` + `can_push_now(...)`.

### 5.1 Window sizes

- Default window becomes **1360×860**; minimum **1120×720** (today 1120×740 / 960×680). My call: three columns need the width; at 1120 the center still gets ~700 px (heatmap cells ≥ 10 px).
- Clamp rule (my call, after builder check): at boot the default size is clamped to 90% of the monitor work area, and the minimum is lowered to the work area when the screen is smaller (e.g. 1366×768 laptops, 1920×1080 at 150%). The owner's own screen is 1920×1080 at 100% (work area 1920×1032), so the defaults apply there unchanged. "No scroll at default size" is an acceptance criterion for work areas ≥ 1360×860 only.
- Below **1280 px** window width the sidebar collapses to a **64 px icon rail** (step dots with tooltips, account avatar, repo status dot); the inspector keeps 300–320 px.
- Target: no main-layout scroll at the default size for any step; at minimum size only the inspector may scroll.

### 5.2 Mapping from today's views

| Today | Becomes |
|---|---|
| `slim_header.rs` (brand, account, repo chip, ahead pill, Guide chip) | Sidebar top (brand, account), sidebar bottom (repo card with ahead count), Guide row in sidebar |
| `widgets/timeline.rs` stepper card | Sidebar step list (ring/amber >500 warning becomes the row's status glyph/colour) |
| Heatmap card + year column | Center hero with segmented year control |
| `paint_toolbar.rs` | Paint inspector content + inspector action row (CTA state machine unchanged) |
| Stage card (`views/steps/*`) | Inspector body for the selected step |
| `target_repo_card.rs` | Repo step inspector content + compact sidebar repo card |
| `guide_zone.rs` drawer, `autofill_modal.rs`, toasts, boot splash | Keep their behaviour; restyle with the new tokens/glass surfaces |

### 5.3 Overlays

The Guide drawer, Auto-fill modal, toasts and boot splash keep their behaviour and `opaque(...)` isolation. They get the stronger glass elevation. The drawer slides over the inspector side (right) instead of from the header area; its open/close motion and Reduced Motion behaviour stay.

### 5.3b Frosted overlays: one-shot real blur (owner decision "b", 2026-12-17)

> **Dropped 2026-12-17 by the fallback rule below.** The Task 1 spike (`docs/superpowers/notes/2026-12-17-frost-spike.md`) measured `window::screenshot` at 40–65 ms per capture (median 55.9 ms at 1360×860), rendered synchronously on the UI thread, so every capture is a visible stall above the 50 ms limit. The overlays use simulated glass (decision "a"). The text below is kept as the record of what was tried.

The owner wants iOS-like Liquid Glass where it shows most: layers that float over content. The Guide drawer and the Auto-fill modal get a **real blurred backdrop**, made once per opening, not per frame.

- **Capture:** when the drawer or modal starts opening, request `iced::window::screenshot(id)` (iced_runtime 0.14 `window.rs:481`; `iced_tiny_skia` 0.14.1 implements it). The result is RGBA in physical pixels plus `scale_factor`.
- **Blur:** downscale the capture by 4 (e.g. 1360×860 → 340×215, ~0.3 MB), blur it on a background task with the `image` 0.25 crate already in `crates/desktop/Cargo.toml` (`imageops::fast_blur` or a 3-pass box blur, radius chosen so the result reads like iOS "regular" material), then tint it with the glass fill colours.
- **Show:** the overlay's panel draws the blurred image (`image::Handle::from_rgba`, scaled up with linear filtering) cropped to its own bounds, under the existing glass fill, rim highlight and edge. Until the blur is ready (or if capture fails) the overlay uses today's simulated glass; the open animation does not wait for it.
- **Lifetime:** the capture and the blurred image are dropped when the overlay finishes closing. RAM rises by at most ~6 MB while an overlay is open and returns to the section 6 budget after it closes. While open, the backdrop is a frozen snapshot (content behind the overlay does not update; the modal and drawer already block it via `opaque(...)`).
- **Edge refraction, baked (owner decision, 2026-12-17):** in the same background task, after the blur, displace the pixels in a band ~12 logical px wide along the overlay panel's rounded edge, like a lens: each pixel in the band samples the blurred image from a point pushed outward along the edge normal, with the offset rising smoothly (e.g. quadratic) from 0 at the inner side of the band to ~8 logical px at the rim. It works on the already-downscaled blurred image (so offsets are divided by 4), uses the panel's final bounds and corner radius, needs no extra buffer beyond one output image of the same size, and costs nothing per frame. The rim highlight stroke from `glass.rs` is drawn on top as today.
- **Reduced Motion:** blur and refraction still apply (they are not motion).
- **Still out of scope:** motion-driven specular light, live blur or refraction under moving content, refraction on the column panels. These need a GPU renderer (~110 MB measured) and are rejected by the RAM condition.
- **Fallback rule:** if the first plan task (a spike) shows the screenshot path does not work with this app's tiny-skia setup, or the open becomes visibly slower than 50 ms, drop this section and keep simulated glass everywhere (decision "a"). The refraction step is measured inside the same 50 ms budget; if blur fits but blur + refraction does not, drop refraction only.

### 5.4 Glass fills

My call, after builder check: the three column panels use **true alpha fills** (translucent gradient over the backdrop), because a backdrop that changes colour across the window cannot be pre-composited into one opaque colour. Nested surfaces inside a panel (grouped lists, inputs, segmented track, buttons) keep the existing opaque 2-stop fast path, pre-composited over the panel's own mid colour. The `glass.rs` tests that require opaque fills are narrowed to those nested surfaces; contrast tests check text against the composited colour at the darkest and lightest backdrop points.

## 6. Constraints

- **Renderer:** `tiny-skia` only (as in `crates/desktop/Cargo.toml` at `d6dcfc9`). No `wgpu`, no shaders.
- **No offscreen buffers or images for effects**, except the one-shot overlay blur of section 5.3b, which lives only while the drawer or modal is open. Glass elsewhere = gradient fills, borders, highlights that iced draws natively (`glass.rs` style).
- **RAM budget:** private working set ≤ **25 MB** after boot settles (measured like the 2026-12-06 benchmark: launch the release Portable exe, wait 12 s, read `\Process(<name>)\Working Set - Private`). Today's baseline must be re-measured at `d6dcfc9` before work starts and reported next to the result.
- **CPU:** no idle frames; transitions/effects only on user action (existing rules). Large gradients redraw only when the window redraws.
- **No new crates.** Fonts: bundled Inter + JetBrains Mono only.
- **Copy:** Vietnamese UI copy; existing wording stays unless a label moves (e.g. step labels in the sidebar). Sentence case.

## 7. Safety invariants (unchanged, must be re-verified)

- No changes to `crates/core/**` or `contribution-repo/**`; never `git push` from code.
- Push only through `action_hold` + `can_push_now(status, status_unconfirmed)` and the 4-layer safe push; clear draft and undo keep their hold buttons; no one-click push or destructive path.
- `ExecuteCommits` keeps every guard listed in spec 2026-12-15 §3.
- PAT stays in RAM only; external links only via `is_allowed_external_url`; overlays keep `opaque(...)` isolation (click and wheel).
- Reduced Motion snaps every transition and spawns no cell effects.
- `ui_audit_tests.rs` and existing view tests stay green; where a test asserts old layout facts (e.g. header height, stepper presence), it is updated to the new layout, not deleted.

## 8. What is left to the builder

- Exact widget composition in iced (custom widget vs. containers) for the sidebar list, segmented control and inspector action row.
- How to draw the backdrop (container gradient layers vs. one canvas) as long as it allocates no image buffer and stays within the RAM budget.
- Exact overflow behaviour of the year segmented control beyond four years.
- Icon choices from the existing `icons.rs` set (no SF Symbols).
- Task split and order; keep each task shippable with tests green and clippy clean.

## 9. Testing and acceptance

- `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` green on every task.
- Token tests: contrast floors in 4.1 checked with `glass::contrast_ratio` against composited panel colours.
- Layout tests: at 1360×860 and 1120×720 the main layout needs no scroll for each step (where existing view tests can assert sizes), and the sidebar collapses below 1280.
- RAM check per section 6, reported before/after.
- Owner visual pass on the release build against the HTML preview.
