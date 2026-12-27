# Repository Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the five gaps that the security check of 2026-12-26 found on GitHub, without making merging or releasing fragile.

**Architecture:** Four of the five are settings of the repository, changed with `gh api` and read back. One pull request holds the files they need: `SECURITY.md`, `.github/dependabot.yml` and the guide for the owner. The new merge rule goes live just before that pull request opens, so the pull request itself proves the rule.

**Tech Stack:** GitHub REST API through `gh` 2.102.0, Dependabot, CodeQL default setup, cargo-audit 0.23.0.

**Spec:** the owner's five points of 2026-12-26: (1) merge only with green CI, (2) immutable releases, (3) `SECURITY.md` and private reports, (4) Dependabot opens pull requests, (5) CodeQL.

## Global Constraints

- Repository `ThuanTran260/git-canvas`. Everything reaches `main` through a pull request; the ruleset `Protect main` (id `30532149`) keeps an empty bypass list.
- No change to `crates/`, `packaging/`, `.cargo/`, `Cargo.lock` or `release.yml`: the app stays 1.1.1 and no release follows from this plan.
- No email address, real name or other personal detail in any file. Reports go through GitHub.
- No auto-merge, and no workflow that gives a write token to a Dependabot pull request.
- Required checks, spelled exactly, from the app `15368` (GitHub Actions): `Desktop tests`, `Clippy, core and xtask tests`, `cargo audit`.
- Every setting: read it, change it, read it back until two answers in a row agree (GitHub once answered with the old state right after a change).
- English for files, commits and the pull request; `docs/releases/README.md` stays Vietnamese. No attribution line.

## Review Focus

1. A required check that never reports blocks `main` for good, and nobody can bypass it. `Build` and `Rehearse signing` run only for some pull requests, CodeQL not for forks. Only the three checks above are required. (Tasks 2, 3)
2. A new RustSec advisory without a fix turns `cargo audit` red on every pull request. The way out is written down and was tried: an entry in `.cargo/audit.toml`. (Task 2)
3. A crate update turns the license test red. Tried: `tokio` and `uuid` need one command; `chrono` also needs a table in `crates/xtask/src/licenses.rs` checked by hand, as do over 30 other crates. So Dependabot opens crate pull requests for security fixes only. (Task 2)
4. A private report arrives and nobody reads it, because GitHub mails only people who watch the repository. (Task 5, the owner)
5. An immutable release goes out with a mistake: its files and tag cannot be repaired, only a higher version helps. (Task 2)

## Order

Task 1 needs no file. Task 2 prepares the branch. Task 3 turns the rule on, then opens the pull request. Task 4 merges and starts Dependabot. Task 5 closes. The coordinator does all of it; one fresh worker reviews the branch in Task 2.

---

### Task 1: Settings that need no file

**Interfaces:**
- Produces: the address `https://github.com/ThuanTran260/git-canvas/security/advisories/new`, which `SECURITY.md` names.

- [ ] **Step 1: Private vulnerability reporting**

```bash
R=repos/ThuanTran260/git-canvas
gh api -X PUT $R/private-vulnerability-reporting
gh api $R/private-vulnerability-reporting        # expected: {"enabled":true}
```

- [ ] **Step 2: Immutable releases**

```bash
gh api -X PUT $R/immutable-releases
gh api $R/immutable-releases --jq .enabled       # expected: true
gh api $R/releases --jq '.[]|"\(.tag_name) \(.immutable)"'   # expected: v1.1.1 false, v1.1.0 false
```

Only later releases are locked. `release.yml` needs no change: `gh release create` with files makes a draft, uploads, then publishes, which is the order GitHub asks for.

- [ ] **Step 3: CodeQL default setup**

No `languages`: the API refuses the name `rust` (found on 2026-12-27), and without the list GitHub scans every language it detects: `actions`, `rust`, and `javascript-typescript` for four files in `.agents/` that are not part of the app. Threat model `remote`, because `remote_and_local` supports only Java/Kotlin and C#.

```bash
echo '{"state":"configured","query_suite":"default","threat_model":"remote"}' |
  gh api -X PATCH $R/code-scanning/default-setup --input -
```

Expected: a `run_id`. Wait for that run (`gh run watch <run_id> --exit-status`, in the background, limit 30 minutes), then:

```bash
gh api $R/code-scanning/default-setup --jq '{state,languages}'      # expected: configured, with actions and rust
gh api $R/code-scanning/analyses --jq '.[]|{category,results_count,error,warning}'   # expected: one per language, no error
gh api "$R/code-scanning/alerts?state=open" --jq '.[]|"\(.rule.security_severity_level) \(.rule.id) \(.most_recent_instance.location.path):\(.most_recent_instance.location.start_line)"'
```

- [ ] **Step 4: Judge every alert.** Read the code at each one. A real one: report it to the owner and stop, it gets its own fix and release. A wrong one: list it for the owner with the reason; dismiss it only with the owner's word.

