# Explore zoom spike: measurements

Date: 2026-12-23. Build: commit `08de9dd` (`spike: time only moving frames in grow, add --size`), release profile.

## Setup

- Machine: Windows 11 Pro, build 10.0.26300. CPU Intel Core i5-12600KF (10 cores, 16 logical processors, max 3.7 GHz). GPU NVIDIA GeForce RTX 4070, driver version 32.0.15.6636 as reported by Windows. RAM 32 GB in 2 modules. Display 1920x1080 at 200 Hz, read from the GPU's current refresh rate. These values come from read-only queries (Win32_Processor, Win32_VideoController, Win32_PhysicalMemory, Win32_OperatingSystem) on the same machine after the runs. No user name, computer name or serial number is recorded.
- Build: `cargo build --release -p git-canvas-desktop --locked -j 8`. Cargo reported the binary as up to date (`Finished release` in 0.46 s), so no new compile was needed for this commit.
- Exe: `target/release/git-canvas-desktop.exe`.
- Window sizes: the `--size` value, in logical px. Each CSV's `width` and `height` columns carry the size the bench recorded.
- Runs: one at a time, the window brought to the front with `WScript.Shell.AppActivate` about 1 s after it opened, nothing else started on the PC during a run. The 13 runs were limited to 10 of the 16 logical processors (affinity `0x3FF`, inherited from the process that started the script). Whether the four focused repeats had the same limit is not recorded. The script is `.superpowers/sdd/2026-12-23-explore-zoom-spike/measure.ps1` (git-ignored); its log and CSVs are in `.superpowers/sdd/2026-12-23-explore-zoom-spike/bench/`.
- Every run used `--explore-spike --bench <csv>` plus the flags below. No run hit the 60 s limit; all 13 exited with code 0 after 25.3 to 25.7 s.

| Run | Flags after `--explore-spike --bench <csv>` |
|---|---|
| 01, 02, 03 | `--nodes 600 --size 1360x860` (three repeats of the same run) |
| 04 | `--nodes 600 --size 1200x860` |
| 05 | `--nodes 600 --size 1600x900` |
| 06 | `--nodes 600 --size 1900x980` |
| 07 | `--nodes 200 --size 1360x860` |
| 08 | `--nodes 2000 --size 1360x860` |
| 09 | `--nodes 600 --size 1360x860 --text continuous` |
| 10 | `--nodes 600 --size 1360x860 --text hidden` |
| 11 | `--nodes 200 --size 1360x860 --software` |
| 12 | `--nodes 600 --size 1360x860 --software` |
| 13 | `--nodes 600 --size 1600x900 --software` |

Runs 01 to 10 use the GPU (`wgpu`). Runs 11 to 13 use the software renderer (`tiny-skia`). Runs 01 to 10 use the default `--text stepped` unless a flag says otherwise.

The four focused repeats (see Focused check) used these flags after `--explore-spike --bench <csv>`: `--nodes 600 --size 1360x860`; `--nodes 600 --size 1900x980`; `--nodes 600 --size 1360x860 --text continuous`; and `--nodes 600 --size 1600x900 --software`. These lines are reconstructed from the nodes, text, backend, width and height columns of each CSV. No saved log or script shows the exact command lines the coordinator used.

## Focus caveat

The 13 runs in the tables below are all marked `!unfocused`. For these runs `AppActivate` returned True, yet the map recorded that its window did not have the focus. So the return value of `AppActivate` is not proof that a window has focus. I did not establish why the shell that ran the script could not bring the window to the front. The rows of the 13 runs are kept as measured, not re-run or re-labelled.

The four focused repeats (see Focused check) are different: their rows carry no `!unfocused` mark, and the coordinator's foreground check, read from its console output and not saved to a file, shows the window in front for almost every sample (see Focused check). These four cases are the clean measurements; the 13 runs are not.

## Tables: every row of every run

Columns: `frames` is the number of timed intervals (for `rest`, the frames the map asked for itself). `p50`, `p95`, `max` are frame intervals in ms. `draw p95` is the CPU time inside the map's draw, in ms. `labelled max` is the largest label count in that phase. `focus` is the file's flag.

