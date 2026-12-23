# Explore: measurements

Date: 2026-12-23. Release profile with the feature `explore-bench`.

**Batch 1 (below, commit `31aee5a`) was measured with a lighter file than the bench has now.** Its long file was all added lines, mostly short, so the left column was empty. Its verdict says nothing about a real modification; the runs with the heavier file are still to come.

## Verdict of batch 1

Every phase of every run is inside its p95 limit, so no fallback of the spec was applied. In software, the p95 of the three zoom phases is that of frames that mostly drew nothing (see "Software zoom").

| Limit of the spec | Worst p95 measured | Where |
|---|---|---|
| GPU, 16.7 ms, focused | 13.55 ms | card_zoom, run 2 |
| GPU, 16.7 ms, all rows | 14.84 ms | card_zoom, run 4 (unfocused) |
| tiny-skia, 33 ms (no focused row) | 21.23 ms | frame_drag, run 5 (unfocused) |
| No frames of its own at rest | 0 | all five runs |

The software result rests on one run whose window never had the focus.

## Setup

- Machine: the one of the Explore zoom spike note (Windows 11 Pro build 26300, Intel Core i5-12600KF, NVIDIA GeForce RTX 4070, 32 GB RAM, 1920x1080 at 200 Hz). Taken from that note, not queried again.
- The runs were limited to 10 of the 16 logical processors (affinity `0x3FF`, inherited from the shell that started them).
- Build: `cargo build --release -p git-canvas-desktop --features explore-bench --locked -j 6`.
- Command: `git-canvas-desktop --explore-bench <csv> --size WxH [--software]`. It shows the real Explore view on `sample(600)`, made-up data, with no account and no request to GitHub. A script sends the mouse events; the real mouse and keys do not reach the view.
- One window at a time, at least 15 s after the run before. The GPU temperature was read before and after each run. No `cargo` or `rustc` process was there right after any run.
- Frames follow the display on the GPU; in software they are spaced at least 5 ms apart.
- Times are frame intervals in ms; `draw p95` is the time the view took to draw. `moved` is how far what the phase drives went: the zoom factor (zoom, card_zoom), screen px (pan), world px of card width (frame_drag), scrolled px (card_scroll), percent (divider_drag).

## What the bench has since batch 1

- The long file is a modification of 2,000 lines in 20 hunks: context, removed/added pairs with changed words marked, lone adds and removes, Vietnamese text and code, 30 % of the lines longer than a column of the filled frame at 1900x980. The other three cards show modifications of 80 lines.
- The real sidebar of the app stands beside the map, with made-up facts.
- Three more columns: `changed`, `changed_p95_ms`, `changed_max_ms`, the frames after which the camera, a card, its scroll or its split was other than before.
- **Software zoom:** the wheel goes in whole 1.2x steps there and tiny-skia draws nothing without damage, so for zoom_cold, zoom_warm and card_zoom in software the verdict uses `changed_p95_ms`, not the p95 of all frames.
- A row outside `rest` with no frames, no changed frame or `moved` 0 is marked `!invalid`.
- The wrap when an edge is let go is timed in frame_drag; a phase of its own sets the scene for the divider.

## Tables

### Run 1: wgpu, 1360x860

GPU 48 -> 49 C, peak working set 189 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | moved | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 696 | 5.05 | 10.03 | 14.04 | 0.63 | 2.42 | focused |
| zoom_warm | 715 | 5.02 | 10.00 | 12.85 | 0.59 | 1.96 | focused |
| pan | 799 | 4.99 | 5.28 | 6.53 | 0.53 | 440.00 | focused |
| card_zoom | 482 | 9.74 | 10.68 | 12.41 | 0.30 | 1.58 | focused |
| card_scroll | 800 | 4.99 | 5.28 | 5.82 | 0.21 | 11999.93 | focused |
| frame_drag | 799 | 4.99 | 5.39 | 9.39 | 0.32 | 320.00 | focused |
| divider_drag | 800 | 4.99 | 5.27 | 9.02 | 0.25 | 50.17 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | focused |

### Run 2: wgpu, 1900x980 (first of three)

