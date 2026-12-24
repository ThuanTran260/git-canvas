# English interface: design

Approved by the owner on 2026-12-24.

## Intent

The app is shown to an international audience, so its interface needs English. The video of the
English interface is the main one, in `README.md`.

## Decisions

- One app with a `VI | EN` switch in the sidebar. It applies at once and is remembered.
- First start: Vietnamese when the Windows display language is Vietnamese, else English.
- Everything the app says is translated: views, guide, toasts and errors of both crates.
- Not translated: repository names, commit messages, raw output of `git` and `gh`, `xtask`.
- The Vietnamese text stays as it is.
- Videos: English interface with English captions for `README.md`; the existing recording with
  Vietnamese captions for `README.vi.md`. Screenshots follow the language of each README.

## Approaches

1. **One app, both texts side by side in the code (chosen).** A missing translation does not compile.
2. Two builds: the same translation work, and twice the building, testing and releasing.
3. Translating only the screens in the video: errors would still be Vietnamese.

## How

- `git_canvas_core::lang`: `Lang`, `current()`, `set()`, `with_lang()` for tests, and the macros
  `t!("vi", "en")` (a `&'static str`) and `tf!("vi {x}", "en {x}", args)` (a `String`).
- The choice is one word in `.tool-language`, next to the settings, read before the first window. It
  is not a field of `ToolConfig`: startup errors need it before the settings are loaded.
- A text already on screen as a stored message (a toast, an error of a finished operation) keeps the
  language it was made in until it is replaced.

## Anti-goals

No mixed screens, no cut or overflowing English labels, no change of behaviour.