### Run 01: GPU, 600 nodes, 1360x860, stepped (r1)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 783 | 4.96 | 7.89 | 17.75 | 0.57 | 63 | unfocused |
| zoom_warm | 792 | 4.97 | 7.64 | 17.98 | 0.51 | 63 | unfocused |
| pan | 591 | 4.99 | 5.65 | 29.06 | 0.22 | 27 | unfocused |
| grow | 356 | 4.99 | 5.69 | 7.03 | 0.30 | 29 | unfocused |
| diff_zoom | 782 | 4.96 | 8.33 | 10.96 | 0.16 | 22 | unfocused |
| diff_scroll | 600 | 4.99 | 5.29 | 7.32 | 0.10 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 02: GPU, 600 nodes, 1360x860, stepped (r2)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 782 | 4.97 | 7.98 | 18.69 | 0.52 | 63 | unfocused |
| zoom_warm | 785 | 4.97 | 7.74 | 25.13 | 0.49 | 63 | unfocused |
| pan | 600 | 4.99 | 5.36 | 8.67 | 0.20 | 27 | unfocused |
| grow | 356 | 4.99 | 5.23 | 5.81 | 0.31 | 29 | unfocused |
| diff_zoom | 773 | 4.95 | 8.38 | 57.83 | 0.18 | 22 | unfocused |
| diff_scroll | 600 | 4.99 | 5.48 | 8.16 | 0.10 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 03: GPU, 600 nodes, 1360x860, stepped (r3, with CPU and memory sampling)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 785 | 4.97 | 7.86 | 17.94 | 0.57 | 63 | unfocused |
| zoom_warm | 791 | 4.98 | 7.54 | 11.03 | 0.50 | 63 | unfocused |
| pan | 600 | 4.99 | 5.41 | 8.61 | 0.19 | 27 | unfocused |
| grow | 356 | 5.00 | 5.32 | 6.57 | 0.34 | 29 | unfocused |
| diff_zoom | 781 | 4.96 | 8.30 | 11.21 | 0.16 | 22 | unfocused |
| diff_scroll | 600 | 4.99 | 5.31 | 7.96 | 0.10 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

Sampling for run 03 (`run03-gpu-600-1360x860-r3-resources.csv`): 20 one-second samples, not the roughly 25 the run lasted. Total CPU was 0.0 to 9.3 % (mean 3.5 %). The working set of the process that owns the window was 126.3 to 148.0 MB.

