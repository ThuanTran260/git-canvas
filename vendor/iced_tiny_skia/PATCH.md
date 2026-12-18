# Local changes to `iced_tiny_skia` 0.14.1

Upstream: <https://github.com/iced-rs/iced> (MIT), crate `iced_tiny_skia` 0.14.1 from crates.io.
Used through `[patch.crates-io]` in the workspace `Cargo.toml`. Drop this copy once upstream
draws damaged regions at a cost that follows their size.

- `lib.rs`: each damaged region is drawn into a tile of its own size and copied into the window.
  Upstream rasterizes every large quad over the whole window and masks the rest away, so one
  20x20 px change cost as much as a full frame. Damage above 70 % of the window is one redraw.
- `engine.rs`: a clip mask is used only when something visible is clipped, and only the changed
  area of the mask is rewritten. Shadows are computed only where they can be seen. A gradient
  between equal colours is a flat fill.
- `raster.rs`: an opaque image drawn 1:1 on whole pixels is copied row by row.
- `text.rs`: glyphs are blended directly. `tiny_skia` 0.11 repeats the last row or column of an
  image that starts above or left of its target. Glyph positions are kept positive, because
  `cosmic-text` truncates them towards zero.

Checks, in `crates/desktop/src/app.rs`: `partial_redraw_matches_a_full_redraw` and the ignored
benchmark `frame_cost`.
