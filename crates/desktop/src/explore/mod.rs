//! "Khám phá": a zoomable map of the owner's repositories.

// Nothing is wired into the app yet; Task 11 removes this.
#![allow(dead_code)]

pub mod backdrop;
pub mod camera;
pub mod card_body;
pub mod card_above;
pub mod card_input;
pub mod card_layer;
pub mod card_source;

pub mod card_view;
pub mod card_zone;
pub mod cards;
pub mod chrome;
pub mod diff_text;
pub mod frame;
pub mod key;
pub mod layout;
pub mod load;
pub mod map;
pub mod minimap;
#[cfg(any(test, feature = "explore-bench"))]
pub mod sample;
pub mod scene;
pub mod shaped;
pub mod side;
pub mod state;
pub mod tree;

#[cfg(test)]
mod seam_tests;
