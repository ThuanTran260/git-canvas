# README that moves: design

Approved by the owner on 2026-12-24.

## Why

Someone who opens the repository should see what the app does within seconds, without pressing
anything. The model is the README of `stablyai/orca`. The demo video does not do this: GitHub never
starts a video by itself, and an MP4 in the repository is only a link.

## What

- **Animated WebP images.** GitHub treats them as pictures, so they play and loop by themselves.
- **Order of the page:** logo, name, one line, badges; one large animation (paint the graph, then
  `GIT` appears); a link to the full 52-second video; four features, each a row with the words on the
  left and an animation on the right; then Install, Usage and the rest, unchanged.
- **The four features:** paint your graph, Auto-fill, preview then commit, explore repositories.
- **Two languages:** `README.vi.md` has the same layout with the Vietnamese interface.
- The six PNG screenshots and the video poster are replaced.

## Constraints

- Each animation is under 1.3 MB. Those in the rows are 800x500, about 10-12 frames a second.
- Each has a still JPEG as the `<img>` inside `<picture>`, for browsers that cannot show WebP.
- Made from the scenes already recorded; the app is not recorded again.
- No email address and no private repository name in any frame. No painted day in 2024 or earlier.

## Approaches

1. **Animated WebP (chosen):** starts by itself, full colour, about 0.5-1 MB for ten seconds.
2. GIF: starts by itself, but is usually larger and has only 256 colours.
3. Video attached through GitHub's editor: sharp, but the reader has to press play.

## Not in this change

A licence, a release to download, the repository's description and topics.
