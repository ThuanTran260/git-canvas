# Refresh motion: dim + cross-fade (Option 1)

Date: 2026-12-22. Status: chosen by the owner after comparing three options in a live prototype
(`docs/superpowers/notes/2026-12-22-refresh-motion-prototype.html`, panel "Option 1").

**Note, 2026-12-22 (port onto `origin/main`).** Two points below are superseded by upstream:

- "distinct pressed shade" (Behaviour 1): upstream's press dip replaces it. The pressed colour
  equals the hover colour.
- "the boot overlay keeps its own checklist" (Removed): upstream's boot screen replaced the boot
  checklist.

## Problem

Pressing "Tải lại biểu đồ" (or any post-boot contributions fetch) makes the UI snap: the button turns
grey, a 68% scrim with a spinner pops over the heatmap, a 68%-fixed checklist card pops into
"Chi tiết đồng bộ" and pushes the readout down, then all of it disappears and the grid and total jump
to new values. `gh` answers fast, so the user sees a flash.

## Goal

One shared rhythm for button, heatmap, headline total and detail card. Classic Apple motion: short,
purposeful, no overshoot, never makes the user wait, honours Reduce Motion.

## Behaviour

Applies to every contributions fetch after the boot splash is gone (the boot fetch stays under the
splash, unchanged).

1. **Press.** The primary button gets a distinct pressed shade (darker than hover). While the fetch
   runs the button ignores presses but stays blue (it does NOT take the grey disabled look). A button
   that is disabled for other reasons (empty username, missing PAT) stays grey as today.
2. **No flash on fast replies.** Loading visuals appear only if the fetch is still running 150 ms after
   it started. Once shown they stay at least 300 ms. A reply inside 150 ms shows no loading visuals at
   all, only the result transition.
3. **Loading visuals** (after 150 ms):
   - Heatmap fades to 45% opacity over 200 ms (ease-out), with a faint diagonal sheen sweeping
     left→right every 1.4 s.
   - Button label becomes "Đang tải…" with a small white spinner before it.
   - Detail card: the readout stays exactly where it is; one status line in a fixed-height slot shows
     "Đang tải {year}…". No checklist card, no layout shift.
   - The heatmap swallows clicks for the whole fetch (from the press, not only after 150 ms), as the
     scrim does today, so nobody paints onto data that is about to change.
4. **Success** (at the reveal instant = reply time, or shown-time + 300 ms if later):
   - Cells whose level changed cross-fade old colour → new colour over 240 ms ease-out; the heatmap
     returns to full opacity over the same 240 ms; the sheen fades out with it.
   - The headline total counts from the old value to the new one over 450 ms, ease-out cubic,
     no overshoot. No count-up when there was no previous total.
   - Status line fades in (200 ms) to "Đã cập nhật lúc HH:MM:SS".
   - A year change keeps its existing cascade (`cascade_pending_year`); cross-fade is only for grids
     covering the same date range.
5. **Failure:** heatmap returns to full opacity (240 ms), nothing else changes; status line shows
   "Không tải được — thử lại" in the readable danger colour. The existing error banner and toast stay.
6. **Reduce Motion:** no sheen, no cross-fade, no count-up; dim and un-dim are instant; the 150/300 ms
   rule still applies.

## Removed

- `heatmap_loading_overlay` (scrim + spinner pill) — replaced by the dim layer plus a transparent
  click blocker.
- The checklist card in `sync_detail` — the boot overlay keeps its own checklist.

## Non-goals

No spring physics, no new crates, no change to the boot splash, year-change cascade, toasts, or the
paint/erase/celebration effects.

## Verified 2026-12-22

Release build of branch `refresh-motion` (commit `8e74526`) on Windows 11, window 1360×860 at 96 DPI,
`gh` online. Reload was clicked by a script (real mouse events) and the window was captured with
`PrintWindow`. Two reloads: one normal, one with Reduce Motion on. Each reply took about 1 s.

Seen in the captures:

- At +212 ms the grid was not visibly dimmed yet and the button was still blue with its old label.
  By +350 ms: grid dimmed, button blue with spinner and "Đang tải…", status "Đang tải 2026…".
- No scrim and no checklist card. The readout under "Chi tiết đồng bộ" stayed in place.
- The sheen moved between frames. After the reply the status read "Đã cập nhật lúc HH:MM:SS" and the
  heatmap card was pixel-identical to the idle capture.
- Reduce Motion: grid dimmed, no sheen (from +356 ms to +879 ms the grid was identical apart from the
  edge pixels described below).
- Veil on the glass card: only the cell area changed. Sampled gaps between cells and card pixels
  around the grid were identical dimmed and idle, so `theme.rs` was not changed. One exception, below.

Numbers:

- Idle CPU, 5 samples of 1 s each: 0% after launch and 0% after a reload.
- Private working set: 14.9 MB after launch, 14.7 MB after a reload.
- `cargo test --workspace -j 13`: 558 passed, 0 failed.
  `cargo clippy --workspace --all-targets -j 13 -- -D warnings`: clean.
