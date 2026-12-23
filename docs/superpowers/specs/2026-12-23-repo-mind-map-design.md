# Explore: repo mind map with in-map diffs

Date: 2026-12-23. Status: revision 2, approved by the owner on 2026-12-23. Revision 1 was approved on
2026-12-23; this one adds what the owner asked for after trying the zoom spike.

Clickable mockup, liked by the owner: `docs/superpowers/mockups/2026-12-23-explore-mix-frame.html`. Where
the mockup and this text differ, this text wins.

Marks: **[owner]** the owner decided it. **[call]** the designer's choice, open to correction.
**[verify]** read in source or docs but never run; step 1 must confirm it.

## Intent

The app shows how many contributions a day has, not what they were. The owner wants to open their
repos, see the commits, and see what belongs to each one (pull request, comments, changed files) as a
tree that keeps branching out. My reading of the why: answer "what did I do, in which repo, in which
PR?" without leaving the app, in a view that is a pleasure to move through.

## Goals

- A mind map: GitHub > repo > day > commit > PR, comments, files. **[owner]**
- Smooth zoom in and out, with effects that impress. **[owner]**
- Clicking a changed file shows its changes right beside it, as a card that lives in the map and zooms
  with it. **[owner]**
- The diff header holds one/two columns, previous file, next file, and text larger/smaller. **[owner]**
- Several files open at once, across commits, in one shared card; any of them can be pulled out into its
  own card. **[owner]**
- The code frame can be made larger to show more code at the same text size, by dragging its edge and by
  one button that fills the map. **[owner]**
- In two columns, the divider can be dragged. **[owner]**
- A lively background ("Nổi bật") and smooth motion everywhere. **[owner]**

## Non-goals

