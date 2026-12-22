# Explore Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship "Khám phá": a zoomable mind map of the owner's repos, commits, PRs, comments and files, with diffs in resizable cards inside the map.

**Architecture:** `crates/core/src/browse/` asks GitHub through the existing `gh` runner and returns plain types. `crates/desktop/src/explore/` holds a tree keyed by stable keys, a map state owned by the app in a `RefCell`, and one custom widget that draws and handles input without rebuilding the view. `app.rs` gains one message variant.

**Tech Stack:** Rust 1.100.1, iced 0.14 (wgpu and the vendored tiny-skia), tokio, serde_json, chrono, the `gh` CLI.

**Spec:** `docs/superpowers/specs/2026-12-23-repo-mind-map-design.md` (revision 2). Mockup: `docs/superpowers/mockups/2026-12-23-explore-mix-frame.html`. Spike code to port from (read only, never merged): `git show spike/explore-zoom:crates/desktop/src/spike/<file>`.

## Global Constraints

- `#![forbid(unsafe_code)]`; no new dependency; no web view; no open port.
- UI text is Vietnamese with full diacritics; code, comments, tests and commit messages are English.
- Colours only as constants in `theme.rs` and fonts only from `theme.rs`: the audits `no_hex_colours_outside_theme` and `mono_font_only_in_data_sites` must pass (extend their allow-list only for `explore/` files that draw code or paths).
- Text at full strength has at least 4.5:1 contrast on what is behind it.
- Zoom 8-300%; "Vừa khung" may go lower. Springs: k = 170 zoom, 95 fly-to, 130 cards. Pan inertia 250 ms.
- Text sizes 10, 12, 14, 16, 20, default 12. At most 3 pulled-out cards. Frame 320x150 to 1600x1200 world px. Fill inset 10 px at 100%. Divider 20-80%, catches the middle within 1.5 points.
- p95 frame time: 16.7 ms on the GPU, 33 ms on tiny-skia. At rest the map asks for no frames.
- Reduced motion (and tiny-skia): every change is immediate; no pulse, ring or inertia.
- Private code never reaches the disk or a log. `redact_secrets` on errors. Links only through `is_allowed_external_url`.
- No file under `explore/` or `browse/` above about 700 lines without its tests.
- One cargo command at a time per worktree, always with `--locked`; the focused test while working, the crate's whole suite and `cargo clippy -p <crate> --all-targets --locked -- -D warnings` once before the commit.

## Review Focus

- A commit with thousands of changed lines, or a minified one-line file: opens and scrolls without a freeze (Tasks 3, 5, 8).
- Replies that arrive late, after "Làm mới", an account change or closing the branch: ignored, no crash, no foreign data (Task 10).
- "Làm mới" while cards are open: cards of files that still exist stay; the others close (Tasks 4, 6, 10).
- Titles, paths and code with emoji, CJK, control or bidirectional characters: cut and drawn in place, never reorder the UI around them (Tasks 3, 5, 7).
- Tiny or zero-sized map, and resizing the window while a card is filled: no panic, no NaN camera, the card is refitted (Tasks 4, 6, 11).

## Lanes and order

Four worktrees, each with its own `target`. The coordinator merges a lane into `explore/build` after its review is clean, and brings the other lanes up to date.

| Wave | explore-core | explore-build | explore-lane-b | explore-lane-c |
|---|---|---|---|---|
| 0 | | Task 1 | | |
| 1 | Task 2 | Task 3, then 6 | Task 4 | Task 5 |
| 2 | Task 10 | Task 9 | Task 7 | Task 8 |
| 3 | | Task 11, then 12 | test pass | |

Each task: implementer, then a fresh reviewer; findings go back to the implementer until clean. After waves 1, 2 and 3 a separate tester attacks the merged result. The whole branch gets a final review at the end.

---

### Task 1: Shared types

**Files:**
- Create: `crates/core/src/browse/mod.rs`; Modify: `crates/core/src/lib.rs` (`pub mod browse;`)
- Create: `crates/desktop/src/explore/mod.rs`, `crates/desktop/src/explore/key.rs`; Modify: `crates/desktop/src/main.rs` (`mod explore;`)

**Interfaces — Produces** (all `Debug, Clone, PartialEq`; `Eq`/`Hash`/`Ord` where noted):