### Run 04: GPU, 600 nodes, 1200x860, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 778 | 4.97 | 8.24 | 18.51 | 0.50 | 63 | unfocused |
| zoom_warm | 790 | 4.98 | 7.89 | 9.15 | 0.49 | 63 | unfocused |
| pan | 600 | 4.99 | 5.30 | 8.95 | 0.20 | 27 | unfocused |
| grow | 356 | 4.99 | 5.23 | 6.09 | 0.34 | 29 | unfocused |
| diff_zoom | 772 | 4.96 | 8.64 | 10.95 | 0.15 | 22 | unfocused |
| diff_scroll | 601 | 4.99 | 5.25 | 6.92 | 0.10 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 05: GPU, 600 nodes, 1600x900, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 776 | 4.98 | 8.19 | 18.93 | 0.64 | 66 | unfocused |
| zoom_warm | 796 | 4.97 | 7.34 | 9.32 | 0.59 | 66 | unfocused |
| pan | 599 | 4.99 | 5.46 | 9.30 | 0.31 | 28 | unfocused |
| grow | 356 | 4.99 | 5.44 | 6.57 | 0.36 | 29 | unfocused |
| diff_zoom | 768 | 4.95 | 8.83 | 10.32 | 0.16 | 24 | unfocused |
| diff_scroll | 600 | 4.99 | 5.35 | 6.92 | 0.10 | 14 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 06: GPU, 600 nodes, 1900x980, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 778 | 4.98 | 7.87 | 17.44 | 0.66 | 70 | unfocused |
| zoom_warm | 791 | 4.97 | 7.57 | 9.50 | 0.62 | 70 | unfocused |
| pan | 600 | 4.99 | 5.39 | 8.57 | 0.32 | 30 | unfocused |
| grow | 356 | 4.99 | 5.21 | 5.90 | 0.38 | 32 | unfocused |
| diff_zoom | 759 | 4.97 | 9.03 | 10.46 | 0.19 | 27 | unfocused |
| diff_scroll | 599 | 4.99 | 5.32 | 7.08 | 0.10 | 15 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 07: GPU, 200 nodes, 1360x860, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 787 | 4.95 | 7.84 | 16.51 | 0.45 | 62 | unfocused |
| zoom_warm | 789 | 4.96 | 7.84 | 9.32 | 0.40 | 62 | unfocused |
| pan | 599 | 4.99 | 5.35 | 9.32 | 0.24 | 27 | unfocused |
| grow | 333 | 4.99 | 5.22 | 6.33 | 0.34 | 29 | unfocused |
| diff_zoom | 775 | 4.97 | 8.48 | 11.18 | 0.14 | 24 | unfocused |
| diff_scroll | 600 | 4.99 | 5.26 | 7.06 | 0.09 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 08: GPU, 2000 nodes, 1360x860, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 773 | 4.98 | 8.09 | 19.51 | 2.11 | 62 | unfocused |
| zoom_warm | 786 | 4.98 | 7.86 | 9.15 | 2.09 | 62 | unfocused |
| pan | 599 | 4.99 | 5.42 | 9.27 | 0.32 | 27 | unfocused |
| grow | 333 | 4.99 | 5.26 | 6.28 | 0.48 | 29 | unfocused |
| diff_zoom | 777 | 4.97 | 8.31 | 10.62 | 0.17 | 24 | unfocused |
| diff_scroll | 600 | 4.99 | 5.40 | 6.59 | 0.11 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 09: GPU, 600 nodes, 1360x860, `--text continuous`

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 785 | 5.00 | 5.43 | 17.72 | 0.95 | 63 | unfocused |
| zoom_warm | 793 | 4.99 | 5.42 | 15.81 | 0.94 | 63 | unfocused |
| pan | 599 | 4.99 | 5.24 | 12.77 | 0.20 | 27 | unfocused |
| grow | 356 | 4.99 | 5.20 | 5.54 | 0.31 | 29 | unfocused |
| diff_zoom | 630 | 5.12 | 10.22 | 17.18 | 0.84 | 22 | unfocused |
| diff_scroll | 600 | 4.99 | 5.24 | 9.21 | 0.07 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 10: GPU, 600 nodes, 1360x860, `--text hidden`

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 800 | 4.99 | 5.19 | 7.32 | 0.48 | 0 | unfocused |
| zoom_warm | 799 | 4.99 | 5.21 | 10.16 | 0.48 | 0 | unfocused |
| pan | 596 | 4.99 | 5.24 | 26.38 | 0.20 | 24 | unfocused |
| grow | 355 | 4.99 | 5.32 | 11.74 | 0.38 | 29 | unfocused |
| diff_zoom | 800 | 4.99 | 5.24 | 6.23 | 0.14 | 0 | unfocused |
| diff_scroll | 598 | 4.99 | 5.26 | 16.11 | 0.11 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 11: software (`tiny-skia`), 200 nodes, 1360x860, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 761 | 5.00 | 6.99 | 17.51 | 0.26 | 62 | unfocused |
| zoom_warm | 763 | 5.18 | 6.68 | 8.19 | 0.07 | 62 | unfocused |
| pan | 588 | 5.41 | 6.10 | 8.07 | 0.03 | 27 | unfocused |
| grow | 238 | 6.62 | 7.71 | 15.99 | 1.87 | 23 | unfocused |
| diff_zoom | 536 | 7.16 | 9.70 | 12.56 | 0.09 | 24 | unfocused |
| diff_scroll | 434 | 6.93 | 8.71 | 10.76 | 0.06 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

### Run 12: software (`tiny-skia`), 600 nodes, 1360x860, stepped (with CPU and memory sampling)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 737 | 5.22 | 7.28 | 17.35 | 0.28 | 63 | unfocused |
| zoom_warm | 745 | 5.20 | 6.82 | 8.81 | 0.09 | 63 | unfocused |
| pan | 588 | 5.37 | 6.20 | 7.68 | 0.04 | 27 | unfocused |
| grow | 242 | 6.64 | 7.46 | 8.72 | 1.71 | 24 | unfocused |
| diff_zoom | 540 | 7.27 | 9.41 | 11.71 | 0.10 | 22 | unfocused |
| diff_scroll | 432 | 7.02 | 8.81 | 10.39 | 0.06 | 11 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

Sampling for run 12 (`run12-sw-600-1360x860-resources.csv`): 20 one-second samples, not the roughly 25 the run lasted. Total CPU was 0.0 to 15.0 % (mean 8.6 %). The working set of the process that owns the window was 45.8 to 64.1 MB. The parent process that starts the `--software` window is not counted.