- `heatmap_loading_overlay` is gone; `boot_sync_checklist_card` is used only by the boot overlay.

Found, not fixed:

- While dimmed, the outermost anti-aliased pixels of the cell area (left column, right column, bottom
  row) get lighter with each redraw instead of dimming. At +1 s against idle: (305,131) `(50,65,95)`
  vs `(43,58,88)`; (324,203) `(60,71,93)` vs `(45,58,87)`. It shows as a faint 1 px line, clearest
  under the bottom cells, and goes away when the refresh ends. The cause is not confirmed.
- The sidebar rows move up 2 px while the account chip shows "Đang kết nối…". This branch does not
  touch `sidebar.rs`.

Not covered live: cross-fade and count-up (the data did not change), a reply faster than 150 ms, the
failure state, year change, pressed button shade, and click blocking during a fetch.

Needs the owner:

- Motion feel: dim-in, sheen, un-dim, cross-fade, count-up.
- Veil tint on the glass card, including the 1 px edge line above.
- Slow-network look (throttled, or a year switch).
- Reduce Motion look.

## Verified on origin/main base

Release build of branch `ThuanTran260/refresh-v2` at `1066946` (GPU renderer) on Windows 11, client
area 1360×860 at 96 DPI, 2026-12-22. Clicks were real mouse events from a script; frames were
captured with `PrintWindow` every ~30 ms. Baseline: the `origin/main` `f3de152` portable build.

Passed:

- Reload with unchanged data: no scrim, no grey button. Old label at +154 ms, spinner and "Đang tải…"
  at +186 ms. A bright cell dims `(62,224,122)` → `(46,126,95)` by about +345 ms, the sheen moves, and
  the un-dim has intermediate frames (about +890 to +1110 ms). The sync readout does not move.
- No 1 px edge line and no tint box: gaps between cells and the card around the grid did not change.
- Cross-fade from an empty grid to another user's data: intermediate frames between about +770 and
  +980 ms. The total appears at once because there was no previous total.
- Failure (unknown public username): grid un-dims, "Không tải được — thử lại", banner and toast.
- Year change while loading: "Đang tải 2026…" becomes "Đang tải 2025…" with no "Đã cập nhật" in
  between, then the year cascade.
- Press on the primary button: upstream press dip. The pressed colour equals the hover colour.
- A heatmap click during loading paints nothing.
- Reduce Motion: dim and un-dim are single steps, no sheen, no cross-fade.
- The success toast fades in with the reveal, not while the button still says "Đang tải…".

Frame cost, as `WM_NULL` latency while a fetch runs (UI-thread proxy; present times were not
measured), 4 reloads and 3 year switches each way per build:

| Trace | origin/main p95 / max | this branch p95 / max | CPU, % of one core |
| --- | --- | --- | --- |
| Reload | 5.0 / 5.5 ms | 6.6 / 8.2 ms | 53 → 82 |
| 2026 → 2025 | 4.9 / 5.2 ms | 7.4 / 7.9 ms | 60 → 89 |
| 2025 → 2026 | 4.8 / 5.1 ms | 5.8 / 7.8 ms | 60 → 91 |

No sample exceeded 16.7 ms. Idle cost matches the baseline (0–2.7% of one core against 0–2.0%,
private working set 84.2 MB against 84.3 MB).

Found and fixed after that run (same day, checked live below):

- On a year change, the card "Chưa có dữ liệu đóng góp…" showed for about 150 ms under the previous
  year's "Đã cập nhật" line; after a username or source change the two stayed on screen together. The
  card now stays hidden while a year is fetched, and "Đã cập nhật" shows only when the readout
  matches the selection.
- The veil and the cross-fade painted `SURFACE_SOLID` over the glass, so empty cells turned slate
  grey and the gaps around a fading cell greyed. The dim is now the cells' own alpha, and a
  cross-fade redraws the whole grid without an underlay.

Live on that build (window and method as above):

- Dimmed empty cell `(23,52,122)` against idle `(32,60,128)`; sampled gaps unchanged.
- Cross-fades revealing about +740, +1140 and +1540 ms after the click: no pixel hugging a cell
  turned grey.
- Year change: no card and no old timestamp before "Đang tải 2025…".

Found, not fixed:

- CPU while loading is still higher than the baseline: median 78–89% of one core against 52–55%
  (`WM_NULL` p95 5.4–5.6 ms against 5.0–5.1 ms, no sample above 16.7 ms).

Not covered live: count-up (no way to change one account's total without pushing), the 300 ms minimum
hold, a reply faster than 150 ms, and the layer order of the tooltip and focus ring over the veil (the
click blocker also stops hover while loading).

Needs the owner:

- Motion feel: dim-in, sheen, un-dim, cross-fade, press dip and wave.
- The higher CPU use while loading.
- Count-up, on the next real data change.