```rust
// crates/core/src/browse/mod.rs
pub struct RepoId(Arc<str>);          // Eq Hash Ord; "owner/name"
impl RepoId { pub fn parse(s: &str) -> Option<Self>; pub fn as_str(&self) -> &str; pub fn owner(&self) -> &str; pub fn name(&self) -> &str }
pub struct Sha(Arc<str>);             // Eq Hash Ord; 40 lowercase hex
impl Sha { pub fn parse(s: &str) -> Option<Self>; pub fn as_str(&self) -> &str; pub fn short(&self) -> &str /* 7 */ }

pub enum Ci { None, Running, Passed, Failed }                       // Copy Eq
pub struct RepoEntry { pub id: RepoId, pub private: bool, pub url: String }
pub struct CommitEntry { pub sha: Sha, pub title: String, pub author: String, pub at: DateTime<Utc>,
    pub added: u32, pub removed: u32, pub ci: Ci, pub parents: u32, pub url: String }
pub struct History { pub commits: Vec<CommitEntry>, pub next: Option<String> }

pub enum PrState { Open, Draft, Merged, Closed }                    // Copy Eq
pub struct PrEntry { pub number: u64, pub title: String, pub body: String, pub state: PrState, pub author: String, pub url: String, pub comments: u32 }
pub struct CommentEntry { pub id: String, pub author: String, pub body: String, pub at: DateTime<Utc>, pub url: String }
pub struct CommentPage { pub comments: Vec<CommentEntry>, pub next: Option<String> }

pub enum FileStatus { Added, Modified, Removed, Renamed, Other }    // Copy Eq
pub enum LineKind { Context, Add, Remove, Hunk, Note }              // Copy Eq; Note = "\ No newline at end of file"
pub struct Line { pub kind: LineKind, pub old: Option<u32>, pub new: Option<u32>, pub text: String, /* whole line when `text` was cut */ pub full: Option<String> }
pub struct FileDiff { pub path: String, pub old_path: Option<String>, pub status: FileStatus, pub added: u32, pub removed: u32,
    /* None: GitHub sent no patch */ pub lines: Option<Vec<Line>>, pub url: String }
pub struct CommitDetail { pub files: Vec<Arc<FileDiff>>, pub next_files: Option<u32>, pub prs: Vec<PrEntry>, pub comments: Vec<CommentEntry>, pub merge: bool }

pub enum BrowseErrorKind { NotInstalled, SignedOut, RateLimited { reset: Option<DateTime<Utc>> }, TooLarge, NotFound, Timeout, Other }
pub struct BrowseError { pub kind: BrowseErrorKind, /* Vietnamese, redacted */ pub message: String }

// crates/desktop/src/explore/key.rs
pub enum Key {                                                       // Eq Hash Ord
    Root, Repo(RepoId), Day(RepoId, NaiveDate), Commit(RepoId, Sha),
    Pr(RepoId, Sha, u64), Comment(RepoId, Sha, Option<u64>, Arc<str>), File(RepoId, Sha, Arc<str>),
    /* helper nodes under a parent */ More(Box<Key>), Pending(Box<Key>, u8), Failed(Box<Key>), Empty(Box<Key>),
}
impl Key { pub fn repo(&self) -> Option<&RepoId>; pub fn commit(&self) -> Option<Key>; pub fn is_item(&self) -> bool /* File, Pr, Comment */ }
```

- [ ] **Step 1:** Write tests: `RepoId::parse` accepts `a/b`, `Ab-1/c.d_e`; rejects `""`, `a`, `a/b/c`, `../x`, `a/..`, `a/b?x`, `a b/c`, names over 100 characters. `Sha::parse` accepts 40 hex (upper case is lowered), rejects 39, 41 and `g`. `Key::File(..).commit()` is the commit's key; `Key::Repo(..).commit()` is `None`; `is_item` is true only for the three item kinds.
- [ ] **Step 2:** Run `cargo test -p git-canvas-core --locked browse` and see them fail to compile.
- [ ] **Step 3:** Implement the types above exactly. So that later lanes never edit the same lines, also create now, each with only its module comment and declared in its `mod.rs`: `browse/{query,patch,cache}.rs` (`patch.rs` with a temporary `pub fn parse_patch(_patch: &str) -> Vec<Line> { Vec::new() }`) and `explore/{tree,layout,camera,sample,diff_text,cards,frame,state,map,scene,backdrop,shaped,card_view,card_input,card_body,chrome,minimap,side,load}.rs`; the feature `explore-bench = []` in `crates/desktop/Cargo.toml`; and `theme::explore` with these constants: `KIND_ROOT` 0071e3/5fb0ff, `KIND_REPO` 2b4a92/6f9bff, `KIND_DAY` 17506a/37b4d3, `KIND_COMMIT` 22345f/7088bd, `KIND_PR` 43367f/a08bf0, `KIND_COMMENT` 5a4320/ffb340, `KIND_FILE` 17503f/35d08f, `KIND_HELPER` 1c2a4e/5a6b95 (each a `(fill, rim)` pair of `Color`), `EDGE` 8faff0 at 0.40, `PATH` 8fc4ff, `DOT` aac8ff at 0.30, `LIGHT` 5496ff at 0.38, `CHIP` 0e1a46 at 0.88, `CARD` 101d45, `CARD_HEADER` 1a2b5f, `CARD_SECTION` 152450, `CARD_RIM` aac8ff at 0.38, `ADDED` 4fd67c, `REMOVED` ff7b72, `HUNK` 3c82ff, each tint alpha `TINT` 0.16 and `MARK_TINT` 0.35. `explore/mod.rs` holds the module lines and `#![allow(dead_code)]`, which Task 11 removes. In `ui_audit_tests.rs` allow the mono font in `explore/{scene,card_view,card_body,diff_text,side}.rs`.
- [ ] **Step 4:** Both crates' tests for these modules pass; clippy is clean.
- [ ] **Step 5:** Commit `feat: add the shared types of Explore`.

