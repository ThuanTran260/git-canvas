# README That Moves Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Both READMEs show the app at work without a click.

**Architecture:** A script cuts the recorded scenes into animated WebP images, with a view that follows
the action. The READMEs show them in `<picture>` elements with a still JPEG inside.

**Tech Stack:** FFmpeg 9.1, Pillow, GitHub Markdown.

**Spec:** `docs/superpowers/specs/2026-12-24-readme-motion-design.md`

## Global Constraints

- Under 1.3 MB for each animation; 800x500 in the rows.
- No email address, no private repository name, no painted day in 2024 or earlier.
- Work files stay in the git-ignored `.superpowers/sdd/2026-12-24-readme-motion/`.

## Review Focus

- A phone: the rows have two columns; the words must stay readable.
- The light theme of GitHub: the images are dark and must not look broken on white.
- A visitor who has turned off moving images: the still picture has to say enough.
- Every link and image path resolves from `README.md` and from `README.vi.md`.

### Task 1: Animations

**Files:** Create `docs/images/{en,vi}/{hero,paint,auto-fill,commit,explore}.{webp,jpg}`

- [ ] Cut the five clips in both languages; each loops and holds its last picture for a moment.
- [ ] Check size, dimensions and one frame per second of all ten.

### Task 2: READMEs

**Files:** Modify `README.md`, `README.vi.md`; delete the six PNG screenshots and the poster

- [ ] Hero animation, link to the video, four rows; the rest of the text unchanged.
- [ ] Render both with GitHub's own Markdown API and look at them at desktop and phone width.

### Task 3: Review and pull request

- [ ] A fresh Opus 5.6 worker reviews the branch; its findings are handled.
- [ ] Push and open the pull request.
