# Frost spike: screenshot path, timing, RAM baseline

Task 1 of the Apple-glass redesign plan. Decides spec §5.3b (one-shot frosted overlay blur).

**Verdict: NO-GO.** The capture is correct (RGBA, whole window) but toggle → capture is about 56 ms
(median), above the 30 ms limit. Skip Tasks 11–12; use simulated glass for the overlays (fallback "a").

## RAM baseline

Release exe built from `d2a5ca7` (same code as `d6dcfc9`; only docs differ). Private working set
12 s after launch, three launches, 96 DPI (scale 1.0):

| Window (client) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 1120×740 (current default) | 12.13 MB | 12.18 MB | 12.21 MB |
| 1360×860 (resized from outside, 8 s later) | 14.07 MB | 14.05 MB | 14.02 MB |

**Baseline: 12.2 MB** (budget: 25 MB). At 1360×860: 14.0 MB.

## RAM after the redesign (acceptance)

Release exe built from `73d3003`, same counter (`Working Set - Private`), 12 s after launch, three
launches each, 96 DPI. "Drawer open" means the Guide drawer, opened 5 s after launch by a throwaway
`GCF_RAM_DRAWER` trigger (reverted, never committed).

| Window (client) | State | Run 1 | Run 2 | Run 3 | Median | Baseline |
|---|---|---|---|---|---|---|
| 1360×860 (new default) | closed | 13.88 MB | 13.18 MB | 13.68 MB | **13.7 MB** | 14.0 MB |
| 1360×860 | Guide drawer open | 14.14 MB | 14.30 MB | 14.38 MB | **14.3 MB** | — |
| 1120×740 (resized from outside at 4 s) | closed | 11.97 MB | 11.38 MB | 11.95 MB | **12.0 MB** | 12.2 MB |

Closed is under the 25 MB budget. Drawer open is 0.6 MB over closed (limit 1 MB: the overlays use
simulated glass and hold no image).

## Method

Throwaway code (reverted, never committed): with `GCF_FROST_SPIKE=1` the app opened at 1360×860,
ran the `Message::ToggleDrawer(DrawerTab::Guide)` path itself and called
`iced::window::latest().and_then(iced::window::screenshot)`. Times are request → `update` receiving
the `Screenshot`, in release builds. "Idle" means boot finished and
`needs_animation_frames() == false`.

## 1. Is it the app window, in RGBA order?

**Yes.** `size=1360x860`, `scale_factor=1`, `rgba.len()=4678400` (= 1360×860×4), first pixel
`[31, 39, 51, 255]`, alpha 255 everywhere. The checkbox pixel is `(88, 166, 255)` = `ACCENT_BLUE`
and the canvas pixel is `(13, 17, 23)` = `BG_CANVAS`, so the order is RGBA, not BGRA.

## 2. Does a capture requested in the opening `update` contain the drawer?

**No drawer pixels when idle.** `drawer_progress` was 0.000 on receipt in 10 of 10 idle launches, and
the 6 of those images that were compared pixel by pixel show no drawer. The capture taken ~1 s later,
after the slide, does show drawer and scrim.

It is **not guaranteed to be the pre-open frame**, though. In the same-launch pair that was compared,
the only difference from a capture taken before the toggle was the header chip "Hướng dẫn" already
drawn as active: a redraw ran between `update` and the screenshot. `screenshot` renders the layers of
the last drawn frame, so a late capture can include the overlay. While the app was still animating
after boot, captures took 69–870 ms and two of five arrived with `drawer_progress=1.000` (those
images were overwritten by later runs, so their content was not checked).

So "capture first, then open" is the right order if this is ever built.

## 3. Toggle → capture time at 1360×860

| Condition | Samples | Median | Range |
|---|---|---|---|
| Same `update` as the toggle, idle | 10 | 55.9 ms | 34.4 – 95.4 ms |
| Repeated capture, drawer closed, idle, first series | 25 | 41.8 ms | 23.6 – 46.0 ms (2 of 25 ≤ 30 ms) |
| Repeated capture, drawer closed, idle, second series | 25 | 55.0 ms | 48.2 – 65.9 ms |
| Same `update`, app still animating (3 s after boot) | 5 | 152 ms | 69 – 870 ms |

The two series differ by machine load; neither passes.

The cost is the render itself, not message delivery: a bare `latest()` round trip took 5–8 ms, and
three captures requested together all arrived after 126–199 ms within 1–16 ms of each other, which
implies roughly 40–65 ms per capture. `iced_tiny_skia` 0.14.1 redraws the whole scene into a new
buffer and converts it pixel by pixel, synchronously on the event loop thread, so each capture is
also a UI stall of that length.

`frost()` cost is not measured (Task 11 does not exist); it would come on top.

## Decision

Go needed (1) yes **and** capture ≤ 30 ms. (1) passes, the time does not: **no-go**.

Not measured: display scale above 100% (more physical pixels, so slower), and other machines.