### Task 2: GitHub queries

**Files:**
- Modify: `crates/core/src/gh_cli.rs`; Create: `crates/core/src/browse/query.rs`; Modify: `crates/core/src/browse/mod.rs` (`mod query;`)

**Interfaces — Consumes:** Task 1 types; `browse::patch::parse_patch(&str) -> Vec<Line>`, which returns no lines until Task 3 is merged, so no test here may depend on the parsed lines.
**Produces:**

```rust
// gh_cli.rs: GhRunError gains `pub status: Option<u16>` and `pub kind: GhFailure` { NotFound, Timeout, TooLarge, Http, Other }
pub const GH_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
// browse/query.rs, on GhService
pub async fn browse_repos(&self) -> Result<Vec<RepoEntry>, BrowseError>;
pub async fn browse_history(&self, repo: &RepoId, after: Option<&str>) -> Result<History, BrowseError>;       // 30 a page
pub async fn browse_commit(&self, repo: &RepoId, sha: &Sha) -> Result<CommitDetail, BrowseError>;
pub async fn browse_more_files(&self, repo: &RepoId, sha: &Sha, page: u32) -> Result<(Vec<Arc<FileDiff>>, Option<u32>), BrowseError>;
pub async fn browse_pr_comments(&self, repo: &RepoId, number: u64, after: Option<&str>) -> Result<CommentPage, BrowseError>; // 20 a page
```

Facts checked against the live API on 2026-12-23: a merge commit's files from REST are those against its first parent; an error exits non-zero with the JSON body on stdout and `gh: <message> (HTTP 422)` on stderr; an unknown SHA is 422.

- [ ] **Step 1:** Tests with a mock `GhRunner` (follow the ones in `gh_cli.rs`), asserting the arguments and the result:
  - repos: pages of 100 of `user/repos?sort=pushed&per_page=100&page=N` until a page has fewer than 100; 230 repos give 3 calls and 230 entries.
  - history: one GraphQL call over `defaultBranchRef.target.history(first: 30, after: $cursor)`; values are passed with `-f name=value`, never pasted into the query; an empty repo (`defaultBranchRef: null`) gives an empty `History`. `statusCheckRollup.state`: SUCCESS is `Passed`; FAILURE and ERROR are `Failed`; PENDING and EXPECTED are `Running`; null is `None`. The title is `messageHeadline`.
  - commit: REST `repos/{repo}/commits/{sha}?per_page=300&page=1` for files, and GraphQL `object(oid:)` for `associatedPullRequests(first: 10)` and `comments(first: 50)`, run at the same time; 300 files give `next_files: Some(2)`; page 10 is the last (3,000 files); `merge` is true with more than one parent. If only the GraphQL half fails, the files still show and `prs`/`comments` are empty, unless the failure is a rate limit or sign-in.
  - PR comments: `timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW], first: 20, after:)`; reviews with an empty body are left out.
  - errors: status 401 is `SignedOut`; 403 or 429 naming a rate limit is `RateLimited`, with the reset time read from `gh api rate_limit`; 404 and 422 are `NotFound`; output over 8 MB kills `gh` and is `TooLarge` with "Dữ liệu quá lớn"; messages are redacted.
- [ ] **Step 2:** See them fail. **Step 3:** Implement; stdout is read in chunks up to the limit, stderr up to 64 KB, both drained at the same time so `gh` cannot block. Existing callers keep their behaviour.
- [ ] **Step 4:** Whole core suite and clippy pass. Add one `#[ignore]` test that calls the real API for a public repo; run it once by hand and paste the output's shape (no private names) in the report.
- [ ] **Step 5:** Commit `feat(core): browse repos, commits and pull requests through gh`.

### Task 3: Patches and the detail cache

**Files:** Create: `crates/core/src/browse/patch.rs`, `crates/core/src/browse/cache.rs`; Modify: `crates/core/src/browse/mod.rs`

**Interfaces — Produces:**

```rust
pub const LINE_LIMIT: usize = 2_000;                 // characters
pub fn parse_patch(patch: &str) -> Vec<Line>;
pub struct DetailCache { /* private */ }
impl DetailCache {
    pub const LIMIT: usize = 64 * 1024 * 1024;
    pub fn new(limit: usize) -> Self;
    pub fn set_account(&mut self, login: Option<&str>);          // another account drops everything
    pub fn get(&mut self, repo: &RepoId, sha: &Sha) -> Option<Arc<CommitDetail>>;  // marks it as used
    pub fn insert(&mut self, repo: RepoId, sha: Sha, detail: Arc<CommitDetail>);
    pub fn bytes(&self) -> usize;
}
```