- [ ] **Step 5: Write down what CodeQL did not see.** It runs on Linux, so blocks under `#[cfg(windows)]` are left out (12 places in `git.rs`, 27 in `update.rs`). Take the number of analysed files from the log of the run and report both.

### Task 2: The files, on branch `chore/repository-hardening`

**Files:**
- Create: `.github/dependabot.yml`, `SECURITY.md`
- Modify: `README.md` and `README.vi.md` (part Security / Bảo mật), `docs/releases/README.md` (A.5, B.7, B.8, D, new part F), `.github/workflows/ci.yml` (one comment)
- Add: this plan

- [ ] **Step 1: `.github/dependabot.yml`** (valid against `json.schemastore.org/dependabot-2.0.json`, which is not enough: it does not know what each ecosystem allows. GitHub refused the first version because `cargo` takes only `lockfile-only` and `auto` as `versioning-strategy`; the default already changes `Cargo.toml` only when it must. The proof is a run of Dependabot, Task 4, Step 3)

```yaml
# What to do with these pull requests: docs/releases/README.md, part F.
version: 2
updates:
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    # A new version waits a week: a hijacked one is usually found within days.
    cooldown:
      default-days: 7
    groups:
      actions:
        patterns: ["*"]

  # Security fixes only (limit 0 turns the routine updates off): most updates need a person, who
  # writes the license list again and, for some crates, checks a table in crates/xtask by hand.
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    open-pull-requests-limit: 0
```

- [ ] **Step 2: `SECURITY.md`**

```markdown
# Security Policy

## Supported versions

Only the [latest release](https://github.com/ThuanTran260/git-canvas/releases/latest) gets security fixes. The installed app offers it by itself. A Portable has to be downloaded again.

## Reporting a vulnerability

Please do not open a public issue. Use **[Report a vulnerability](https://github.com/ThuanTran260/git-canvas/security/advisories/new)**: only you and the maintainer can read it. Bạn có thể viết bằng tiếng Việt.

It helps to know the version of the app and of Windows, the steps, and what an attacker gains. Never send a real token, password or key.

## What to expect

The project has one maintainer.

- You get a first answer within 7 days.
- A confirmed vulnerability is fixed within 90 days, or you hear why it takes longer.
- After the fix it is disclosed in a public advisory, with your name if you like. Please keep it private until then, or until 90 days after your report.

## Scope

In scope: anything that a folder from somebody else, an answer from the network or an update can make the app do against the will of the person using it; the published files; the workflows of this repository.

Out of scope: the missing Windows code-signing certificate, attacks that already control the Windows account, and vulnerabilities in Git or the GitHub CLI themselves.
```

- [ ] **Step 3: One comment above `jobs:` in `ci.yml`**

```yaml
# The ruleset of main requires `Desktop tests`, `Clippy, core and xtask tests` and `cargo audit` by
# these names. Rename one here and there together, or no pull request can be merged.
```

- [ ] **Step 4: Both READMEs, part Security**, two bullets, the same in Vietnamese in `README.vi.md`

```markdown
- **Locked releases.** For every release after 1.1.1, GitHub locks the files and the tag. Check a download with the [GitHub CLI](https://cli.github.com): `gh release verify-asset vX.Y.Z <file> --repo ThuanTran260/git-canvas`.
- **Private reports.** Found a vulnerability? See [SECURITY.md](SECURITY.md).
```

- [ ] **Step 5: `docs/releases/README.md`**, in Vietnamese:
  - A.5, paragraph `Protect main`: add **Require status checks to pass** with the three names; never add `Build` or `Rehearse signing`, which do not run for every pull request.
  - B.7, bullet **Đã có**: the tag of a release after 1.1.1 cannot be moved; the `git push --force` repair is only for `v1.1.0` and `v1.1.1`.
  - B.8: the release page must also show **Immutable**.
  - D: files and tag of a published release cannot be changed; deleting the release does not free its version number. Title, notes and the pre-release and latest marks stay editable, so the way out in D still works.
  - New part **F. Giữa hai lần phát hành**, one short paragraph each:
    - *PR `actions` của Dependabot*: read the change, merge when green.
    - *PR vá lỗi crate*: `gh pr checkout <số>`, `cargo xtask licenses`, commit, push. If the command names the table `PARTS`, look at the sources of that crate first, then change its version there.
    - *`cargo audit` đỏ*: update the crate it names. Without a fixed version: judge the risk, then in the same pull request add the ID with reason and date to `[advisories] ignore` in `.cargo/audit.toml`.
    - *Cảnh báo CodeQL*: real ones are fixed, wrong ones dismissed with a reason.
    - *Kẹt không merge được*: **Settings → Rules → Protect main → Disabled**, merge, then **Active** again at once.

- [ ] **Step 6: Check**

