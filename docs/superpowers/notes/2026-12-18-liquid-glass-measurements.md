# Liquid glass: measurements and what was not checked

Release builds, 1360x860, DX12, 200 Hz display. Frame time is the interval between two
`RedrawRequested` events; the display's own period is 5 ms. The figures come from builds made
along the way, not from the final commit, because the owner ended the measuring early.

## Frame time

| Scene | Build | p95 | Worst |
| --- | --- | --- | --- |
| Waves | `c6d3e73` | 5.47 ms | 15.48 ms |
| Drawer opening and closing | `43fd29e` | 14.30 ms | 33.70 ms |
| Same scripted run, before the new controls | before Task 5 | 5.54 ms | 22.05 ms |
| Drift at rest (held at 30 fps) | `c6d3e73` | 33.75 ms | 35.48 ms |

The limit for motion is 16.7 ms (60 fps) at p95. The 14.3 ms could not be reproduced later.

## Memory (private working set)

- Before this work, and on the software renderer: about 24 MB.
- Glass on DX12: about 104 MB after 12 s; the prototype reached 128 to 136 MB with the drawer moving.
- About 70 MB in the first seconds: 69.6 MB in one run of `92c576d`, 70.3 MB in one of `c49ffc0`.

## Not checked

- Frame time of the final build: the waves redraw the whole heatmap on every frame since
  `7f65189`, and that cost is unmeasured.
- Display scale 125 and 150 %, and a monitor change, in a real window. Minimise and restore was
  tried once: the app kept responding and closed normally; the picture after it was not looked at.
- A lost GPU: iced 0.14 has no recovery from it. It is written to `gpu-lost.log` in the app's
  storage folder.
- A weak integrated GPU. A machine without DX12 uses the software renderer, without waves and drift.