- [ ] **Step 1:** Patch tests: two hunks (numbers restart from each header, `@@ -1 +1 @@` without counts works, the header line is `LineKind::Hunk` with its trailing text); added and removed lines; `\ No newline at end of file` is a `Note` without numbers; CRLF loses its `\r`; a code line that itself starts with `@@`, `+++` or `---` inside a hunk is still code; tabs go to the next multiple of 4 counted in characters; control characters and bidirectional controls (U+202A-202E, U+2066-2069) become U+FFFD in `text` and stay in `full`; a line of 100,000 characters gives a 2,000-character `text` ending in `…` and the whole line in `full`; an empty or damaged patch does not panic.
- [ ] **Step 2:** Cache tests: the oldest unused entry leaves first; `bytes()` never passes the limit; an entry larger than the limit is not kept; reinserting a key does not count twice; a new account empties it, the same account does not.
- [ ] **Step 3:** See them fail, implement, whole core suite and clippy pass.
- [ ] **Step 4:** Commit `feat(core): parse patches and keep commit details in memory`.

### Task 4: Tree and camera

**Files:** Create: `crates/desktop/src/explore/tree.rs`, `crates/desktop/src/explore/layout.rs`, `crates/desktop/src/explore/camera.rs`, `crates/desktop/src/explore/sample.rs` (made-up data; `#[cfg(any(test, feature = "explore-bench"))]`, feature added to `Cargo.toml`, off by default)

**Interfaces — Produces:**

```rust
// tree.rs
pub enum Kind { Root, Repo, Day, Commit, Pr, Comment, File, Helper }           // Copy; fn size(self) -> Size
pub enum Branch { NotLoaded, Loading, Failed(String), Empty, Loaded }
pub struct Node { pub key: Key, pub kind: Kind, pub title: String, pub detail: String, pub parent: Option<usize>, pub children: Vec<usize>,
    pub open: bool, pub branch: Branch, pub ci: Ci, pub private: bool, pub url: String, pub added: u32, pub removed: u32 }
pub struct Tree { /* nodes: Vec<Node>, parents before children; index by key */ }
impl Tree {
    pub fn new() -> Self;
    pub fn nodes(&self) -> &[Node];  pub fn find(&self, key: &Key) -> Option<usize>;  pub fn get(&self, key: &Key) -> Option<&Node>;
    pub fn revision(&self) -> u64;                                   // changes with every change
    pub fn set_repos(&mut self, repos: Vec<RepoEntry>);              // keeps what is loaded under repos that stay
    pub fn add_history(&mut self, repo: &RepoId, page: History, first: bool, offset: FixedOffset);
    pub fn set_detail(&mut self, repo: &RepoId, sha: &Sha, detail: &CommitDetail);
    pub fn add_files(&mut self, repo: &RepoId, sha: &Sha, files: &[Arc<FileDiff>], more: bool);
    pub fn add_comments(&mut self, pr: &Key, page: &CommentPage, first: bool);
    pub fn set_branch(&mut self, key: &Key, branch: Branch);         // Loading shows 3 Pending children, Failed one Failed child, Empty one Empty child
    pub fn set_open(&mut self, key: &Key, open: bool);
    pub fn path(&self, key: &Key) -> Vec<usize>;                     // root first
    pub fn files(&self, commit: &Key) -> Vec<Key>;
    pub fn neighbour(&self, key: &Key, to: Direction) -> Option<Key>; // Left parent, Right first child, Up/Down next visible node of the same level
    pub fn shown_or_ancestor(&self, key: &Key) -> Option<usize>;     // the node, or the closed node hiding it
}
// layout.rs
pub fn layout(tree: &Tree) -> Vec<Option<Rectangle>>;                // by node index; the root's top-left is the origin
pub fn bounds(rects: &[Option<Rectangle>]) -> Rectangle;
// camera.rs: ported from the spike, with
pub fn fit(&mut self, world: Rectangle, view: Size, max_scale: f32);  pub fn fit_all(&mut self, world: Rectangle, view: Size); // may pass below MIN_SCALE
pub fn state(&self) -> CameraState;  pub fn restore(&mut self, state: CameraState);  // flies back
```

- [ ] **Step 1:** Port the spike's `layout` and `camera` tests, then add: sizes from the spec, `Helper` 160x36; PR comments stand under their PR, x = PR x + 18, 13 apart, and no node of any kind has a right edge beyond the file column's right edge (222 wide) under a commit; the newest 3 days are open and the rest closed after the first page; a second page adds commits to a day that already exists without duplicating it; days use the given offset (23:30 UTC is the next day at +07:00); `set_repos` with one repo gone keeps the others' loaded branches and open flags; `More` appears only while there is a next page; every mutation keeps parents before children and the index right (check over a random sequence of 500 mutations with a fixed seed).
- [ ] **Step 2:** Camera tests: `fit_all` of 200,000 px of height in 700 px shows all of it; a wheel step from there does not jump (scale changes by exactly the factor, both ways, up to 300%); `restore(state())` returns to the same point and scale; zero, negative and NaN views change nothing.
- [ ] **Step 3:** See them fail, implement. `sample.rs`: `pub fn sample(nodes: usize) -> (Tree, Vec<(RepoId, Sha, Arc<CommitDetail>)>)`, the same every call, with Vietnamese, emoji and CJK titles, real patches, one binary file, one rename and one 2,000-line file.
- [ ] **Step 4:** Focused tests, whole desktop suite and clippy pass. **Step 5:** Commit `feat(desktop): add the Explore tree, layout and camera`.

### Task 5: Diff text and wrapping