### Run 13: software (`tiny-skia`), 600 nodes, 1600x900, stepped

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 587 | 6.48 | 9.09 | 18.67 | 0.39 | 66 | unfocused |
| zoom_warm | 578 | 6.77 | 9.47 | 12.43 | 0.11 | 66 | unfocused |
| pan | 434 | 6.81 | 8.24 | 12.16 | 0.05 | 28 | unfocused |
| grow | 198 | 8.05 | 9.46 | 10.27 | 2.04 | 25 | unfocused |
| diff_zoom | 457 | 8.56 | 11.29 | 16.00 | 0.45 | 24 | unfocused |
| diff_scroll | 396 | 7.49 | 9.15 | 10.77 | 0.07 | 14 | unfocused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | unfocused |

## Focused check

Four runs were repeated one at a time with the same exe (commit `08de9dd`), with the window in front. The coordinator polled `GetForegroundWindow` every 0.4 s during each run and read the counts from its console output. The counts were not saved to a file, so no file in `bench/` shows them. The window was in front in:

- gpu-600-1360x860: 62 of 63 samples.
- gpu-600-1900x980: 61 of 62 samples.
- gpu-600-1360x860-continuous: 62 of 63 samples.
- sw-600-1600x900: 61 of 62 samples.

The coordinator reports that the missed sample in the first file came before the window opened. The misses in the other three files were not looked into. The CSVs are in `.superpowers/sdd/2026-12-23-explore-zoom-spike/bench/focused/`, which is git-ignored like the other bench files. `bench/diag-focus.csv` has the same bytes as `bench/focused/gpu-600-1360x860.csv`. The files do not show which run wrote it; the coordinator has confirmed that it is the polled run, copied to `bench/focused/gpu-600-1360x860.csv`.

### Focused: gpu-600-1360x860 (wgpu, 600 nodes, 1360x860, stepped)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 781 | 4.97 | 7.88 | 18.55 | 0.56 | 63 | focused |
| zoom_warm | 797 | 4.97 | 7.32 | 8.75 | 0.48 | 63 | focused |
| pan | 600 | 5.00 | 5.17 | 8.23 | 0.17 | 27 | focused |
| grow | 356 | 5.00 | 5.17 | 5.33 | 0.33 | 29 | focused |
| diff_zoom | 770 | 4.96 | 8.68 | 10.17 | 0.14 | 22 | focused |
| diff_scroll | 601 | 5.00 | 5.21 | 6.63 | 0.08 | 11 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | focused |

### Focused: gpu-600-1900x980 (wgpu, 600 nodes, 1900x980, stepped)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 770 | 4.98 | 8.15 | 18.03 | 0.77 | 70 | focused |
| zoom_warm | 783 | 4.98 | 7.81 | 9.34 | 0.69 | 70 | focused |
| pan | 599 | 4.99 | 5.16 | 9.90 | 0.27 | 30 | focused |
| grow | 356 | 5.00 | 5.16 | 6.18 | 0.42 | 32 | focused |
| diff_zoom | 760 | 4.97 | 9.28 | 11.12 | 0.21 | 27 | focused |
| diff_scroll | 599 | 5.00 | 5.18 | 7.40 | 0.13 | 15 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | focused |

### Focused: gpu-600-1360x860-continuous (wgpu, 600 nodes, 1360x860, continuous)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 781 | 5.00 | 5.43 | 18.54 | 1.02 | 63 | focused |
| zoom_warm | 783 | 5.01 | 5.38 | 16.90 | 0.98 | 63 | focused |
| pan | 600 | 4.99 | 5.17 | 8.58 | 0.31 | 27 | focused |
| grow | 356 | 5.00 | 5.14 | 12.24 | 0.39 | 29 | focused |
| diff_zoom | 539 | 5.52 | 10.41 | 16.61 | 0.81 | 22 | focused |
| diff_scroll | 599 | 5.00 | 5.18 | 8.20 | 0.13 | 11 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | focused |

### Focused: sw-600-1600x900 (tiny-skia, 600 nodes, 1600x900, stepped)

