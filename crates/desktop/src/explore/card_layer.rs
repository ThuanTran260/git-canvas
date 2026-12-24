//! All the cards, over everything else on the map.

use iced::{Point, Rectangle, Renderer, Vector};

use super::card_above::draw_above;
use super::card_view;
use super::card_zone::stacked;
use super::state::MapState;

/// The words on the cards that are seen in the map at `bounds`: only those of the filled card,
/// when there is one.
pub fn labels(state: &MapState, bounds: Rectangle) -> Vec<card_view::Label> {
    let filled = state.cards.filled();
    let shown = stacked(&state.cards, None).filter(|card| filled.is_none_or(|id| id == card.id));
    let mut all = Vec::new();
    for card in shown {
        let Some(body) = state.bodies.get(card.id) else { continue };
        let look = card_view::Look {
            camera: &state.camera,
            texts: &state.texts,
            origin: Vector::new(bounds.x, bounds.y),
            clip: bounds,
            hover: None,
            drag: &state.drag,
        };
        all.extend(card_view::labels(card, body, &look));
    }
    all
}

/// Draws the cards in the map at `bounds`: the filled one over the others, and what the pointer
/// drags over all. Nothing is drawn outside `clip`. `pointer` is in px from the map's corner.
pub fn draw(
    renderer: &mut Renderer,
    state: &MapState,
    bounds: Rectangle,
    clip: Rectangle,
    pointer: Option<Point>,
) {
    let origin = Vector::new(bounds.x, bounds.y);
    let under = pointer.and_then(|at| state.card_at(at));
    for card in stacked(&state.cards, state.drag.lifted()) {
        let Some(body) = state.bodies.get(card.id) else { continue };
        let zone = under.as_ref().filter(|(id, _)| *id == card.id).map(|(_, zone)| zone);
        let look = card_view::Look {
            camera: &state.camera,
            texts: &state.texts,
            origin,
            clip,
            hover: zone,
            drag: &state.drag,
        };
        card_view::draw(renderer, card, body, look);
    }
    draw_above(renderer, &state.drag, &state.texts, origin, clip);
}
