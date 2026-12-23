# Explore: measurements

Date: 2026-12-23. Release profile with the feature `explore-bench`.

The verdict is that of **batch 2** (runs 6 to 10, commit `9f44eec`). Batch 1 (runs 1 to 5, commit `31aee5a`) is kept at the end: it was measured with a lighter file, all added lines and mostly short, so the left column was empty.

## Verdict

Every phase of the five runs of batch 2 is inside its p95 limit, so **no fallback of the spec was applied**. No row was marked `!invalid`.

| Limit of the spec | Worst p95 | Where | Worst single frame |
|---|---|---|---|
| GPU, 16.7 ms | 14.99 ms | card_zoom, run 9 | 23.09 ms (card_zoom, run 9) |
| tiny-skia, 33 ms, phases but zoom | 23.48 ms | card_scroll, run 7 | 35.15 ms (card_scroll, run 7) |
| tiny-skia, 33 ms, zoom phases (changed frames) | 23.32 ms | card_zoom, run 10 | 23.44 ms (card_zoom, run 7) |
| No frames of its own at rest | 0 | all five runs | |

- **No GPU run of batch 2 had the focus**, so there is no focused GPU row for the heavier file.
- The GPU margin is smallest in card_zoom: 1.7 ms.
- Only one software phase had a frame above 33 ms (card_scroll of run 7, 35.15 ms). The limit is on the p95.

## Setup

- Machine: the one of the Explore zoom spike note (Windows 11 Pro build 26300, Intel Core i5-12600KF, NVIDIA GeForce RTX 4070, 32 GB RAM, 1920x1080 at 200 Hz). Taken from that note, not queried again.
- The runs were limited to 10 of the 16 logical processors (affinity `0x3FF`, inherited from the shell that started them).
- Both batches ran with the same affinity. Build: `cargo build --release -p git-canvas-desktop --features explore-bench --locked -j 6`.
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

## Tables of batch 2

### Run 6: wgpu, 1900x980

GPU 50 -> 50 C, peak working set 212 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | changed | changed p95 | changed max | moved | focus |
|---|---|---|---|---|---|---|---|---|---|---|
| zoom_cold | 650 | 5.10 | 10.37 | 12.65 | 0.73 | 649 | 10.37 | 12.65 | 2.43 | unfocused |
| zoom_warm | 623 | 5.13 | 10.38 | 11.94 | 0.74 | 623 | 10.38 | 11.94 | 1.95 | unfocused |
| pan | 800 | 4.99 | 5.50 | 10.15 | 0.33 | 798 | 5.50 | 10.15 | 440.00 | unfocused |
| card_zoom | 458 | 9.74 | 14.76 | 18.98 | 0.40 | 458 | 14.76 | 18.98 | 1.58 | unfocused |
| card_scroll | 800 | 5.00 | 5.47 | 6.47 | 0.53 | 800 | 5.47 | 6.47 | 11999.17 | unfocused |
| frame_drag | 798 | 5.00 | 5.53 | 10.85 | 0.54 | 797 | 5.53 | 10.85 | 325.25 | unfocused |
| divider_drag | 799 | 4.99 | 5.58 | 6.64 | 0.35 | 587 | 5.57 | 6.64 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | 0.00 | 0.00 | 0.00 | unfocused |

### Run 7: tiny-skia, 1360x860 (`--software`)

GPU 50 -> 50 C, peak working set 76 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | changed | changed p95 | changed max | moved | focus |
|---|---|---|---|---|---|---|---|---|---|---|
| zoom_cold | 824 | 5.37 | 5.79 | 13.20 | 0.32 | 33 | 12.71 | 13.20 | 2.46 | focused |
| zoom_warm | 715 | 5.48 | 6.20 | 11.38 | 0.32 | 34 | 11.21 | 11.38 | 2.05 | focused |
| pan | 575 | 6.26 | 9.77 | 12.94 | 0.32 | 574 | 9.77 | 12.94 | 439.99 | focused |
| card_zoom | 730 | 5.37 | 5.77 | 23.44 | 0.41 | 20 | 23.28 | 23.44 | 1.29 | focused |
| card_scroll | 187 | 21.21 | 23.48 | 35.15 | 0.48 | 187 | 23.48 | 35.15 | 11946.23 | unfocused |
| frame_drag | 323 | 5.67 | 21.41 | 26.45 | 0.50 | 151 | 22.47 | 26.45 | 320.74 | unfocused |
| divider_drag | 564 | 5.56 | 15.59 | 24.11 | 0.47 | 389 | 16.98 | 24.11 | 52.56 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | 0.00 | 0.00 | 0.00 | unfocused |

### Run 8: wgpu, 1900x980

GPU 50 -> 50 C, peak working set 212 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | changed | changed p95 | changed max | moved | focus |
|---|---|---|---|---|---|---|---|---|---|---|
| zoom_cold | 632 | 5.07 | 10.49 | 19.02 | 0.72 | 631 | 10.49 | 19.02 | 2.43 | unfocused |
| zoom_warm | 617 | 5.12 | 10.42 | 12.39 | 0.75 | 617 | 10.42 | 12.39 | 1.96 | unfocused |
| pan | 799 | 4.99 | 5.60 | 9.14 | 0.34 | 797 | 5.60 | 9.14 | 440.00 | unfocused |
| card_zoom | 455 | 9.65 | 14.69 | 20.44 | 0.42 | 455 | 14.69 | 20.44 | 1.58 | unfocused |
| card_scroll | 800 | 5.00 | 5.44 | 6.83 | 0.55 | 800 | 5.44 | 6.83 | 11999.29 | unfocused |
| frame_drag | 799 | 4.99 | 5.51 | 9.66 | 0.53 | 798 | 5.51 | 9.66 | 320.10 | unfocused |
| divider_drag | 800 | 4.99 | 5.52 | 7.71 | 0.42 | 585 | 5.51 | 7.71 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | 0.00 | 0.00 | 0.00 | unfocused |

