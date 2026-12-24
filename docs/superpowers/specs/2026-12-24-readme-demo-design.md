# README and demo video: design

Approved by the owner on 2026-12-24.

## Intent

Present the app as a portfolio piece: a visitor understands what it does in under a minute, from a
short video and an English README.

## Decisions

- **Video:** 45-60 s, 1080p H.264 MP4 without sound, under 10 MB (the limit for a video attached on a
  free GitHub plan). English captions; the app's own interface stays Vietnamese.
- **Story:** sync the contribution graph, paint days, create the commits, explore the map.
- **README.md** in English, with a full Vietnamese **README.vi.md**; each links to the other. Order:
  logo and one line, video, features with screenshots, install, usage, security; building and
  packaging last.
- **Hosting:** the owner chose to commit the English MP4 as `docs/videos/demo.mp4`; both READMEs show a
  poster that links to it. Screenshots are committed under `docs/images/`.

## Constraints

- The real app with real public data. No private repository name and no email address in any frame.
- Commits are made only in a throwaway repository without a remote. Nothing is pushed, and the
  recording says so by ending before the push step.
- The owner's app settings and history are backed up before recording and restored byte for byte.
- The owner is told before the app window opens, and approves the video before it is published.
- Every claim in the README is one the code or the old README supports. The `.exe` files are unsigned,
  and there is no release and no licence yet: the README does not suggest otherwise.

## Approaches

1. **Scripted recording of the real window with FFmpeg (chosen):** repeatable, one tool to install.
2. Manual recording with OBS and CapCut: more freedom in editing, but every retake is manual work.
3. A video rendered from test snapshots: no privacy concern, but it is not the app in use.

## Left to the builder

Exact captions, timing, crops, zooms and which screenshots to use.
