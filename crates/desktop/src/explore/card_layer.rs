//! All the cards, over everything else on the map.

use iced::{Point, Rectangle, Renderer, Vector};

use super::card_above::draw_above;
use super::card_view;
use super::card_zone::stacked;
use super::state::MapState;

/// Draws the cards in the map at `bounds`: the filled one over the others, and what the pointer
/// drags over all. `pointer` is in px from the map's corner.
pub fn draw(renderer: &mut Renderer, state: &MapState, bounds: Rectangle, pointer: Option<Point>) {
    let origin = Vector::new(bounds.x, bounds.y);
    let under = pointer.and_then(|at| state.card_at(at));
    for card in stacked(&state.cards, state.drag.lifted()) {
        let Some(body) = state.bodies.get(card.id) else { continue };
        let zone = under.as_ref().filter(|(id, _)| *id == card.id).map(|(_, zone)| zone);
        let look = card_view::Look {
            camera: &state.camera,
            texts: &state.texts,
            origin,
            clip: bounds,
            hover: zone,
            drag: &state.drag,
        };
        card_view::draw(renderer, card, body, look);
    }
    draw_above(renderer, &state.drag, &state.texts, origin, bounds);
}
