# Refresh motion: dim + cross-fade (Option 1)

Date: 2026-12-22. Status: chosen by the owner after comparing three options in a live prototype
(`docs/superpowers/notes/2026-12-22-refresh-motion-prototype.html`, panel "Option 1").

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