Write actions (merge, comment, revert), a full git graph across branches, cloning repos, a disk cache,
background polling, syntax colouring, support for PAT or public mode in this release, a background
switcher (the mockup's "Dịu" and "Hiện tại" were only for choosing), a separate window for the diff.

## Anti-goals

- Zoom that stutters. A plainer map that stays smooth beats a richer one that does not.
- Getting lost: the owner must always see where they are and how to go back.
- Showing a missing diff as "no changes", or a cut-off repo list as complete.
- Private code reaching the disk or a log.

## Constraints

- Rust, `iced` 0.14, `#![forbid(unsafe_code)]`, no web view, no open port. Windows 10/11.
- DX12 is the only GPU backend on Windows; machines without it use tiny-skia.
- The glass drifts at 30 Hz (`views/glass_gpu.rs:40`) only with a GPU, moving background on, and the
  window focused. An idle map is then redrawn, so draw is cheap; the rest of the time nothing redraws
  it, so the map asks for its own frames while it moves.
- Load tests on the owner's PC stay at or below 80-85% total CPU.
- UI text is Vietnamese; code, comments and commits are English.

## Approaches

Where the diff opens (all three were tried in a live concept):

1. Split screen: easiest to read, but the map loses half its space.
2. Floating card at fixed size: reads well, but covers branches.
3. **Card inside the map. Chosen by the owner.** The most seamless. Its cost is that text shrinks when
   zoomed out; the text size control, the fly-to and the summary state below answer that.

Several diffs at once: a card per file fills the map quickly; one shared card cannot show two files side
by side. **The mix, chosen by the owner:** one shared card, and files pulled out of it when wanted.

A larger code frame:

1. Drag only: fewest buttons, but the frame is limited by the free space right of the file.
2. Fill the map only: simplest, but the tree is hidden whenever the frame is large.
3. **Both. Chosen by the owner.** Drag to read beside the tree, fill to read a long file.

How the map is drawn **[call]**:

1. `iced` canvas: easy paths, but zooming rebuilds shapes and text, and its labels are invisible to
   the UI audits, which collect text through `Operation` (`ui_audit_tests.rs:79`).
2. **A custom widget. Chosen.** Cards are quads, titles are paragraphs shaped once, edges are cached
   geometry; all drawn under one transform. We write hit-testing and focus ourselves.
3. A wgpu shader: best glow, but needs a second renderer for tiny-skia.

## Behaviour

### Background: "Nổi bật" **[owner]**

- The map is a normal glass panel, so the app's colours show through. The spike's 96% dark cover goes.
- On top: a grid of small dots that moves and scales with the map, and one soft blue light that glides to
  the selected files. The light stops with the camera; only the app's own glass drift goes on.
- Nodes and cards are opaque. Any other text on the map (breadcrumb, zoom bar, far-away repo names) sits on
  its own dark chip, so all text at full strength keeps 4.5:1 contrast.

### Entering

- A new sidebar and rail entry "Khám phá", separate from steps 1-5 (`StepId` stays as it is).
- The map takes the center and inspector columns as one glass panel of the shell. Picking a step leaves
  Explore; the map keeps its state for the session.
- The full sidebar (232 px) shows in Explore at every window width, because the file list does not fit the
  64 px rail and the inspector's space is free **[call]**.
- Signed in through `gh` only. Otherwise the panel explains why and offers the existing sign-in step.

### Loading, one branch at a time

- Repos: all pages of `user/repos`. The app asks for 50 today (`gh_cli.rs:342`).
- Repo opened: 30 commits of the default branch, grouped by day (local time zone). The newest 3 days
  open by themselves, others stay closed. A "Tải thêm" node fetches the next 30.
- Commit opened: PRs, comments, checks and files with their patches. File clicks then need no request.
- A loading branch shows placeholder children; a failed one shows "Thử lại" there only. An empty repo
  says so. A rate limit shows the reset time and keeps what is loaded. "Làm mới" reloads by hand.

### Nodes

World size in px: repo 180x46, day 136x36, commit 256x54, PR 214x40, comment 196x40, file 222x40;
74 between levels, 13 between siblings; a parent is centred on its children. Colour marks the kind:
repo blue, day teal, commit slate, PR purple, comment amber, file green. A closed node shows "+n".
A commit shows a CI dot (green, red, amber while running, grey for none) and "private" repos a badge.

- A click on a closed node selects and opens it. A click on an open one selects it; again closes it.
- PR comments sit below their PR in the same column, indented 18 px, not in a column of their own
  **[call]**. The file column is then the last one, so a card at its opening place covers no node.
- Comments **[call]**: commit comments hang under the commit. Conversation comments and review summaries
  belong to their PR, fetched when the PR opens, 20 at a time. Line-by-line review comments are left
  out. A commit with several PRs shows each as its own node.
- Nodes never change size. A PR or comment node shows one shortened line; clicking it shows the full text
  as a section of the shared card, chosen and pulled out the same way as a file.
- When a branch opens, closes or loads, nodes that were already there slide to their new place.

### Choosing files

- A click on a file chooses only that file: other files leave the shared card and pulled-out cards close.
- Ctrl and click, or the box on the node, adds or removes a file, also from another commit or repo. The
  boxes show on hover, and on every file and commit once something is chosen.
- The box on a commit, or Ctrl and click on it, chooses or drops all its loaded files, loading them first
  if needed. A plain click on a commit only opens or closes its branch **[call]**; the mockup, whose tree
  is always open, chose the files instead.
- The sidebar, under steps 1-5, lists the chosen files by commit (title, SHA, date, CI), with +n, −n, the
  totals and a bar, and marks the pulled-out ones. A click flies to that file. With nothing chosen it says
  how to choose.
- Closing a branch keeps its chosen files; their lines then start at the closed node **[call]**. A click in
  the sidebar on such a file flies to that node and leaves the branch closed **[call]**.

### Zoom and camera

- Range 8-300%. "Vừa khung" may go below 8% so that every open node fits; the wheel then starts from
  there without a jump. Wheel zooms to the cursor; the world point under it does not move. Drag pans, with
  inertia that fades (time constant 250 ms) and stops on any press.
- Detail follows zoom, cross-fading: below ~40% blocks and repo names; from ~48% titles; from ~90% the
  second line (SHA, +/-, state).
- Repo names never go below 11 px on screen: when the node is too low they stand on a chip beside it. Where
  names would overlap, the selected and open repos win, then top to bottom; hover shows a hidden one.
- Zoom and fly-to use critically damped springs (`motion::Spring`): k = 170 for zoom (380 felt stiff in the
  spike), 95 for fly-to.
- Text must not visibly jump in size while zooming. The spike's steps of 1/16 octave were too coarse; use
  finer steps or continuous size, whichever stays inside the frame budget.
- Opening a node keeps it in place and flies so that it and its children fit. The flight never goes below
  50%, where titles can still be read, so a branch too large for that runs past the edge **[call]**.

### Effects

1. Children grow out of the parent, 28 ms apart (at most 8 steps), edges following.
2. A pulse of light runs along the path to the selected node (~600 ms, once).
3. The selected node glows and sends out one ring (550 ms).
4. Nodes off the selected path dim to half.
5. Cards change size, column count and text size over about 0.3 s; the divider and a dragged edge follow the
   pointer directly.

Nothing loops, so the map comes to rest. Reduced motion: every change is immediate, no pulse, ring or
inertia. The tiny-skia fallback uses these reduced-motion rules too, and its wheel zoom moves in fixed
steps **[call]**.

### Not getting lost

Breadcrumb at the top, minimap (150x92, draggable) and "Quay lại", "−", zoom %, "+", "Vừa khung" at
the bottom left. "Quay lại" restores the previous camera and selection (30 steps). Keys while the map has
focus (never while a text field has it): arrows walk the tree, Enter opens or closes, Space adds or removes
a file, +/-/0 zoom, F fits, Backspace goes back. Esc undoes one thing at a time: a filled frame, then the
cards, then the selection.

### Cards

**The shared card.** All chosen files that are not pulled out are sections of one card, scrolled together.

- It opens 40 px right of the file column, level with the first file, joined to each of its files by a
  line. It stays where it is while files are added; a new section scrolls into view.
- Card header: file name or "n file", +n, −n, then "Hai cột"/"Một cột", ↑, ↓, "A−", "A+", fill, close.
- Section header, which stays at the top while its file scrolls: path, +n, −n, pull out (⧉), copy the diff,
  "Mở trên GitHub", drop (✕). A click folds the section. Past 20 files, new sections start folded **[call]**.
- ↑ and ↓ **[owner]**: with one file chosen they replace it with the previous or next file of its commit,
  and the card stays still on screen, so repeated clicks work. With several, they jump between sections.

**Pulled-out cards.** At most 3. **[owner]**

- Drag a section header out of the card, or press ⧉. The last section cannot be pulled out.
- Each has its own line, scroll place, columns, divider and frame size. Text size is common to all cards.
- Drag it by its header to move it. ⇤, or dropping it on the shared card, puts it back. Its header has the
  shared card's buttons except ↑ and ↓, plus copy and "Mở trên GitHub".
- An unmoved one opens right of the shared card, or below it when side by side would push the zoom under
  80% **[call]**.
- Closing a card drops its files from the choice. If the shared card runs out of files, one pulled-out card
  becomes the shared one.

**Frame size [owner].** Changes how much code shows, never the text size.

- Drag the right edge, the bottom edge or the bottom right corner. A label shows how many lines are visible.
  Limits: 320x150 to 1600x1200 world px, and not past the edge of the map.
- Double-click on an edge or the corner returns to automatic size, and the camera brings the card back in
  view.
- The fill button (⤢, then "Thu lại"), or a double-click on the card header, makes the frame cover the map
  panel, 10 px from its edges, at 100% zoom. The sidebar stays. "Thu lại", Esc or another double-click
  restores the old frame and camera. One card can be filled at a time.
- While filled, the map does not pan or zoom and its zoom bar hides. Resizing the window refits the frame.
  Pulling out or putting back a file ends it. A file picked in the sidebar scrolls into view; if it is in
  another card, the fill ends and the camera flies there.
- Automatic size: width 410 with one column and 600 with two (pulled out: 360 and 600), growing with text
  larger than 12 px, up to 860. Height follows the content up to 400 (pulled out: 290).
- A size set by hand stays when text size or columns change, and lasts until the card closes; the shared
  card's lasts until the app closes **[call]**.

**Text and columns.**

- Text size: 10, 12, 14, 16, 20 px, default 12, kept until the app closes. The buttons turn off at the ends.
  With a card focused, Ctrl and +/- do the same.
- Text that would show below 7 px on screen is replaced by a summary: file names, +/−, coloured bars. The
  wheel over a summary goes to the map.
- One column by default: old and new line numbers, green added, red removed, changed words marked.
- Two columns: drag the divider from 20 to 80%; it catches at the middle, and a double-click returns there.
- Long lines wrap and keep their indent; nothing scrolls sideways. In two columns both sides of a row are
  as tall as the taller one. The top visible line stays in place when the frame, divider or text changes.
- The wheel over a card scrolls it and never zooms the map; Ctrl and wheel zooms the map.
- Only visible lines are drawn.
- No patch from GitHub: "GitHub không gửi nội dung thay đổi cho file này" and the link. A rename shows
  the old path.

## Data and safety

- New `crates/core/src/browse.rs` on `GhService`/`GhRunner`: queries, parsers and types
  (`FileDiff`, `Hunk`, `Line` with old/new numbers and kind). GraphQL for history, PRs, comments and
  checks; REST `commits/{sha}` for files, which carries `patch` per file.
- REST lists files in pages past 300 and stops at 3,000 **[verify]**. Load the first page, then
  "Tải thêm file".
- The runner stops `gh` after 15 s (`gh_cli.rs:18`) and buffers all output. Add an output cap (8 MB
  **[call]**) with a clear "quá lớn" error, and keep the error status instead of one merged string.
- The data layer turns tabs into spaces and cuts a line for display at 2,000 characters with a clear mark
  **[call]**; copying gives the whole line. Changed-word marks use measured widths, so CJK and emoji line up.
- Merge commits compare with the first parent **[verify]**; the header says so.
- Memory cache only, 64 MB **[call]**, keyed by account, repo and SHA; dropped on account change. Each
  request carries a sequence number so late replies are ignored, as `ReposLoaded` does.
- Validate owner, repo and SHA before building a path. `redact_secrets` runs on errors, not on
  displayed code. Commit, PR and comment text is plain text. Links pass `is_allowed_external_url`.

## Code shape

`crates/desktop/src/explore/` holds state, layout, camera, map widget and cards, in separate files.
`app.rs` gets one `Message::Explore(..)` variant; its async replies are not "from the person" (`app.rs:493`).

- The app owns the map state (camera, open branches, chosen files, cards), so it survives leaving Explore.
  Another account starts with a fresh map, and with the default text and frame sizes **[call]**.
  The widget borrows it, updates it and asks for its own redraws, so moving does not rebuild the view.
- A node is known by a stable key (repo, day, SHA, PR number, comment id, path), never by position. A branch
  is not loaded, loading, failed, empty or loaded.
- Cached text is keyed by file and content, and old entries leave one by one.
- The widget reports its labels and focus through `Operation`.
- Brought over from the spike: camera, tree placing, hit-testing, text fitting, row pairing, word marks and
  card drawing. Not brought over: its state, fake world, bench driver and background. The spike branch is
  not merged; the real work starts on a new branch from `main`.

## Order of work

0. **Spike: done.** With 600 nodes and one card the worst p95 was 10.41 ms on the GPU (limit 16.7) and 10.85 ms
   on tiny-skia (limit 33), on an RTX 4070. The "about 250 labels" target cannot occur: a real window shows
   70 at most.
1. Fix the shared types: node keys, branch states, `FileDiff`/`Hunk`/`Line`, map state and its commands.
2. Two streams at the same time. A: data layer in `crates/core` with parser and mock-runner tests. B: map and
   cards in `crates/desktop` on made-up data.
3. **Measure stream B before joining**, with the background, drifting glass and wrapped lines: 600 nodes; a
   filled two-column frame at 1900x980 while scrolling; four open cards while zooming; dragging the frame
   and the divider on a 2,000-line diff. Same p95 limits. If one fails, in this order: the spike's text steps,
   then no dots or light while moving, then wrap again only when the drag ends. Tell the owner which applied.
4. Join the streams, then a thorough review of the whole branch.
5. Later, only if the owner asks: search, "chỉ của tôi", group by PR, heatmap day to commits.

## Testing

Unit tests for layout, camera (the anchor point stays put), culling, hit-testing, diff parsing (rename,
binary, no newline at end, CRLF, several hunks), wrapping (indent, long words, Vietnamese, CJK), choosing and
pulling out files, frame size (limits, fill and restore, window resize while filled), two files whose texts
must not mix, and stale replies. Headless widget tests through
`widgets/test_rig.rs`; labels visible to the UI audits. Smoothness on the GPU is checked by hand.

## Left to the builder

Exact colours within the theme, how the light and dots are drawn, icon drawing, easing inside the ranges
above, cache eviction, file names inside `explore/`.
