# In-app updates for the installed build: design

Approved by the owner on 2026-12-24.

## Intent

People who installed the app with the Setup exe learn about a new version inside the app and get it
with one click. The owner no longer sends files around.

## Goals

- The installed app finds a new release, shows it, and on "Cập nhật" / "Update" downloads it,
  installs it and opens again.
- Nothing the user has is lost: settings, history, and the days painted but not committed.
- A failed update leaves the old version working and says what happened.
- A release is one pushed tag and one approval.

## Non-goals

Updating the Portable build, silent updates without a click, beta channels, delta downloads, going
back to an older version, a Windows code-signing certificate.

## Anti-goals

Never run a file the owner did not sign. Never close the app during a repository operation.

## Constraints found in the project

- The repository is public (checked 2026-12-24), so releases can be read without a login. It has no
  release yet, and no copy of 1.0.0 can update itself: the first version with this feature is
  installed by hand.
- `packaging/installer.nsi` aborts while the app holds its mutex, and a silent run never reaches the
  "Launch" checkbox of the last page.
- `App::draft_counts` lives in memory only: closing the app loses painted days.
- The shared HTTP client ends every request after 15 seconds, too short for a slow download.
- Every text needs Vietnamese and English (`t!` / `tf!`). The workspace forbids `unsafe`.
- `makensis` was not found in the published software list of the Windows Server 2025 runner image.

## Approaches

1. **Own updater on GitHub Releases, reusing the NSIS installer (chosen).** Small, fits the native
   app, and keeps the present installer and its registry keys.
2. Velopack or another update framework: brings delta updates, but replaces the installer and moves
   the install folder of existing users.
3. Only a notice that opens the download page: least work, but the user installs by hand, which is
   not what was asked.

## What the user sees

Reference: the mockup shown on 2026-12-24.

1. **Found.** A card at the top right: the new version, the current one, up to five lines of notes,
   "Để sau" / "Later" and "Cập nhật" / "Update". It stays until answered.
2. **Later.** The card closes. A "Có bản mới 1.1.0" button stays at the bottom of the sidebar (a dot
   with a tooltip on the narrow rail) and opens the card again.
3. **Downloading.** Progress, "Hủy" / "Cancel" and "Ẩn" / "Hide". The app stays usable: a hidden
   card leaves the percentage in the sidebar button, which brings the card back.
4. **Installing.** With the card in view the app closes, the installer runs without windows, and the
   app opens again. With the card hidden, or covered by the autofill window, the app does not close
   by itself: the card waits with "Cài và mở lại" / "Install and restart". A minimised window counts
   as in view: a download that ends then installs at once, as "Update" announced.
5. **Done.** A success toast names the new version. Painted days are back.
6. **Busy.** While `is_repo_busy()` is true or the folder window is open, "Update" is disabled with
   the reason. A download that ends while either holds leaves the card waiting with "Install and
   restart", disabled with the reason until that is over.
7. **Failed.** The reason, "Thử lại" / "Try again", and a link to the release page.

## Rules

- **Who checks:** only a release build whose folder equals `InstallDir` in
  `HKCU\Software\GitHubContributionFiller`. Portable and debug builds send no request.
- **When:** once per start, after the first screen is ready. A failed check is silent. The card opens
  by itself at most once a day for each version; the sidebar button shows whenever a version is known.
- **What counts:** `GET /repos/ThuanTran260/git-canvas/releases/latest`, which skips drafts and
  prereleases. The tag must be `vX.Y.Z` and higher than the running version.
- **Notes** are not signed: shown as plain text, never as links or markup. The release body has an
  `## English` and a `## Tiếng Việt` part; the app shows the part of its language.
- **Download:** HTTPS only, its own time limits (a stalled transfer fails, a slow one does not), at
  most 64 MB, kept in memory until verified.
- **Verification:** a minisign Ed25519 signature checked with public keys built into the app (a list,
  so a key can be replaced over two releases). The signed trusted comment must equal
  `git-canvas setup X.Y.Z` for the version offered. This stops an old or different signed file from
  being passed off as the new one. Only then is the file written to disk and started.

## Parts

- **`git_canvas_core::update`:** version comparison, reading the release, download with progress,
  verification. No UI, testable with a local server and a test key.
- **Desktop:** update state and messages, the card, the sidebar button, detection of the installed
  build, the hand-over at exit and the check at the next start.
- **Hand-over file `.tool-update.json`** in the storage folder: version being installed, painted days
  with their year and the switch "Empty days only", day the card was last shown and for which
  version. Written atomically before the installer starts; if that write fails, the update stops. At
  the next start the painted days are restored through the same limits as painting, and removed from
  the file once the window is on screen, so a version that never gets that far loses nothing. A
  running version equal to the one being installed means success, a lower one means the installation
  failed. A file held by another program is tried again for well under a second; one that cannot be
  understood is ignored. Neither stops the app from starting.
- **Installer, `/S /NCRC /UPDATE`:** waits up to 30 seconds for the mutex, writes the new exe beside
  the old one, flushes it to the disk, and puts it in place with one replacing move, tried again for
  about 10 seconds. A whole exe is at the path all the time: the old one until the move, the new one
  after it. It then starts the app in either case. If the app still holds the mutex after 30 seconds,
  it changes and starts nothing: the app is already open. A second installer started meanwhile does
  nothing. `/NCRC` leaves out NSIS's own checksum, which would show a window; the signature has
  covered every byte. Without `/UPDATE` it behaves as today.
- **`xtask dist-win`:** unchanged local output. The release job copies the files to names without
  spaces, `GitHub-Contribution-Filler-Setup-X.Y.Z.exe` and `...-Portable-X.Y.Z.exe`, so the names the
  app looks for do not depend on how GitHub rewrites them.

## Release

`.github/workflows/release.yml`, on a pushed tag `v*`:

1. **Build**, with no secrets: the tag equals the version of the desktop crate, the commit is on
   `main`, tests and clippy pass, then `dist-win` with NSIS installed at a pinned version and hash.
2. **Sign and publish**, in the GitHub environment `release`, which needs the owner's approval: signs
   the Setup exe, verifies it with the public key in the source and with the keys of the latest
   public release, then publishes the release with all files in one command: `gh` keeps it a draft
   until every file is uploaded. Only this job can read the key and write releases.

A pull request that changes the packaging runs the build and signs with a throwaway key, so a mistake
in this workflow shows before a real tag.

Notes come from `docs/releases/X.Y.Z.md`; a missing file or language part fails the build job.

## What the owner does once

- Create the key pair with a password, and store the key and password as secrets of the `release`
  environment. Keep an offline copy: without the key, installed apps accept no more updates.
- Set themself as required reviewer of that environment, and allow only `v*` tags in it.

## Rehearsal

A cargo feature that is never in a release lets the whole update run against a local server and a
test key, with its own storage folder, mutex and registry key. Testing never touches the owner's data.

## Tests

- Core: versions; missing, damaged, wrong-key and wrong-version signatures; too large, cut off and
  stalled downloads.
- Desktop: every card state in both languages without cut labels; busy at the click and at the end of
  the download; painted days surviving; Portable and debug builds sending nothing.
- By hand on Windows, with a test key: a real update from one installed version to the next, a locked
  exe, a custom install folder, and no network.

## Known limits

- The exe has no Windows certificate: SmartScreen can warn at the first manual installation, and Smart
  App Control may block the installer. A blocked start shows the "Failed" card with the release page.
- GitHub limits requests without a login per IP address; a refused check waits for the next start.
