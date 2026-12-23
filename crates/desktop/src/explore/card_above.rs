//! What the map draws over all the cards.

use iced::advanced::{renderer, Renderer as _};
use iced::{Border, Rectangle, Renderer, Shadow, Size, Vector};

use super::card_input::CardDrag;
use super::shaped::{text_id, ShapedText, LINE_HEIGHT};
use crate::theme::{explore, role, MONO_FONT};

const TEXT_PX: f32 = 12.0;
/// Where the ghost stands from the pointer, and its room around the name.
const OFFSET: Vector = Vector { x: 10.0, y: 8.0 };
const PADDING: Vector = Vector { x: 12.0, y: 7.0 };

/// Draws the ghost of a dragged section: the file name, beside the pointer, in screen px at any
/// zoom. To be called once, after the last card. `origin` is the map's top-left in the window
/// and nothing is drawn outside `clip`.
pub fn draw_above(
    renderer: &mut Renderer,
    drag: &CardDrag,
    texts: &ShapedText,
    origin: Vector,
    clip: Rectangle,
) {
    let Some((name, pointer)) = drag.ghost() else { return };
    let id = text_id(name);
    let wide = texts.width(id, name, MONO_FONT, TEXT_PX);
    let size = Size::new(wide + 2.0 * PADDING.x, TEXT_PX * LINE_HEIGHT + 2.0 * PADDING.y);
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
        let at = bounds.position() + PADDING;
        texts.draw(renderer, id, name, MONO_FONT, TEXT_PX, at, role::LABEL, clip);
    });
}
