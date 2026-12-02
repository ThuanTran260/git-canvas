# Paint levels, live count/shade sync and calendar-year heatmap — design

Approved by the user on 2026-12-02 (conversation). Short design.

## Intent

Painting the contribution heatmap by hand is slow and the brush presets `1 2 3 4` are commit counts, not the shades GitHub will show. The user wants shade presets, a faster manual control (drag / mouse wheel), the shade and the number always in sync while adjusting, and the heatmap split by calendar year like GitHub instead of a rolling 365-day window that spills into the previous year.

## Decisions (user)

- Mouse wheel: option A + Shift — wheel on the brush slider, or Ctrl+wheel over the grid, changes the brush count; Shift+wheel over a cell changes that cell's draft count directly. Plain wheel is never captured (page scroll keeps working).
- Count and shade are one: picking a shade moves the slider to its count; moving the slider highlights the matching shade; a swatch next to the slider shows the real GitHub color of the current count; the grid recolors immediately.
- Heatmap is per calendar year (default: current year, 01-01..12-31); a year list (current year and 5 previous) sits on the right of the heatmap like GitHub; the rolling "Last year" choice is removed from the UI.

## Design (coordinator calls, approved with the design)

- Shade presets `Nhạt · Vừa · Đậm · Rất đậm` replace `1 2 3 4`; `Xóa` stays. Each button shows its count, e.g. `Đậm 8`.
- Preset counts come from the same quartile formula the grid already uses (`compute_quartile_thresholds` over existing + draft counts of the selected year): Nhạt = q1, Vừa = q2, Đậm = q3, Rất đậm = max(current max total, q3 + 1). Painting a preset never raises the max, so other cells do not change shade.
- The level of a count uses the same thresholds; a count above the current max is shown as level 4 and a small warning appears: `Vượt mức cao nhất (<max>) — các ô khác sẽ nhạt hơn`. Preset counts update live as the grid changes.
- Slider range 0..=50 (existing `MIN_BRUSH_COUNT`/`MAX_BRUSH_COUNT`); one wheel notch = ±1.
- Shift+wheel ignores locked, future and out-of-range cells, and does nothing while the repo is busy, exactly like painting.
- Future days of the current year are shown but cannot be painted (existing behavior).
- `YearOption::LastYear` stays in core for API compatibility (`last-year` in GitHub fetch), but no default or UI path produces it.

## Approaches considered

- Fixed counts per shade (1/2/3/4): rejected — GitHub shades are relative to the year's max, so 4 commits can be the lightest shade.
- Plain wheel over a cell edits it: rejected — accidental edits while scrolling.
- Chosen: data-derived presets + slider + Ctrl/Shift wheel, live sync.

## Non-goals

- No change to how commits are generated, previewed or pushed.
- No draft stroke undo (still deferred).

## Left to the builder

Exact widget styling, swatch size, where the warning line wraps at narrow widths (960 px minimum window).
