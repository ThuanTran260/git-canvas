<div align="center">

<img src="build/icon.png" alt="Contribution Filler logo" width="96">

# GitHub Contribution Filler

**A native Windows app to view your GitHub contribution graph, paint days on it, and create the matching commits in a separate repository.**

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D4)
![Rust](https://img.shields.io/badge/Rust-iced%200.14-B7410E)
![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-2EA043)

**English** · [Tiếng Việt](README.vi.md)

</div>

<p align="center">
  <a href="docs/videos/demo.mp4"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/en/hero.jpg"><source srcset="docs/images/en/hero.webp" type="image/webp"><img src="docs/images/en/hero.jpg" alt="Days are painted by hand on a contribution graph, then Auto-fill writes GIT across it" width="100%"></picture></a>
</p>

<p align="center"><a href="docs/videos/demo.mp4"><b>Watch the full video (52 s)</b></a></p>

## Features

<table>
<tr>
<td width="50%" valign="middle">

### Paint your graph

Sync the graph of your account, then drag across it to paint days, with a brush for how many commits each day gets. By default only empty days are painted.

</td>
<td width="50%">
  <a href="docs/images/en/paint.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/en/paint.jpg"><source srcset="docs/images/en/paint.webp" type="image/webp"><img src="docs/images/en/paint.jpg" alt="Dragging across the contribution graph paints five days, and the draft counts them" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Let Auto-fill draw

Choose a natural random pattern, pixel text or a continuous streak, and see it before it goes into your draft.

</td>
<td width="50%">
  <a href="docs/images/en/auto-fill.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/en/auto-fill.jpg"><source srcset="docs/images/en/auto-fill.webp" type="image/webp"><img src="docs/images/en/auto-fill.jpg" alt="GIT is typed into the Auto-fill dialog and appears on the contribution graph" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Check first, then commit

See the date, time and message of the planned commits before anything is written. Commits are created locally, in a repository you choose. Nothing reaches GitHub until you push, and you can undo the last batch as long as it has not been pushed.

</td>
<td width="50%">
  <a href="docs/images/en/commit.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/en/commit.jpg"><source srcset="docs/images/en/commit.webp" type="image/webp"><img src="docs/images/en/commit.jpg" alt="A list of 120 planned commits, then the button that creates them, and the painted days turn green" width="100%"></picture></a>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### Explore your repositories

Go from a repository to its days, commits, pull requests, comments and changed files on one zoomable map. Click a file to read its diff right there. The map is read-only.

</td>
<td width="50%">
  <a href="docs/images/en/explore.webp"><picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/images/en/explore.jpg"><source srcset="docs/images/en/explore.webp" type="image/webp"><img src="docs/images/en/explore.jpg" alt="A map opens from a repository to a commit and its files, and the diff of one file is read in place" width="100%"></picture></a>
</td>
</tr>
</table>

### English and Vietnamese

The app follows your Windows language the first time it starts. Change it any time with the **VI | EN** switch in the sidebar.

## Install

Download from the [releases page](https://github.com/ThuanTran260/git-canvas/releases):

- `GitHub-Contribution-Filler-Setup-X.Y.Z.exe` installs the app, and the installed app can update itself.
- `GitHub-Contribution-Filler-Portable-X.Y.Z.exe` runs without installing. It does not update itself.

The files have no Windows code-signing certificate, so SmartScreen may warn when you run one. If the page has no release yet, build from source.

**To run it you need**

- Windows 10 or 11 (x64)
- [Git for Windows](https://git-scm.com/download/win), with `git` on your `PATH`; pushing needs Git 2.41 or newer
- [GitHub CLI](https://cli.github.com/), signed in with `gh auth login`

### Build from source

**You also need**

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

## Updates

The app installed with the Setup exe looks for a new release each time it starts. When there is one, a card shows what is new. The card opens by itself at most once a day for each version. **Update** downloads it, installs it and opens the app again, with the days you painted still there. **Later** closes the card and keeps a button in the sidebar that opens it again.

For this, only the installed build contacts `api.github.com` and `github.com` (which serves the download from GitHub's file servers). The Portable and debug builds send no update requests; to update a Portable, download the new one from the [releases page](https://github.com/ThuanTran260/git-canvas/releases).

## Security

- **Signed updates.** A downloaded installer runs only if it is signed with this project's release key, for the version offered.
- **No open ports.** The interface calls the core library directly in one process: no local server, no WebView, no Node.js.
- **No `unsafe` code in the app's own crates**, enforced with `#![forbid(unsafe_code)]`.
- **Guarded paths.** Relative, UNC and device paths, reserved Windows names, and system folders are refused as a target repository.
- **Careful Git.** `git` and `gh` run without a shell, pushes never use `--force`, and tokens are removed from error messages.
- **Tokens stay in memory.** A personal access token you enter is never written to disk.
- **Locked releases.** For every release after 1.1.1, GitHub locks the files and the tag. Check a download with the [GitHub CLI](https://cli.github.com): `gh release verify-asset vX.Y.Z <file> --repo ThuanTran260/git-canvas`. Version 1.1.1 and older have no such record, so the command reports an error for them.
- **Private reports.** Found a vulnerability? See [SECURITY.md](SECURITY.md).

## Where your data is stored

Settings (`.tool-config.json`), the history used for undo (`.tool-history.json`), your language choice (`.tool-language`) and, once you have opened the licenses, `licenses.txt` are in:

- Portable, installed and other release builds: `%APPDATA%\com.thuantran.github-contribution-filler\`
- Debug builds: `%APPDATA%\com.thuantran.github-contribution-filler-dev\`

The days you painted and did not commit are kept in `.tool-update.json` in the same folder. The app writes it when its window loses the focus, a few seconds after you change the days, and when you close it, so they are there again after a shutdown too. The next start, of an installed, Portable or other build that uses the folder, paints them again. Days that become commits leave the file. The installed app also keeps there the version being installed and when the update card was last shown.

## Development

The workspace has three crates: `crates/core` (Git, GitHub and safety rules), `crates/desktop` (the `iced` interface) and `crates/xtask` (packaging).

```bat
cargo run -p git-canvas-desktop
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

[CI](.github/workflows/ci.yml) runs the tests and clippy, plus `cargo audit`. A tag `vX.Y.Z` runs [the release workflow](.github/workflows/release.yml), which signs and publishes after an approval: see [how to release](docs/releases/README.md) (in Vietnamese).

### Packaging

Packaging needs [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`).

```bat
cargo xtask dist-win
```

This writes a Portable and a Setup `.exe` to `release/` and prints their SHA-256. `release/` is replaced only if packaging succeeds. If a file is reported as locked, close the app and run the command again. The `.exe` files have no Windows code-signing certificate, so Windows SmartScreen may warn about them.

`start-app.bat` opens the first build it finds: Portable, installed, then `target\release`. If there is none, it builds and runs from source. An existing `.exe` always wins, even when the source has changed.

## License

[MIT](LICENSE). You may use, change, share and sell the project, also commercially, as long as the copyright notice and the license text stay with it. Parts by other authors keep their own licenses: `vendor/`, the fonts in `crates/desktop/assets/fonts/`, the skills in `.agents/`, and the libraries compiled into the app. The texts for what is in the app are in the app itself (Guide → Licenses), in the install folder and in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