Run: `cargo test -p git-canvas-core --locked --test release_files`. Expected: all pass (the test reads `release.yml`, which must be unchanged).
Run: `git diff --stat main -- crates packaging .cargo Cargo.lock .github/workflows/release.yml`. Expected: empty.
Open every link of the new text without signing in. Expected: 200; the advisory form redirects to the sign-in page.
Run: `gh release verify-asset --help`. Expected: it lists `--repo`.

- [ ] **Step 7: Commit**

```bash
git add .github/dependabot.yml .github/workflows/ci.yml SECURITY.md README.md README.vi.md docs/releases/README.md docs/superpowers/plans/2026-12-26-repository-hardening.md
git commit -m "chore: add a security policy, Dependabot and the rules for merging"
```

- [ ] **Step 8: Review by a fresh worker** (Orca, `--model claude-opus-5-6 --effort high`, read-only): the diff against this plan, above all Review Focus 1 to 5. Fix what it finds and commit.

### Task 3: Merge only with green CI

**Interfaces:**
- Consumes: the commit of Task 2, not pushed yet.

- [ ] **Step 1: Save the ruleset**: `gh api $R/rulesets/30532149` into the scratchpad. It is the way back.

- [ ] **Step 2: Add the rule.** `PUT` replaces the list, so the three rules of today are sent again.

```bash
echo '{"name":"Protect main","target":"branch","enforcement":"active","bypass_actors":[],
"conditions":{"ref_name":{"include":["~DEFAULT_BRANCH"],"exclude":[]}},
"rules":[{"type":"deletion"},{"type":"non_fast_forward"},
{"type":"pull_request","parameters":{"required_approving_review_count":0,"dismiss_stale_reviews_on_push":false,"require_code_owner_review":false,"require_last_push_approval":false,"required_review_thread_resolution":false}},
{"type":"required_status_checks","parameters":{"strict_required_status_checks_policy":false,"required_status_checks":[
{"context":"Desktop tests","integration_id":15368},
{"context":"Clippy, core and xtask tests","integration_id":15368},
{"context":"cargo audit","integration_id":15368}]}}]}' | gh api -X PUT $R/rulesets/30532149 --input -
gh api $R/rules/branches/main --jq '[.[].type]'
```

Expected: `deletion`, `non_fast_forward`, `pull_request`, `required_status_checks`.

`strict` stays off: with it, every merge would make the other open pull requests run again, and a tag runs all tests once more anyway.

- [ ] **Step 3: Push the branch and open the pull request.**

- [ ] **Step 4: Prove the rule on it.** `gh pr view <n> --json mergeStateStatus`.
Expected while the checks run: `BLOCKED` (pull request #15 showed `UNSTABLE` at that point, which can be merged). Expected once the three are green: `CLEAN`. If it stays `BLOCKED` with everything green, a name is wrong: compare with `gh api $R/commits/<sha>/check-runs --jq '.check_runs[].name'`.

### Task 4: Merge, then start Dependabot

- [ ] **Step 1: Merge** with `gh pr merge <n> --merge --match-head-commit <sha>`, delete the branch, wait for CI and CodeQL on `main`. Expected: green.

- [ ] **Step 2: Security pull requests on**, after the merge, so that the first one already follows `dependabot.yml`.

```bash
gh api -X PUT $R/automated-security-fixes
gh api $R/automated-security-fixes               # expected: {"enabled":true,"paused":false}
```

- [ ] **Step 3: Dependabot has read the file.** `gh api "$R/actions/runs?event=dynamic&per_page=10" --jq '.workflow_runs[]|{name,conclusion}'`. Expected: a run for `github_actions` with `success`. No pull request is the likely result: all four actions are at their newest version of today.

### Task 5: Close

- [ ] **Step 1: The owner**, by hand: **Watch → Custom → Security alerts** on the repository page, email switched on under **Settings → Notifications**, and two-factor authentication at https://github.com/settings/security.
- [ ] **Step 2: Record** the new settings in the project memory, delete the scratch copies, and report with what was not tried: a real private report, the first immutable release, a Dependabot crate pull request.

## Way Back

| Change | Undo |
|---|---|
| Required checks | `PUT` the ruleset saved in Task 3, Step 1 |
| Immutable releases | `gh api -X DELETE $R/immutable-releases`; releases published meanwhile stay locked |
| Private reports | `gh api -X DELETE $R/private-vulnerability-reporting` |
| CodeQL | `PATCH` with `{"state":"not-configured"}` |
| Dependabot | `gh api -X DELETE $R/automated-security-fixes`, remove `.github/dependabot.yml` |

## Left Out on Purpose

- **CodeQL as a required check:** first see how often it is wrong on this code.
- **Routine crate updates by Dependabot:** see Review Focus 3. They stay a step of preparing a release.
- **A bot that writes the license list into Dependabot's pull requests:** it would run code of the new dependencies with a token that can write.
- **CodeQL with a workflow of its own for the Windows target:** worth a try only if Task 1, Step 5 shows that much is missing.
- **Replacing `chrono`:** unmaintained, but without a known vulnerability; a change to the app, so a plan of its own.