| phase | frames | p50 | p95 | max | draw p95 | labelled max | focus |
|---|---|---|---|---|---|---|---|
| zoom_cold | 606 | 6.26 | 8.86 | 19.19 | 0.36 | 66 | focused |
| zoom_warm | 628 | 6.25 | 8.15 | 11.19 | 0.10 | 66 | focused |
| pan | 452 | 6.68 | 7.30 | 9.25 | 0.05 | 28 | focused |
| grow | 202 | 7.88 | 8.80 | 10.03 | 1.78 | 25 | focused |
| diff_zoom | 451 | 8.74 | 10.85 | 13.31 | 0.16 | 24 | focused |
| diff_scroll | 406 | 7.34 | 8.69 | 10.53 | 0.07 | 14 | focused |
| rest | 0 | 0.00 | 0.00 | 0.00 | 0.00 | 0 | focused |

### Focused against the unfocused runs

Each row sets the focused p95 beside the p95 of the unfocused run or runs for the same case. The last column is the focused value minus the mean of the unfocused values, in ms. For the GPU cases every phase differs by at most 0.35 ms. On tiny-skia the focused p95 is lower than the unfocused p95 in all six phases, by 0.23 to 1.32 ms. The rest phase is 0 in both. Four cases cannot show whether focus changes the timing in general. They show that the GPU focused and unfocused runs agree closely, and that the tiny-skia case differs.

| case | phase | focused p95 | unfocused p95 | focused minus unfocused mean |
|---|---|---|---|---|
| gpu-600-1360x860 (compared with runs 01, 02, 03) | zoom_cold | 7.88 | 7.89 / 7.98 / 7.86 | -0.03 |
| gpu-600-1360x860 (compared with runs 01, 02, 03) | zoom_warm | 7.32 | 7.64 / 7.74 / 7.54 | -0.32 |
| gpu-600-1360x860 (compared with runs 01, 02, 03) | pan | 5.17 | 5.65 / 5.36 / 5.41 | -0.30 |
| gpu-600-1360x860 (compared with runs 01, 02, 03) | grow | 5.17 | 5.69 / 5.23 / 5.32 | -0.24 |
| gpu-600-1360x860 (compared with runs 01, 02, 03) | diff_zoom | 8.68 | 8.33 / 8.38 / 8.30 | +0.34 |
| gpu-600-1360x860 (compared with runs 01, 02, 03) | diff_scroll | 5.21 | 5.29 / 5.48 / 5.31 | -0.15 |
| gpu-600-1900x980 (compared with run 06) | zoom_cold | 8.15 | 7.87 | +0.28 |
| gpu-600-1900x980 (compared with run 06) | zoom_warm | 7.81 | 7.57 | +0.24 |
| gpu-600-1900x980 (compared with run 06) | pan | 5.16 | 5.39 | -0.23 |
| gpu-600-1900x980 (compared with run 06) | grow | 5.16 | 5.21 | -0.05 |
| gpu-600-1900x980 (compared with run 06) | diff_zoom | 9.28 | 9.03 | +0.25 |
| gpu-600-1900x980 (compared with run 06) | diff_scroll | 5.18 | 5.32 | -0.14 |
| gpu-600-1360x860-continuous (compared with run 09) | zoom_cold | 5.43 | 5.43 | +0.00 |
| gpu-600-1360x860-continuous (compared with run 09) | zoom_warm | 5.38 | 5.42 | -0.04 |
| gpu-600-1360x860-continuous (compared with run 09) | pan | 5.17 | 5.24 | -0.07 |
| gpu-600-1360x860-continuous (compared with run 09) | grow | 5.14 | 5.20 | -0.06 |
| gpu-600-1360x860-continuous (compared with run 09) | diff_zoom | 10.41 | 10.22 | +0.19 |
| gpu-600-1360x860-continuous (compared with run 09) | diff_scroll | 5.18 | 5.24 | -0.06 |
| sw-600-1600x900 (compared with run 13) | zoom_cold | 8.86 | 9.09 | -0.23 |
| sw-600-1600x900 (compared with run 13) | zoom_warm | 8.15 | 9.47 | -1.32 |
| sw-600-1600x900 (compared with run 13) | pan | 7.30 | 8.24 | -0.94 |
| sw-600-1600x900 (compared with run 13) | grow | 8.80 | 9.46 | -0.66 |
| sw-600-1600x900 (compared with run 13) | diff_zoom | 10.85 | 11.29 | -0.44 |
| sw-600-1600x900 (compared with run 13) | diff_scroll | 8.69 | 9.15 | -0.46 |

## Worst p95 per run and phase group

- Card closed: `zoom_cold`, `zoom_warm`, `pan`, `grow`.
- Card open: `diff_zoom`, `diff_scroll`.

