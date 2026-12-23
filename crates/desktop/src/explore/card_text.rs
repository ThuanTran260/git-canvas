//! A small cache of shaped text, which stands in until the map's shared cache takes over.

use std::cell::RefCell;
use std::collections::HashMap;

use iced::advanced::text::{self, Paragraph as _};
use iced::{alignment, Font, Pixels, Size};

/// Shaped texts kept before the older half is dropped.
const CACHE_HALF: usize = 1500;

pub type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

/// Text, font and size.
type Said = (Box<str>, Font, u32);

#[derive(Default)]
struct Halves {
    young: HashMap<Said, Paragraph>,
    old: HashMap<Said, Paragraph>,
}

/// Shaped paragraphs keyed by what they say, so that no file can show another's text.
#[derive(Default)]
pub struct TextCache(RefCell<Halves>);

impl std::fmt::Debug for TextCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TextCache({} texts)", self.len())
    }
}

impl TextCache {
    /// The paragraph that says `content`, shaped once.
    pub fn with<R>(
        &self,
        content: &str,
        font: Font,
        px: f32,
        draw: impl FnOnce(&Paragraph) -> R,
    ) -> R {
        let key = (Box::from(content), font, px.to_bits());
        let mut halves = self.0.borrow_mut();
        let Halves { young, old } = &mut *halves;
        if young.len() >= CACHE_HALF && !young.contains_key(&key) {
            *old = std::mem::take(young);
        }
        let paragraph = young.entry(key).or_insert_with_key(|key| {
            old.remove(key).unwrap_or_else(|| shape(content, font, px))
        });
        draw(paragraph)
    }

    /// How many texts are held.
    pub fn len(&self) -> usize {
        let halves = self.0.borrow();
        halves.young.len() + halves.old.len()
    }
}

fn shape(content: &str, font: Font, px: f32) -> Paragraph {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(px),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
}