**Files:** Create: `crates/desktop/src/explore/diff_text.rs`

**Interfaces — Consumes:** `FileDiff`, `Line`. **Produces:**

```rust
pub struct DiffText { /* lines, pairs, marks, digits */ }
impl DiffText { pub fn new(file: &FileDiff) -> Self; pub fn lines(&self) -> &[Line]; pub fn mark(&self, line: usize) -> Option<Range<usize>> /* byte range */; pub fn number_chars(&self) -> usize }
pub struct Columns { pub two: bool, pub left: f32, pub right: f32 }        // room for code, in character advances
pub struct Row { pub left: Option<usize>, pub right: Option<usize>, pub top: usize, pub height: usize }  // in text rows
pub struct Wrapped { /* rows with running tops */ }
impl Wrapped {
    pub fn new(text: &DiffText, columns: Columns) -> Self;
    pub fn height(&self) -> usize;                                         // text rows
    pub fn rows(&self) -> &[Row];  pub fn visible(&self, from: f32, to: f32) -> Range<usize>;
    pub fn pieces(&self, text: &DiffText, line: usize, right: bool) -> Vec<Piece>;  // Piece { bytes: Range<usize>, indent: f32 }
    pub fn row_of_line(&self, line: usize) -> usize;
}
pub fn advance(c: char) -> f32;                                            // ASCII and Vietnamese 1.0; measured for the rest
```