| Run | Size | Nodes | Text | Backend | Card closed worst p95 | Card open worst p95 | Rest frames |
|---|---|---|---|---|---|---|---|
| 01 | 1360x860 | 600 | stepped | wgpu | 7.89 | 8.33 | 0 |
| 02 | 1360x860 | 600 | stepped | wgpu | 7.98 | 8.38 | 0 |
| 03 | 1360x860 | 600 | stepped | wgpu | 7.86 | 8.30 | 0 |
| 04 | 1200x860 | 600 | stepped | wgpu | 8.24 | 8.64 | 0 |
| 05 | 1600x900 | 600 | stepped | wgpu | 8.19 | 8.83 | 0 |
| 06 | 1900x980 | 600 | stepped | wgpu | 7.87 | 9.03 | 0 |
| 07 | 1360x860 | 200 | stepped | wgpu | 7.84 | 8.48 | 0 |
| 08 | 1360x860 | 2000 | stepped | wgpu | 8.09 | 8.31 | 0 |
| 09 | 1360x860 | 600 | continuous | wgpu | 5.43 | 10.22 | 0 |
| 10 | 1360x860 | 600 | hidden | wgpu | 5.32 | 5.26 | 0 |
| 11 | 1360x860 | 200 | stepped | tiny-skia | 7.71 | 9.70 | 0 |
| 12 | 1360x860 | 600 | stepped | tiny-skia | 7.46 | 9.41 | 0 |
| 13 | 1600x900 | 600 | stepped | tiny-skia | 9.47 | 11.29 | 0 |

## Verdict per spec limit

The p95 limits below are met at up to 70 labelled nodes, the most labels any tested run showed (run 06 and gpu-600-1900x980). The spec's 'about 250 labelled on screen' condition was not measured: no tested size reached more than 70 labels. That part of the spec stays open for the owner. The spec also asks for 1200 and 1600 px widths: 1200 px was measured on the GPU only (run 04), and tiny-skia at 1200 px was not measured. 1600 px was measured on the GPU (run 05) and on tiny-skia (run 13).

Limits: p95 at most 16.7 ms on the GPU and 33 ms on tiny-skia with 600 nodes, card closed and open; 0 own frames at rest. The verdicts first use the focused rows, then the unfocused rows.

Focused rows (four files):

- GPU, 600 nodes, card closed: **met**. Worst p95 is 8.15 ms (gpu-600-1900x980).
- GPU, 600 nodes, card open: **met**. Worst p95 is 10.41 ms (gpu-600-1360x860-continuous). Stepped text: 9.28 ms (gpu-600-1900x980).
- tiny-skia, 600 nodes, card closed: **met**. Worst p95 is 8.86 ms (sw-600-1600x900).
- tiny-skia, 600 nodes, card open: **met**. Worst p95 is 10.85 ms (sw-600-1600x900).
- Rest: **met**. The rest row reports 0 frames requested by the map in all four focused runs.

Unfocused rows (13 runs, all flagged `!unfocused`):

- GPU, 600 nodes, card closed: **met**. Worst p95 across runs 01 to 06, 09 and 10 is 8.24 ms (run 04).
- GPU, 600 nodes, card open: **met**. Worst p95 across the same runs is 10.22 ms (run 09, `--text continuous`). Stepped text: 9.03 ms (run 06).
- tiny-skia, 600 nodes, card closed: **met**. The worst across the 600 node runs is 9.47 ms, run 13 (1600x900). Run 12 (1360x860) is 7.46 ms.
- tiny-skia, 600 nodes, card open: **met**. The worst across the 600 node runs is 11.29 ms, run 13. Run 12 is 9.41 ms.
- Rest: **met**. The rest row reports 0 frames requested by the map in all 13 runs.

Single frames above 16.7 ms occur, although the limit applies to p95. Every row with `max` above 16.7 ms in the 17 files (13 runs and 4 focused files), taken from the CSVs:

