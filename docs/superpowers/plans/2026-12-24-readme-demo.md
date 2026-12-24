# README and Demo Video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An English README with a Vietnamese twin, screenshots and a 45-60 s demo video of the real app.

**Architecture:** A scripted mouse drives the release build while FFmpeg `gfxcapture` records its
window. A `gh.exe` stand-in, on the `PATH` of that process only, asks GitHub for public repositories
only and hides email addresses. Work files stay in the git-ignored `.superpowers/sdd/2026-12-24-readme-demo/`.

**Tech Stack:** FFmpeg 9.1, Python (psutil, Pillow), Rust (stand-in), Markdown.

**Spec:** `docs/superpowers/specs/2026-12-24-readme-demo-design.md`

## Global Constraints

- MP4: H.264, yuv420p, 1080p, 45-60 s, under 10 MB, no sound.
- No private repository name and no email address in any frame.
- Commits only in a throwaway repository without a remote; no push.
- App settings and history restored byte for byte.

## Review Focus

- A private repository name in the map or a picker: the stand-in's output is checked before the app starts.
- An email in the repository panel or commit list: frames are looked at one by one, every second.
- Settings not restored after a failed take: hashes compared with the backup.
- README links or images that do not resolve: every relative link is checked.
- A claim that is not true of version 1.0.0: checked against the code and the old README.

### Task 1: Safe recording setup

- [x] Back up both app data folders and store SHA-256 of each file.
- [x] Create the throwaway repository (no remote, noreply author).
- [x] Build the `gh.exe` stand-in: `user/repos` gets `visibility=public`, `user/emails` returns `[]`, everything else goes to the real `gh`.
- [x] Verify: listing through the stand-in returns 0 private repositories.

### Task 2: Record

- [x] Tell the owner, start the app, find the positions of the controls.
- [x] Record the four scenes; take the screenshots.
- [x] Close the app, restore the settings, compare hashes.

### Task 3: Edit

- [x] Cut, caption, add title and end cards, encode.
- [x] Verify with `ffprobe`: duration, size, codec. Look at one frame per second for private data.

### Task 4: READMEs

- [x] Write `README.md` and `README.vi.md`, add `docs/images/`.
- [x] Check every relative link; commit.

### Task 5: Publish (owner)

- [ ] The owner approves the video and attaches it on GitHub; the link goes into both READMEs.