- [ ] **Step 1:** Tests: pairs and changed-word marks (port the spike's); wrapping breaks after spaces and punctuation, hard-breaks a word longer than the room, continuation pieces keep the line's own indent (at most half the room); pieces joined give the line back; combining marks and emoji sequences are never split; CJK breaks between characters; two columns make both sides as tall as the taller; `visible` agrees with a slow scan for 200 random ranges; line numbers of 5 digits widen the number column; `Wrapped::new` on a 20,000-line diff takes under 50 ms in a release build (ignored in debug) and under 1 s in debug; room of 0 or less is treated as 8 characters.
- [ ] **Step 2:** See them fail, implement, whole desktop suite and clippy pass. **Step 3:** Commit `feat(desktop): wrap diff lines for one and two columns`.

### Task 6: Cards

**Files:** Create: `crates/desktop/src/explore/cards.rs`, `crates/desktop/src/explore/frame.rs` (sizes, fill)

**Interfaces — Consumes:** `Key`, `Spring`. Pure state; positions of files come in as arguments. **Produces:**

```rust
pub struct CardId(u32);                                                     // Copy Eq Hash
pub struct Section { pub key: Key, pub folded: bool }
pub struct Card { pub id: CardId, pub sections: Vec<Section>, pub shared: bool, pub two: bool, pub split: f32, pub scroll: f32, pub moved: bool, pub frame: Frame }
impl Card { pub fn rect(&self) -> Rectangle /* world, as shown now */; pub fn target(&self) -> Rectangle }
pub enum Edge { Right, Bottom, Corner }
pub struct Cards { /* shared, pulled, text_size, filled */ }
impl Cards {
    pub fn all(&self) -> impl Iterator<Item = &Card>;  pub fn get(&self, id: CardId) -> Option<&Card>;  pub fn get_mut(&mut self, id: CardId) -> Option<&mut Card>;
    pub fn chosen(&self) -> impl Iterator<Item = &Key>;  pub fn holds(&self, key: &Key) -> Option<CardId>;
    pub fn choose_only(&mut self, key: Key);  pub fn toggle(&mut self, key: Key);  pub fn toggle_all(&mut self, keys: &[Key]);
    pub fn step(&mut self, files: &[Key], by: i32) -> Option<Key>;           // one chosen: replaces it and wraps round; several: next section
    pub fn pull_out(&mut self, key: &Key, at: Option<Point>) -> Result<CardId, PullError>;  // PullError { LastSection, TooMany }
    pub fn put_back(&mut self, id: CardId);  pub fn close(&mut self, id: CardId);  pub fn drop_key(&mut self, key: &Key);  pub fn retain(&mut self, keep: impl Fn(&Key) -> bool);
    pub fn text_px(&self) -> f32;  pub fn larger(&mut self) -> bool;  pub fn smaller(&mut self) -> bool;
    pub fn drag_edge(&mut self, id: CardId, edge: Edge, to: Point, map: Rectangle);  pub fn auto_size(&mut self, id: CardId);
    pub fn fill(&mut self, id: CardId, view: Size);  pub fn unfill(&mut self);  pub fn filled(&self) -> Option<CardId>;  pub fn refit(&mut self, view: Size);
    pub fn set_content_height(&mut self, id: CardId, height: f32);
    pub fn place(&mut self, column_right: f32, first_file_y: f32, view: Size);
    pub fn tick(&mut self, dt: f32) -> bool;  pub fn snap(&mut self);
}
```

- [ ] **Step 1:** Tests, one per rule of the spec's "Choosing files", "The shared card", "Pulled-out cards" and "Frame size": automatic width 410/600 (pulled out 360/600) times `max(1, 0.85 * text/12 + 0.15)`, at most 860; height follows content up to 400/290; a hand-set size survives text and column changes; the shared card keeps its hand-set size after it closes and reopens, a pulled-out one does not; the fourth pull-out is `TooMany` and changes nothing; the last section is `LastSection`; closing the shared card promotes the first pulled-out card; `choose_only` closes pulled-out cards; `drag_edge` clamps to 320x150, 1600x1200 and the map; `fill` is the view less 10 px a side, `unfill` gives back exactly the old rectangle, filling another card first unfills; pull-out and put-back end a fill; `refit` with a view under 20 px does not panic; a pulled-out card is placed right of the shared one, or below when both side by side would need a zoom under 80%; sections beyond the 20th start folded; `snap` equals ticking to the end; a random sequence of 1,000 calls never leaves a key in two cards, an empty card, or more than 4 cards.
- [ ] **Step 2:** See them fail, implement, whole desktop suite and clippy pass. **Step 3:** Commit `feat(desktop): add the card rules of Explore`.

### Task 7: Map widget

**Files:** Fill: `crates/desktop/src/explore/map.rs` (widget, input), `crates/desktop/src/explore/state.rs` (`MapState`), `crates/desktop/src/explore/scene.rs` (nodes, edges, effects), `crates/desktop/src/explore/backdrop.rs` (dots, light), `crates/desktop/src/explore/shaped.rs` (text cache)

**Interfaces — Consumes:** Tasks 4 and 6. **Produces:**

```rust
pub struct MapState { pub camera: Camera, pub cards: Cards, pub selected: Option<Key>, /* effects, layout, caches, history of 30 */ }
impl MapState {
    pub fn new() -> Self;
    pub fn sync(&mut self, tree: &Tree);                 // after a tree change: moves old nodes from where they are, keeps selection and cards by key
    pub fn command(&mut self, tree: &Tree, command: Command);
    pub fn layout(&self) -> &[Option<Rectangle>];  pub fn view(&self) -> Size;  pub fn scale(&self) -> f32;
}
pub enum Command { ZoomIn, ZoomOut, ZoomTo(f32), Fit, Back, Show(Key), Centre(Point) }
pub enum MapEvent { Toggle(Key), Load(Key), Changed, OpenUrl(String), Copy(Key), Notice(&'static str) }
pub fn map<'a>(tree: &'a Tree, state: &'a RefCell<MapState>, details: &'a dyn Details, still: bool) -> Element<'a, MapEvent>;
pub trait Details { fn file(&self, key: &Key) -> Option<Arc<FileDiff>>; fn text(&self, key: &Key) -> Option<Arc<str>>; }
// shaped.rs
pub struct ShapedText { /* least recently used entries leave one by one */ }
impl ShapedText { pub fn draw(&self, renderer: &mut Renderer, id: u64 /* hash of content */, content: &str, font: Font, px: f32, at: Point, color: Color, clip: Rectangle) -> f32 }
```

Cards are not drawn here; Task 11 adds them. Clicking, Ctrl and click and the boxes call `Cards`.

- [ ] **Step 1:** Port the spike's widget tests that are not about the card or the bench, against `sample(200)`. Add: state survives when the widget leaves the view and returns; after `sync` with 10 more nodes the camera, the selection and the text size are the same and old nodes start from where they were; a click on a closed commit emits `Load` when not loaded, else `Toggle`; Ctrl and click on a commit chooses its files; labels of visible nodes are reported through `Operation::text` and the widget through `focusable`; keys do nothing without focus; Space, arrows, Enter, Backspace, F, 0, + and − as in the spec; Esc order (fill, cards, selection); repo names are at least 11 px at every zoom, and two shown names never overlap; at rest no frame is asked for; a zero-sized map draws nothing; with `still`, one frame ends every motion.
- [ ] **Step 2:** See them fail, implement. Effects as in the spec's "Effects". Dots: spacing 28 world px, kept between 16 and 44 px on screen by doubling or halving. Light: `Spring` k = 60 towards the middle of the chosen files.
- [ ] **Step 3:** Whole desktop suite (audits included) and clippy pass. Render one PNG of `sample(200)` through `test_rig` at 100% and at 25% to the temp folder and check it by eye. **Step 4:** Commit `feat(desktop): draw and drive the Explore map`.

### Task 8: Drawing and driving cards

**Files:** Create: `crates/desktop/src/explore/card_view.rs` (drawing), `crates/desktop/src/explore/card_input.rs` (zones, input), `crates/desktop/src/explore/card_body.rs` (sections, scroll positions, wrapped text cache)

**Interfaces — Consumes:** Tasks 5 and 6. Until Task 7 is merged use a small private text cache; Task 11 swaps it. **Produces:**

```rust
pub enum Zone { Fill, Close, Columns, Smaller, Larger, Prev, Next, PutBack, Header, Divider, Edge(Edge), Section(Key), PullOut(Key), Copy(Key), Open(Key), Drop(Key), Body }
pub fn zone(card: &Card, body: &CardBody, scale: f32, at: Point /* world px from the card's corner */) -> Option<Zone>;
pub enum Outcome { Ignored, Captured, Changed, Step(i32), Copy(Key), Open(Key), Notice(&'static str), Look(CardId) }
pub fn handle(event: &Event, at: Option<Point>, cards: &mut Cards, bodies: &mut CardBodies, camera: &Camera, view: Size, drag: &mut CardDrag) -> Outcome;
pub fn draw(renderer: &mut Renderer, card: &Card, body: &CardBody, camera: &Camera, origin: Vector, clip: Rectangle, hover: Option<&Zone>);
pub struct CardBodies { /* by CardId: sections with DiffText, Wrapped, heights */ }
impl CardBodies { pub fn sync(&mut self, cards: &mut Cards, details: &dyn Fn(&Key) -> SectionText); }
pub enum SectionText { Loading, NoPatch { url: String }, Diff(Arc<FileDiff>), Prose { title: String, text: Arc<str>, url: String } }
```

- [ ] **Step 1:** Tests on a card at (650, 0): every zone is found at its place and at 50% zoom; wheel scrolls the body, Ctrl and wheel is `Ignored`; over a card whose text shows below 7 px the wheel is `Ignored`; dragging an edge and the divider changes size and split and shows "Thấy N dòng" with the right N; double-clicks on an edge, the divider and the header do as the spec says (two presses within 400 ms and 4 px); changing the frame width, the divider or the text size keeps the top visible line; section headers stick; a drag of a section header out of the card pulls it out and one inside folds nothing; a click folds; only visible rows are shaped (count them) with a 20,000-line file; the sections of two files with different text never show each other's text; a file without a patch shows "GitHub không gửi nội dung thay đổi cho file này"; copy gives the whole file's patch with uncut lines.
- [ ] **Step 2:** See them fail, implement. Colours come from `theme::explore`; add what is missing there. While the frame or divider moves, re-wrap only what is needed for the frame.
- [ ] **Step 3:** Whole desktop suite and clippy pass; render PNGs of one column, two columns and the summary and check them by eye. **Step 4:** Commit `feat(desktop): draw and drive the Explore cards`.

### Task 9: Chrome and sidebar

**Files:** Create: `crates/desktop/src/explore/chrome.rs`, `crates/desktop/src/explore/minimap.rs`, `crates/desktop/src/explore/side.rs`; Modify: `crates/desktop/src/views/sidebar.rs`, `crates/desktop/src/views/shell.rs`, `crates/desktop/src/icons.rs` if an icon is missing

**Interfaces — Consumes:** Task 4 (`Tree`, `Camera`), Task 6 (`Cards`). **Produces:**

```rust
pub fn breadcrumb<'a, M: Clone + 'a>(tree: &Tree, selected: Option<&Key>, on_go: fn(Key) -> M) -> Element<'a, M>;
pub fn zoom_bar<'a, M: Clone + 'a>(percent: u32, can_go_back: bool, on: ZoomBarMessages<M>) -> Element<'a, M>; // Quay lại, −, %, +, Vừa khung
pub fn minimap<'a, M: 'a>(rects: &'a [Option<Rectangle>], seen: Rectangle, on_centre: fn(Point) -> M) -> Element<'a, M>; // 150x92
pub fn chosen_list<'a, M: Clone + 'a>(groups: &[ChosenGroup], on_show: fn(Key) -> M) -> Element<'a, M>;
pub struct ChosenGroup { pub title: String, pub meta: String, pub ci: Ci, pub rows: Vec<ChosenRow> }
pub struct ChosenRow { pub key: Key, pub name: String, pub added: u32, pub removed: u32, pub pulled: bool }
// shell.rs
pub fn two_column<'a, M: 'a>(sidebar: Element<'a, M>, main: Element<'a, M>, scale: f32, surface: SurfaceInput<'a>) -> Element<'a, M>; // sidebar 232 at every width
// sidebar.rs: SidebarProps gains `explore: ExploreEntry<'a, M>` { selected: bool, on_select: M, below: Option<Element<'a, M>> }
```

- [ ] **Step 1:** Tests with the audit helpers at 1120x720, 1360x860 and 1900x980: nothing overflows or is cut; "Khám phá" is in the sidebar and in the rail with a tooltip; with it selected no step row is marked; nothing chosen shows "Chưa chọn file" and "Bấm một file trên bản đồ. Giữ Ctrl hoặc bấm ô vuông để chọn thêm."; 30 chosen files scroll inside the sidebar and the repo card stays; clicking or dragging the minimap gives world points, and an empty tree or zero view is harmless; `two_column` keeps 232 px at 1120.
- [ ] **Step 2:** See them fail, implement in the style of the neighbouring views. The breadcrumb and zoom bar stand on chips with at least 4.5:1 contrast. **Step 3:** Whole desktop suite and clippy pass. **Step 4:** Commit `feat(desktop): add the Explore entry, breadcrumb, minimap and file list`.

### Task 10: Loading

**Files:** Create: `crates/desktop/src/explore/load.rs`

**Interfaces — Consumes:** Tasks 2, 3, 4. **Produces:**

```rust
pub enum Request { Repos, History(RepoId, Option<String>), Commit(RepoId, Sha), Files(RepoId, Sha, u32), Comments(Key, Option<String>) }
pub enum Reply { Repos(Result<Vec<RepoEntry>, BrowseError>), History(RepoId, bool /* first */, Result<History, BrowseError>), Commit(RepoId, Sha, Result<Arc<CommitDetail>, BrowseError>),
    Files(RepoId, Sha, Result<(Vec<Arc<FileDiff>>, Option<u32>), BrowseError>), Comments(Key, bool, Result<CommentPage, BrowseError>) }
