<div align="center">

<img src="build/icon.png" alt="Contribution Filler logo" width="96">

# GitHub Contribution Filler

**A native Windows app to view your GitHub contribution graph, paint days on it, and create the matching commits in a separate repository.**

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D4)
![Rust](https://img.shields.io/badge/Rust-iced%200.14-B7410E)
![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-2EA043)

**English** · [Tiếng Việt](README.vi.md)

</div>

[![Watch the 52-second demo video](docs/images/demo-poster.png)](docs/videos/demo.mp4)

## Features

### Paint your graph

Sync the graph of your account, then drag across it to paint days, with a brush for how many commits each day gets. **Auto-fill** does it for you: a natural random pattern, pixel text, or a continuous streak. By default only empty days are painted.

![Painting days on the contribution graph](docs/images/paint-en.png)

### Check first, then commit

See every commit with its date, time and message before anything is written. Commits are created locally, in a repository you choose. Nothing reaches GitHub until you push, and you can undo the last batch as long as it has not been pushed.

![Preview of the planned commits](docs/images/commit-en.png)

### Explore your repositories

A zoomable map from repository to day, commit, pull request, comment and changed file. Click a file to read its diff right on the map. The map is read-only.

![Map of a repository with a file diff open](docs/images/explore-en.png)

### English and Vietnamese

The app follows your Windows language the first time it starts. Change it any time with the **VI | EN** switch in the sidebar.

## Install

There is no published release yet, so build the app from source.

**To run it you need**

- Windows 10 or 11 (x64)
- [Git for Windows](https://git-scm.com/download/win), with `git` on your `PATH`
- [GitHub CLI](https://cli.github.com/), signed in with `gh auth login`

**To build it you also need**

- [Rust](https://rustup.rs/) with the `stable-x86_64-pc-windows-msvc` toolchain
- Visual Studio Build Tools with the "Desktop development with C++" workload

```bat
git clone https://github.com/ThuanTran260/git-canvas.git
cd git-canvas
cargo run --release -p git-canvas-desktop
```

If the app says it lacks permission to read your emails, run:

```bat
gh auth refresh -h github.com -s read:user,user:email
```

## Usage

1. **Sync GitHub**: load the graph of your account.
2. **Target repo**: choose or create a separate repository, and set its author and remote.
3. **Paint graph**: drag to paint, right-click to erase, or use Auto-fill.
4. **Create commits**: check the list, then create the commits locally.
5. **Push to GitHub**: send them to GitHub.

<details>
<summary><b>Explore: mouse and keyboard</b></summary>

**Explore** needs you to be signed in with `gh`; the Public and PAT sources do not work there yet.

| Input | Action |
| --- | --- |
| Click a node | Open its branch |
| Mouse wheel | Zoom at the pointer |
| Drag the background | Move the map |
| `Ctrl` + click a file | View several files together |
| Drag a file's title out | Give it its own card (up to 3) |
| Arrow keys | Move between nodes |
| `Enter` | Open or close a node |
| `Space` | Add a file to the selection |
| `+` `-` `0` | Change the zoom level |
| `F` | Fit the open nodes |
| `Backspace` | Go back |
| `Esc` | Undo one step at a time |

Map data stays in memory, is never written to disk, and is cleared when you switch accounts.

</details>

## Security

- **No open ports.** The interface calls the core library directly in one process: no local server, no WebView, no Node.js.
- **No `unsafe` code in the app's own crates**, enforced with `#![forbid(unsafe_code)]`.
- **Guarded paths.** Relative, UNC and device paths, reserved Windows names, and system folders are refused as a target repository.
- **Careful Git.** `git` and `gh` run without a shell, pushes never use `--force`, and tokens are removed from error messages.
- **Tokens stay in memory.** A personal access token you enter is never written to disk.

## Where your data is stored

Settings (`.tool-config.json`), the history used for undo (`.tool-history.json`) and your language choice (`.tool-language`) are in:

- Portable, installed and other release builds: `%APPDATA%\com.thuantran.github-contribution-filler\`
- Debug builds: `%APPDATA%\com.thuantran.github-contribution-filler-dev\`

## Development

The workspace has three crates: `crates/core` (Git, GitHub and safety rules), `crates/desktop` (the `iced` interface) and `crates/xtask` (packaging).

```bat
cargo run -p git-canvas-desktop
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

[CI](.github/workflows/ci.yml) runs the tests and clippy, plus `cargo audit`.

### Packaging

Packaging needs [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`).

```bat
cargo xtask dist-win
```

This writes a Portable and a Setup `.exe` to `release/` and prints their SHA-256. `release/` is replaced only if packaging succeeds. If a file is reported as locked, close the app and run the command again. The `.exe` files are not signed, so Windows SmartScreen may warn about them.

`start-app.bat` opens the first build it finds: Portable, installed, then `target\release`. If there is none, it builds and runs from source. An existing `.exe` always wins, even when the source has changed.
