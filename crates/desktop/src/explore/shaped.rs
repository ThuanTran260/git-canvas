//! Shaped text that is kept between frames.
//!
//! A text is shaped once, at one size, and drawn at any other by scaling: the size on screen
//! follows the zoom without steps, and zooming shapes nothing.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use iced::advanced::graphics::core::Transformation;
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::Renderer as _;
use iced::{alignment, Color, Font, Pixels, Point, Rectangle, Renderer, Size};
use unicode_segmentation::UnicodeSegmentation;

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// Height of a line of text in font sizes.
pub const LINE_HEIGHT: f32 = 1.3;
/// The size every text is shaped at.
const SHAPED_PX: f32 = 16.0;
/// Texts kept, about 11.5 KB each, so 23 MB at most. A renderer holds on to a text only weakly
/// until the frame is over, so a frame that shows more than this keeps them all until the next
/// one begins: several tall cards on a 4K map can.
const KEPT: usize = 2000;
/// No node or label has room for more characters than this, so a longer text is not shaped whole.
const CUT_LIMIT: usize = 300;

/// The id of a text for [`ShapedText::draw`].
pub fn text_id(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Which part of a text that is too long is given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cut {
    End,
    /// For paths, whose end names the file.
    Start,
}

/// A map that forgets the entry unused for longest, one at a time.
struct Recent<K, V> {
    entries: HashMap<K, (V, u64)>,
    /// The keys by when they were last used.
    order: BTreeMap<u64, K>,
    clock: u64,
    /// What was used after this belongs to the frame being drawn, and stays.
    frame: u64,
    limit: usize,
}

impl<K: Clone + Eq + Hash, V: Clone> Recent<K, V> {
    fn new(limit: usize) -> Self {
        // Until the first frame begins, anything may leave.
        let frame = u64::MAX;
        Self { entries: HashMap::new(), order: BTreeMap::new(), clock: 0, frame, limit }
    }

    fn begin_frame(&mut self) {
        self.frame = self.clock;
        while self.entries.len() > self.limit {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            self.entries.remove(&oldest);
        }
    }

    fn get(&mut self, key: &K, make: impl FnOnce() -> V) -> V {
        self.clock += 1;
        if let Some((value, used)) = self.entries.get_mut(key) {
            if let Some(key) = self.order.remove(used) {
                self.order.insert(self.clock, key);
            }
            *used = self.clock;
            return value.clone();
        }
        if self.entries.len() >= self.limit {
            if let Some(oldest) = self.order.first_entry().filter(|old| *old.key() <= self.frame) {
                self.entries.remove(&oldest.remove());
            }
        }
        let value = make();
        self.order.insert(self.clock, key.clone());
        self.entries.insert(key.clone(), (value.clone(), self.clock));
        value
    }
}

/// What a text was cut to: its id, font, size, room and side.
type CutKey = (u64, Font, u32, u32, Cut);

/// The texts drawn lately, known by content and font.
pub struct ShapedText {
    texts: RefCell<Recent<(u64, Font), Arc<Paragraph>>>,
    cuts: RefCell<Recent<CutKey, Arc<str>>>,
}

impl Default for ShapedText {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapedText {
    pub fn new() -> Self {
        Self::with_limit(KEPT)
    }

    fn with_limit(limit: usize) -> Self {
        Self {
            texts: RefCell::new(Recent::new(limit)),
            cuts: RefCell::new(Recent::new(limit)),
        }
    }

    /// To be called before the first text of a frame: from here on nothing is forgotten until
    /// the next frame.
    pub fn begin_frame(&self) {
        self.texts.borrow_mut().begin_frame();
        self.cuts.borrow_mut().begin_frame();
    }

    /// Draws one line of `content` at `px` with its top-left at `at`, and returns its width.
    /// `id` is the [`text_id`] of the content.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        renderer: &mut Renderer,
        id: u64,
        content: &str,
        font: Font,
        px: f32,
        at: Point,
        color: Color,
        clip: Rectangle,
    ) -> f32 {
        if !(px.is_finite() && px > 0.0) {
            return 0.0;
        }
        let text = self.shaped(id, content, font);
        let scale = px / SHAPED_PX;
        renderer.with_transformation(Transformation::scale(scale), |renderer| {
            let at = Point::new(at.x / scale, at.y / scale);
            renderer.fill_paragraph(&text, at, color, clip * (1.0 / scale));
        });
        text.min_width() * scale
    }

    /// The width of one line of `content` at `px`.
    pub fn width(&self, id: u64, content: &str, font: Font, px: f32) -> f32 {
        self.shaped(id, content, font).min_width() * px / SHAPED_PX
    }

    /// `content`, or as much of it as fits in `room` at `px` with a "…" for the rest; empty when
    /// not even the "…" fits.
    pub fn fit(&self, content: &str, font: Font, px: f32, room: f32, cut: Cut) -> Arc<str> {
        let key = (text_id(content), font, px.to_bits(), room.to_bits(), cut);
        let fitted = || fit_text(content, font, px, room, cut).into();
        self.cuts.borrow_mut().get(&key, fitted)
    }

    fn shaped(&self, id: u64, content: &str, font: Font) -> Arc<Paragraph> {
        self.texts.borrow_mut().get(&(id, font), || Arc::new(shape(content, font)))
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.texts.borrow().entries.len()
    }
}

pub(super) fn shape(content: &str, font: Font) -> Paragraph {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(SHAPED_PX),
        line_height: text::LineHeight::Relative(LINE_HEIGHT),
        font,
        // Not `Left`: iced then keeps a right-to-left line at the far edge of the endless bounds.
        align_x: text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
}

/// Shapes the whole text once, reads from it about where to cut, and tries a few cuts there:
/// titles come into view many at a time. The trials are not kept. Cuts between what a reader
/// sees as characters, so an emoji or a letter with its marks is kept or dropped whole.
fn fit_text(content: &str, font: Font, px: f32, room: f32, cut: Cut) -> String {
    let characters: Vec<&str> = match cut {
        Cut::End => content.graphemes(true).take(CUT_LIMIT + 1).collect(),
        Cut::Start => {
            let mut last: Vec<&str> = content.graphemes(true).rev().take(CUT_LIMIT + 1).collect();
            last.reverse();
            last
        }
    };
    let count = characters.len();
    let width = |text: &str| shape(text, font).min_width() * px / SHAPED_PX;
    let part = |kept: usize| match cut {
        Cut::End => characters[..kept].concat(),
        Cut::Start => characters[count - kept..].concat(),
    };
    let whole = shape(&part(count), font);
    let scale = px / SHAPED_PX;
    if count <= CUT_LIMIT && whole.min_width() * scale <= room {
        return content.to_string();
    }
    let marked = |kept: usize| match cut {
        Cut::End => format!("{}…", part(kept).trim_end()),
        Cut::Start => format!("…{}", part(kept).trim_start()),
    };
    // Where each candidate ends in the whole text says about how many characters fit.
    let left = room - width("…");
    let wide = |kept: usize| {
        let at = |index| whole.grapheme_position(0, index).map_or(0.0, |point| point.x);
        match cut {
            Cut::End => at(kept) * scale,
            Cut::Start => (whole.min_width() - at(count - kept)) * scale,
        }
    };
    let (mut kept, mut high) = (0, count - 1);
    while kept < high {
        let middle = (kept + high).div_ceil(2);
        if wide(middle) <= left {
            kept = middle;
        } else {
            high = middle - 1;
        }
    }
    // Only a guess: positions do not grow in text that runs right to left, and letters may join.
    // From there, steps that double find a cut that fits and one that does not.
    let holds = |kept: usize| width(&marked(kept)) <= room;
    let (mut low, mut high) = (kept, kept + 1);
    let mut step = 1;
    if holds(kept) {
        while high < count && holds(high) {
            low = high;
            high += step;
            step *= 2;
        }
        high = high.min(count);
    } else {
        high = kept;
        loop {
            if high == 0 {
                return String::new();
            }
            low = high.saturating_sub(step);
            if holds(low) {
                break;
            }
            high = low;
            step *= 2;
        }
    }
    while high - low > 1 {
        let middle = (low + high) / 2;
        if holds(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    marked(low)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, MONO_FONT, UI_FONT};

    fn width(content: &str, font: Font, px: f32) -> f32 {
        shape(content, font).min_width() * px / SHAPED_PX
    }

    fn fit(content: &str, font: Font, px: f32, room: f32, cut: Cut) -> String {
        ShapedText::new().fit(content, font, px, room, cut).to_string()
    }

    #[test]
    fn the_entry_unused_for_longest_leaves_first_and_alone() {
        let mut recent = Recent::new(3);
        for key in [1, 2, 3, 1, 4] {
            recent.get(&key, || key * 10);
        }
        let mut kept: Vec<i32> = recent.entries.keys().copied().collect();
        kept.sort_unstable();
        assert_eq!(kept, [1, 3, 4]);
        assert_eq!(recent.order.len(), 3);
        assert_eq!(recent.get(&1, || panic!("still kept")), 10);
    }

    #[test]
    fn a_frame_keeps_every_text_it_shows_however_many() {
        let mut recent = Recent::new(3);
        recent.get(&0, || 0);
        recent.begin_frame();
        for key in 1..=6 {
            recent.get(&key, || key);
        }
        for key in 1..=6 {
            assert_eq!(recent.get(&key, || panic!("{key} was lost")), key);
        }
        assert_eq!(recent.entries.len(), 6);
        recent.begin_frame();
        assert_eq!((recent.entries.len(), recent.order.len()), (3, 3));
        assert_eq!(recent.get(&6, || panic!("the latest stays")), 6);
    }

    #[test]
    fn only_texts_that_are_drawn_are_kept() {
        let mut renderer = theme::test_renderer(13.0);
        let texts = ShapedText::new();
        let clip = Rectangle::with_size(Size::new(500.0, 100.0));
        for i in 0..100 {
            let title = format!("{i} Sửa lỗi giữ trạng thái đồng bộ khi đổi tài khoản {i}");
            let cut = texts.fit(&title, UI_FONT, 13.0, 90.0 + i as f32, Cut::End);
            assert!(cut.ends_with('…'));
            assert_eq!(texts.len(), i, "a trial was kept");
            texts.draw(&mut renderer, text_id(&cut), &cut, UI_FONT, 13.0, Point::ORIGIN, Color::WHITE, clip);
            assert_eq!(texts.len(), i + 1);
        }

    }

    #[test]
    fn a_text_is_shaped_once_for_every_size() {
        let mut renderer = theme::test_renderer(13.0);
        let texts = ShapedText::new();
        let content = "Sửa lỗi 修复 🚀";
        let id = text_id(content);
        let mut widths = Vec::new();
        for px in [6.0, 12.0, 12.3, 36.0] {
            let at = Point::new(10.0, 10.0);
            let clip = Rectangle::with_size(Size::new(500.0, 100.0));
            widths.push(texts.draw(&mut renderer, id, content, UI_FONT, px, at, Color::WHITE, clip) / px);
        }
        assert_eq!(texts.len(), 1);
        assert!(widths.iter().all(|width| (width - widths[0]).abs() < 1e-3), "{widths:?}");
        assert!(widths[0] > 3.0);
    }

    #[test]
    fn scaled_text_lands_where_text_of_that_size_does() {
        use iced::advanced::renderer::Headless as _;
        let content = "Khám phá 88%";
        let size = Size::new(220.0, 60.0);
        let at = Point::new(20.0, 15.0);
        let clip = Rectangle::new(Point::new(20.0, 15.0), Size::new(100.0, 40.0));
        let mut inked = Vec::new();
        for ours in [true, false] {
            let mut renderer = theme::test_renderer(13.0);
            let texts = ShapedText::new();
            let plain = Paragraph::with_text(text::Text {
                content,
                bounds: Size::INFINITE,
                size: Pixels(24.0),
                line_height: text::LineHeight::Relative(LINE_HEIGHT),
                font: UI_FONT,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            });
            iced::advanced::Renderer::reset(&mut renderer, Rectangle::with_size(size));
            if ours {
                let id = text_id(content);
                texts.draw(&mut renderer, id, content, UI_FONT, 24.0, at, Color::WHITE, clip);
            } else {
                renderer.fill_paragraph(&plain, at, Color::WHITE, clip);
            }
            let shot = theme::skia(&mut renderer).screenshot(Size::new(220, 60), 1.0, Color::BLACK);
            let lit: Vec<(usize, usize)> = shot
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(_, pixel)| pixel[0] > 128)
                .map(|(i, _)| (i % 220, i / 220))
                .collect();
            let x = lit.iter().map(|at| at.0);
            let y = lit.iter().map(|at| at.1);
            inked.push([x.clone().min(), x.max(), y.clone().min(), y.max()].map(|v| v.expect("ink")));
        }
        for (ours, plain) in inked[0].iter().zip(inked[1]) {
            assert!(ours.abs_diff(plain) <= 1, "{inked:?}");
        }
        // Clipped where it was asked to be, not where the scaled clip would be.
        assert!((115..120).contains(&inked[0][1]), "{inked:?}");
    }

    #[test]
    fn a_text_that_runs_right_to_left_starts_where_it_is_put() {
        theme::register_bundled_fonts_for_test();
        for content in ["שלום עולם", "#3 مرحبا ab", "א🚀"] {
            for font in [UI_FONT, MONO_FONT] {
                let shaped = shape(content, font);
                let inside = -0.5..=shaped.min_width() + 0.5;
                for run in shaped.buffer().layout_runs() {
                    for glyph in run.glyphs {
                        assert!(inside.contains(&glyph.x), "{content:?}: {} of {inside:?}", glyph.x);
                    }
                }
            }
        }
    }

    #[test]
    fn texts_are_cut_to_the_room_and_only_between_characters() {
        theme::register_bundled_fonts_for_test();
        let family = "👨‍👩‍👧";
        let samples = [
            "Sửa lỗi giữ trạng thái đồng bộ khi mất mạng".to_string(),
            "修复：同步状态显示不一致".to_string(),
            "שלום עולם זהו משפט ארוך מאוד".to_string(),
            family.repeat(20),
            "e\u{301}".repeat(60),
            "a".repeat(5000),
        ];
        for content in &samples {
            for cut in [Cut::End, Cut::Start] {
                let text = fit(content, UI_FONT, 13.0, 120.0, cut);
                assert!(width(&text, UI_FONT, 13.0) <= 120.0, "{text}");
                let kept = match cut {
                    Cut::End => text.strip_suffix('…').expect("cut at the end"),
                    Cut::Start => text.strip_prefix('…').expect("cut at the start"),
                };
                assert!(!kept.is_empty());
                let whole: Vec<&str> = content.graphemes(true).collect();
                let parts: Vec<&str> = kept.graphemes(true).collect();
                match cut {
                    Cut::End => assert!(whole.starts_with(&parts), "{text}"),
                    Cut::Start => assert!(whole.ends_with(&parts), "{text}"),
                }
            }
        }
        assert_eq!(fit("Thêm bản đồ 🚀", UI_FONT, 13.0, 1000.0, Cut::End), "Thêm bản đồ 🚀");
        assert_eq!(fit("abc", UI_FONT, 13.0, 1.0, Cut::End), "");
        assert_eq!(fit("", UI_FONT, 13.0, 0.0, Cut::End), "");
        let path = fit("crates/desktop/src/views/glass_gpu.rs", MONO_FONT, 12.0, 120.0, Cut::Start);
        assert!(path.starts_with('…') && path.ends_with("glass_gpu.rs"), "{path}");
    }

    #[test]
    fn a_text_too_long_to_shape_whole_is_always_marked_as_cut() {
        theme::register_bundled_fonts_for_test();
        let text = fit(&"a".repeat(CUT_LIMIT + 1), UI_FONT, 1.0, 10_000.0, Cut::End);
        assert_eq!(text.chars().count(), CUT_LIMIT + 1);
        assert!(text.ends_with('…'));
    }
}