pub struct Loader { /* generation, in flight, cursors, cache, account */ }
impl Loader {
    pub fn new() -> Self;
    pub fn set_account(&mut self, login: Option<&str>, tree: &mut Tree) -> Vec<Ticket>;     // a new account empties the tree and asks for repos
    pub fn open(&mut self, key: &Key, tree: &mut Tree) -> Vec<Ticket>;                      // load, load more, or try again; nothing when in flight
    pub fn need(&mut self, key: &Key, tree: &mut Tree) -> Vec<Ticket>;                      // a chosen file whose detail left the cache
    pub fn refresh(&mut self, tree: &mut Tree) -> Vec<Ticket>;
    pub fn receive(&mut self, ticket: u64, reply: Reply, tree: &mut Tree) -> Received;      // Received { Applied, Stale }
    pub fn detail(&self, repo: &RepoId, sha: &Sha) -> Option<Arc<CommitDetail>>;
}
pub struct Ticket { pub id: u64, pub request: Request }
pub async fn run(gh: &GhService, request: Request) -> Reply;
```

- [ ] **Step 1:** Tests: opening a repo twice asks once; a reply from before `refresh` or an account change is `Stale` and changes nothing; a failed branch shows its message and opening its `Failed` node asks again; a rate limit shows "GitHub tạm giới hạn đến HH:MM" in local time and keeps what is loaded; `More` asks with the saved cursor; `refresh` keeps open branches and loads those again, closed ones become `NotLoaded`; a commit found in the cache opens without a request; the details of chosen files stay available while they are on a card even when the cache drops them; `run` against a mock runner maps each request to its call.
- [ ] **Step 2:** See them fail, implement, whole desktop suite and clippy pass. **Step 3:** Commit `feat(desktop): load the Explore tree branch by branch`.

### Task 11: Join everything

**Files:** Modify: `crates/desktop/src/explore/mod.rs` (`Explore`, `Message`, `update`, `view`), `explore/map.rs`, `explore/state.rs`, `crates/desktop/src/app.rs`, `ui_audit_tests.rs`, `README.md`; remove the `dead_code` allowance

**Interfaces — Consumes:** all. **Produces:** `pub struct Explore`, `pub enum explore::Message { Enter, Map(MapEvent), Command(Command), Reply(u64, Reply), Refresh, Show(Key) }`, `Message::Explore(explore::Message)` in `app.rs`; `Reply` and `Map` are not "from the person" in `from_the_person`.

- [ ] **Step 1:** Tests on `App` with a mock runner: entering shows the map and asks for repos once; picking a step leaves and coming back finds the same camera, selection and cards; signed out, or with a token or public mode, the panel explains and offers the sign-in step; opening repo, commit and file ends with a card showing that file's lines; Ctrl and click over two commits gives one card with two sections; pull out, put back, fill, Esc and resize as in the spec, through real events; the camera flies so that file and card fit, and `Look` flies to a card after automatic size; ↑ pressed twice quickly moves two files and the card stays still on screen; chosen files in a closed branch start their lines at the closed node; an account change closes all cards; copy puts the patch on the clipboard; links go through `Message::OpenExternalUrl`; the existing screens pass their audits unchanged.
- [ ] **Step 2:** See them fail, implement. Cards are drawn above nodes, filled last; events go to cards first. Replace Task 8's text cache with `ShapedText`.
- [ ] **Step 3:** `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass. Add a short "Khám phá" section to `README.md` in its language. **Step 4:** Commit `feat(desktop): open Explore from the sidebar`.

### Task 12: Measure

**Files:** Create: `crates/desktop/src/explore/bench.rs` (only with the feature `explore-bench`), `docs/superpowers/notes/2026-12-23-explore-measurements.md`

- [ ] **Step 1:** Port the spike's bench driver: `--explore-bench <csv> --size WxH [--software]` runs on `sample(600)` with these phases, about 4 s each: zoom, pan, card zoom with four cards, filled two-column scroll of the 2,000-line file, dragging the frame, dragging the divider, rest. A run closes by itself within 60 s and marks rows measured without focus.
- [ ] **Step 2:** `cargo build --release -p git-canvas-desktop --features explore-bench --locked`; measure 1360x860 and 1900x980 on the GPU and 1360x860 with `--software`, one run at a time with nothing else running; three runs of the GPU 1900x980 case.
- [ ] **Step 3:** Pass: p95 at most 16.7 ms on the GPU and 33 ms on tiny-skia in every phase, 0 frames of its own at rest. On a miss apply the spec's fallbacks in order, one at a time, and measure again.
- [ ] **Step 4:** Write the note (machine without names, table, what was applied) and commit `perf(desktop): measure Explore and keep it inside the frame budget`.