### Run 9: wgpu, 1900x980

GPU 50 -> 50 C, peak working set 212 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | changed | changed p95 | changed max | moved | focus |
|---|---|---|---|---|---|---|---|---|---|---|
| zoom_cold | 632 | 5.07 | 10.39 | 16.53 | 0.73 | 631 | 10.39 | 16.53 | 2.43 | unfocused |
| zoom_warm | 636 | 5.09 | 10.42 | 12.82 | 0.75 | 636 | 10.42 | 12.82 | 1.95 | unfocused |
| pan | 800 | 4.99 | 5.60 | 7.46 | 0.33 | 799 | 5.60 | 7.46 | 439.99 | unfocused |
| card_zoom | 451 | 9.65 | 14.99 | 23.09 | 0.43 | 451 | 14.99 | 23.09 | 1.58 | unfocused |
| card_scroll | 799 | 4.99 | 5.39 | 10.12 | 0.53 | 799 | 5.39 | 10.12 | 12000.87 | unfocused |
| frame_drag | 800 | 4.99 | 5.45 | 7.73 | 0.53 | 799 | 5.45 | 7.73 | 324.27 | unfocused |
| divider_drag | 799 | 5.00 | 5.39 | 8.78 | 0.39 | 587 | 5.37 | 8.78 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | 0.00 | 0.00 | 0.00 | unfocused |

### Run 10: tiny-skia, 1360x860 (`--software`)

GPU 50 -> 49 C, peak working set 76 MB, exit 0.

| phase | frames | p50 | p95 | max | draw p95 | changed | changed p95 | changed max | moved | focus |
|---|---|---|---|---|---|---|---|---|---|---|
| zoom_cold | 720 | 5.46 | 6.02 | 13.92 | 0.27 | 33 | 12.75 | 13.92 | 2.46 | unfocused |
| zoom_warm | 717 | 5.46 | 6.34 | 12.24 | 0.27 | 34 | 11.58 | 12.24 | 2.05 | unfocused |
| pan | 573 | 6.74 | 9.85 | 14.90 | 0.30 | 571 | 9.85 | 14.90 | 440.00 | unfocused |
| card_zoom | 700 | 5.43 | 5.80 | 23.34 | 0.39 | 20 | 23.32 | 23.34 | 1.29 | unfocused |
| card_scroll | 209 | 19.26 | 20.40 | 22.74 | 0.41 | 206 | 20.40 | 22.74 | 11919.21 | unfocused |
| frame_drag | 338 | 5.75 | 19.62 | 24.58 | 0.45 | 162 | 19.80 | 24.58 | 324.10 | unfocused |
| divider_drag | 565 | 5.58 | 14.57 | 22.09 | 0.46 | 386 | 16.46 | 22.09 | 50.17 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | 0.00 | 0.00 | 0.00 | unfocused |

## Observations on batch 2

- card_zoom is the heaviest phase on the GPU (p50 9.65 to 9.74 ms, p95 14.69 to 14.99 ms). Phase maxima above 16.7 ms on the GPU: card_zoom 18.98, 20.44 and 23.09 ms, zoom_cold 19.02 ms.
- In software, card_scroll is the slowest (p50 21.21 and 19.26 ms, about 50 frames a second).
- The two drags of frame_drag and of divider_drag take 3 of the 4 s; in the last second nothing is held, which lowers the p95 of all frames a little. Read `changed p95` beside it: at most 5.57 ms on the GPU, and in software 22.47 ms (frame_drag) and 16.98 ms (divider_drag).
- Almost every frame_drag frame on the GPU counts as changed, the idle second included. A likely reason, read in `Cards::place` and not measured: the pulled-out cards glide to their new places beside the resized card.

## Not measured

- The wrap of a 20,000-line file when an edge is let go; the frame drag used the 2,000-line file.
- Memory after opening many commits. The working set above is that of `sample(600)`, read every 5 s.
- The sidebar was not part of batch 1. The glass waves and the pointer light are not part of the bench (it only lets the glass drift), nor is the queue of requests behind `Explore::update`.

# Batch 1: the lighter file

## Verdict of batch 1

Every phase of every run of batch 1 is inside its p95 limit, so no fallback of the spec was applied. In software, the p95 of the three zoom phases is that of frames that mostly drew nothing (see "Software zoom" above).

| Limit of the spec | Worst p95 measured | Where |
|---|---|---|
| GPU, 16.7 ms, focused | 13.55 ms | card_zoom, run 2 |
| GPU, 16.7 ms, all rows | 14.84 ms | card_zoom, run 4 (unfocused) |
| tiny-skia, 33 ms (no focused row) | 21.23 ms | frame_drag, run 5 (unfocused) |
| No frames of its own at rest | 0 | all five runs |

The software result rests on one run whose window never had the focus.

The 45.95 ms frame of card_zoom in run 4 is unexplained. That run had lost the focus; whether that is the cause is not known.

## Tables of batch 1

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
