# English Interface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `VI | EN` switch for the whole interface, and a demo video of the English one.

**Architecture:** A process-wide language in `git_canvas_core::lang`, with macros that hold both texts
at the place of use. The desktop crate sets it from `.tool-language` or the Windows display language.

**Tech Stack:** Rust, iced 0.14, `sys-locale` 0.3 (already in `Cargo.lock`).

**Spec:** `docs/superpowers/specs/2026-12-24-english-ui-design.md`

## Global Constraints

- Vietnamese text does not change; existing tests pass without edits to their expected text.
- `#![forbid(unsafe_code)]` stays in every crate.
- Errors compared or parsed by code must work in both languages.

## Review Focus

- An unreadable or odd `.tool-language`: the Windows language is used, no error.
- Switching while an operation runs: nothing is interrupted; the next text is in the new language.
- Code that recognises an error by its text: works in English too.
- English labels in the narrowest window: not cut, not overlapping.
- Counts of one: "1 commit", not "1 commits".

### Task 1: Language module (`crates/core/src/lang.rs`)

- [ ] Tests: `t!`/`tf!` follow `with_lang`; a saved word is read back; junk gives `None`; `vi-VN` is Vietnamese, `en-US` and nothing are English; `count` handles 1.
- [ ] Implement `Lang { Vi, En }`, `current`, `set`, `with_lang`, `from_locale`, `load`, `save`, `count`, `t!`, `tf!`.

### Task 2: Translate

- [ ] Every Vietnamese literal outside tests goes through `t!` or `tf!`, in `core` and `desktop`.
- [ ] A source test fails on a Vietnamese literal outside the macros.

### Task 3: Switch and startup

- [ ] `main` sets the language before anything can show text.
- [ ] `VI | EN` in the sidebar sends `Message::SetLanguage(Lang)`; the choice is saved.
- [ ] Tests: the switch changes the visible text; every screen in English holds no Vietnamese letter; labels fit.

### Task 4: Review and media

- [ ] Workspace tests and clippy pass; a fresh reviewer checks the branch.
- [ ] Record the English interface, edit both videos, update screenshots and READMEs.
