//! What the map draws over all the cards.

use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::{renderer, Renderer as _};
use iced::{alignment, Border, Pixels, Rectangle, Renderer, Shadow, Size, Vector};

use super::card_body::Paragraph;
use super::card_input::CardDrag;
use crate::theme::{explore, role, MONO_FONT};

const TEXT_PX: f32 = 12.0;
/// Where the ghost stands from the pointer, and its room around the name.
const OFFSET: Vector = Vector { x: 10.0, y: 8.0 };
const PADDING: Vector = Vector { x: 12.0, y: 7.0 };

/// Draws the ghost of a dragged section: the file name, beside the pointer, in screen px at any
/// zoom. To be called once, after the last card. `origin` is the map's top-left in the window
/// and nothing is drawn outside `clip`.
pub fn draw_above(renderer: &mut Renderer, drag: &CardDrag, origin: Vector, clip: Rectangle) {
    let Some((name, pointer)) = drag.ghost() else { return };
    let text = |content| text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(TEXT_PX),
        line_height: text::LineHeight::default(),
        font: MONO_FONT,
        align_x: text::Alignment::Left,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    };
    let wide = Paragraph::with_text(text(name)).min_width();
    let size = Size::new(wide + 2.0 * PADDING.x, TEXT_PX * 1.3 + 2.0 * PADDING.y);
    let bounds = Rectangle::new(pointer + origin + OFFSET, size);
    renderer.with_layer(clip, |renderer| {
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border { color: explore::DROP_OUTLINE, width: 1.0, radius: 9.0.into() },
                shadow: Shadow {
                    color: explore::GHOST_SHADOW,
                    offset: Vector::new(0.0, 14.0),
                    blur_radius: 34.0,
                },
                snap: false,
            },
            explore::GHOST,
        );
        let owned = text::Text {
            content: name.to_string(),
            // Not infinite: the renderer would wrap at every character.
            bounds: Size::new(wide + PADDING.x, TEXT_PX * 2.0),
            size: Pixels(TEXT_PX),
            line_height: text::LineHeight::default(),
            font: MONO_FONT,
            align_x: text::Alignment::Left,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        };
        renderer.fill_text(owned, bounds.position() + PADDING, role::LABEL, clip);
    });
}