GPU 49 -> 49 C, peak working set 197 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | moved | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 658 | 5.05 | 10.28 | 15.07 | 0.72 | 2.43 | focused |
| zoom_warm | 645 | 5.06 | 10.24 | 11.26 | 0.74 | 1.95 | focused |
| pan | 800 | 4.99 | 5.27 | 7.48 | 0.34 | 440.00 | focused |
| card_zoom | 464 | 9.68 | 13.55 | 16.75 | 0.39 | 1.58 | focused |
| card_scroll | 800 | 5.00 | 5.25 | 6.00 | 0.29 | 11999.15 | focused |
| frame_drag | 799 | 4.99 | 5.27 | 9.58 | 0.50 | 320.00 | focused |
| divider_drag | 797 | 5.00 | 5.27 | 10.32 | 0.34 | 50.17 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | focused |

### Run 3: wgpu, 1900x980 (second)

GPU 49 -> 49 C, peak working set 202 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | moved | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 674 | 5.04 | 10.10 | 15.03 | 0.69 | 2.43 | focused |
| zoom_warm | 680 | 5.04 | 10.13 | 11.08 | 0.65 | 1.95 | focused |
| pan | 800 | 5.00 | 5.33 | 8.80 | 0.30 | 439.99 | focused |
| card_zoom | 475 | 9.72 | 10.89 | 14.46 | 0.34 | 1.58 | focused |
| card_scroll | 800 | 4.99 | 5.32 | 6.69 | 0.27 | 11999.75 | focused |
| frame_drag | 800 | 4.99 | 5.30 | 6.87 | 0.46 | 320.00 | focused |
| divider_drag | 800 | 4.99 | 5.29 | 7.76 | 0.39 | 50.17 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | focused |

### Run 4: wgpu, 1900x980 (third)

GPU 49 -> 50 C, peak working set 197 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | moved | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 646 | 5.08 | 10.39 | 15.49 | 0.73 | 2.43 | focused |
| zoom_warm | 633 | 5.08 | 10.33 | 13.49 | 0.76 | 1.96 | focused |
| pan | 798 | 4.99 | 5.40 | 6.74 | 0.34 | 440.00 | focused |
| card_zoom | 445 | 9.76 | 14.84 | 45.95 | 0.41 | 1.58 | unfocused |
| card_scroll | 800 | 4.99 | 5.50 | 8.02 | 0.35 | 12000.99 | unfocused |
| frame_drag | 799 | 4.99 | 5.53 | 9.20 | 0.52 | 320.00 | unfocused |
| divider_drag | 799 | 4.99 | 5.60 | 9.61 | 0.37 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | unfocused |

### Run 5: tiny-skia, 1360x860 (`--software`)

GPU 49 -> 49 C, peak working set 73 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | moved | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 714 | 5.50 | 6.15 | 14.48 | 0.35 | 2.46 | unfocused |
| zoom_warm | 714 | 5.49 | 6.29 | 11.82 | 0.33 | 2.05 | unfocused |
| pan | 604 | 6.05 | 9.39 | 11.50 | 0.32 | 440.00 | unfocused |
| card_zoom | 696 | 5.45 | 5.90 | 23.85 | 0.39 | 1.36 | unfocused |
| card_scroll | 221 | 18.03 | 19.52 | 22.29 | 0.27 | 12000.43 | unfocused |
| frame_drag | 211 | 18.93 | 21.23 | 23.48 | 0.44 | 328.24 | unfocused |
| divider_drag | 392 | 8.21 | 17.34 | 20.80 | 0.44 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | unfocused |

## Observations on batch 1

- card_zoom is the heaviest phase on the GPU in batch 1: p50 about 9.7 ms, twice that of the drags, so about every other refresh of the 200 Hz display is missed.
- Single frames above 16.7 ms on the GPU: card_zoom of run 2 (16.75 ms) and of run 4 (45.95 ms, the run that lost the focus).
- In software, card_scroll (p50 18.03 ms) and frame_drag (p50 18.93 ms) run at about 55 frames a second, inside the limit.
- The sweep does not reach both ends of its range: `moved` is 2.4 cold and 1.95 warm, where the script asks for 2.8.

## Not measured

- The wrap of a 20,000-line file when an edge is let go; the frame drag used the 2,000-line file.
- Memory after opening many commits. The working set above is that of `sample(600)`, read every 5 s.
- The sidebar was not part of batch 1. The pointer light is not part of the bench, nor is the queue of requests behind `Explore::update`.