| file | phase | backend | max (ms) |
|---|---|---|---|
| run01-gpu-600-1360x860-r1 | zoom_cold | wgpu | 17.75 |
| run01-gpu-600-1360x860-r1 | zoom_warm | wgpu | 17.98 |
| run01-gpu-600-1360x860-r1 | pan | wgpu | 29.06 |
| run02-gpu-600-1360x860-r2 | zoom_cold | wgpu | 18.69 |
| run02-gpu-600-1360x860-r2 | zoom_warm | wgpu | 25.13 |
| run02-gpu-600-1360x860-r2 | diff_zoom | wgpu | 57.83 |
| run03-gpu-600-1360x860-r3 | zoom_cold | wgpu | 17.94 |
| run04-gpu-600-1200x860 | zoom_cold | wgpu | 18.51 |
| run05-gpu-600-1600x900 | zoom_cold | wgpu | 18.93 |
| run06-gpu-600-1900x980 | zoom_cold | wgpu | 17.44 |
| run08-gpu-2000-1360x860 | zoom_cold | wgpu | 19.51 |
| run09-gpu-600-continuous | zoom_cold | wgpu | 17.72 |
| run09-gpu-600-continuous | diff_zoom | wgpu | 17.18 |
| run10-gpu-600-hidden | pan | wgpu | 26.38 |
| run11-sw-200-1360x860 | zoom_cold | tiny-skia | 17.51 |
| run12-sw-600-1360x860 | zoom_cold | tiny-skia | 17.35 |
| run13-sw-600-1600x900 | zoom_cold | tiny-skia | 18.67 |
| gpu-600-1360x860-continuous | zoom_cold | wgpu | 18.54 |
| gpu-600-1360x860-continuous | zoom_warm | wgpu | 16.90 |
| gpu-600-1360x860 | zoom_cold | wgpu | 18.55 |
| gpu-600-1900x980 | zoom_cold | wgpu | 18.03 |
| sw-600-1600x900 | zoom_cold | tiny-skia | 19.19 |

The `zoom_cold` max is 16.51 to 19.51 ms in GPU runs 01 to 09, and 7.32 ms in run 10 (text hidden). In the three focused GPU files it is 18.03 to 18.55 ms. These are single-frame values, and I did not check what caused them.

## Labelled count per size

The spec asks for 'about 250 labelled on screen' at 600 nodes. No tested size reached more than 70 labelled nodes. The largest `labelled max` was 70, at 1900x980 with 600 nodes (run 06 and the focused gpu-600-1900x980 file). The about-250 condition was not measured and stays open for the owner.

| Size | Nodes | Text | Backend | labelled max (all phases) |
|---|---|---|---|---|
| 1360x860 | 200 | stepped | wgpu | 62 |
| 1360x860 | 600 | stepped | wgpu | 63 |
| 1200x860 | 600 | stepped | wgpu | 63 |
| 1600x900 | 600 | stepped | wgpu | 66 |
| 1900x980 | 600 | stepped | wgpu | 70 |
| 1360x860 | 2000 | stepped | wgpu | 62 |
| 1360x860 | 600 | continuous | wgpu | 63 |
| 1360x860 | 600 | hidden | wgpu | 29 (0 while the camera zooms) |
| 1360x860 | 200 | stepped | tiny-skia | 62 |
| 1360x860 | 600 | stepped | tiny-skia | 63 |
| 1600x900 | 600 | stepped | tiny-skia | 66 |

In these runs the label count did not rise with the node count: 2000 nodes reached 62, the same as 200 nodes. The 2000-node run (08) does not draw 2000 nodes at once: its zoom starts at the 8% floor, where the final review's probe found only about 254 nodes inside a 1000x700 view. That is very likely why the label count did not rise, but it was not checked at the size of the run.

## Known limits of the method

- `draw_p95_ms` is only the CPU time inside the map's draw. It does not include presentation or GPU time.
- Software zoom uses the exact factor instead of wheel notches, so its p50 is optimistic.
- `grow` counts only frames that changed the map.
- The 13 runs in the tables are all `!unfocused` (see the focus caveat). The four focused repeats are clean, but they are only four cases, so the focused numbers do not measure focus effects in general.
- The sampling for runs 03 and 12 holds 20 samples for runs of about 25 s. The cause is not checked.
- Working sets are for the process that owns the window. For `--software` runs the parent process that starts the window is not counted.
- The display refresh is 200 Hz (read from the GPU's current refresh rate), so one refresh is 5 ms. That is not a floor for the recorded intervals: on tiny-skia, an earlier development run recorded a p50 of 0.46 ms for software `grow` frames in which nothing changed. GPU p50 values run from 4.95 to 5.52 ms, and software p50 values from 5.00 to 8.74 ms, over all non-rest rows of the 13 runs and 4 focused files.
