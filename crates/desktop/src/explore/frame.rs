//! Sizes of a card frame, and filling the view.
//!
//! All lengths are world px. The size a frame heads for is worked out from its settings each time
//! it is asked for; only what is shown is carried by springs.

use iced::{Point, Rectangle, Size};

use crate::motion::Spring;

/// Smallest size a frame can be dragged to.
pub const MIN_SIZE: Size = Size { width: 320.0, height: 150.0 };
/// Largest size a frame can be dragged to.
pub const MAX_SIZE: Size = Size { width: 1600.0, height: 1200.0 };
/// Space left between a filled frame and each edge of the view.
const FILL_INSET: f32 = 10.0;
/// Spring stiffness of card positions and sizes.
const STIFFNESS: f32 = 130.0;

/// The width of a frame nobody has resized: wider for two columns and for text above 12 px.
fn auto_width(shared: bool, two: bool, text_px: f32) -> f32 {
    let base: f32 = match (two, shared) {
        (true, _) => 600.0,
        (false, true) => 410.0,
        (false, false) => 360.0,
    };
    // `0.85 * text / 12 + 0.15`, written so that 12 px gives exactly 1.
    (base * (1.0 + 0.85 * (text_px - 12.0) / 12.0).max(1.0)).min(860.0)
}

/// How tall a frame nobody has resized grows with its content.
fn auto_height_cap(shared: bool) -> f32 {
    if shared {
        400.0
    } else {
        290.0
    }
}

/// The parts of a size set by hand; a part left `None` is automatic.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HandSize {
    pub width: Option<f32>,
    pub height: Option<f32>,
}

impl HandSize {
    /// These parts, and `other`'s where these are automatic.
    pub fn or(self, other: Self) -> Self {
        Self { width: self.width.or(other.width), height: self.height.or(other.height) }
    }
}

/// Where a card stands and how large it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    x: Spring,
    y: Spring,
    width: Spring,
    height: Spring,
    hand: HandSize,
    /// Height the whole card wants; `None` until it is first reported.
    content: Option<f32>,
    /// Size of the frame while it fills the view.
    fill: Option<Size>,
    text_px: f32,
}

impl Frame {
    /// At rest at `at`. `shared` and `two` are the card's, here and in the calls below.
    pub fn new(at: Point, text_px: f32, hand: HandSize, shared: bool, two: bool) -> Self {
        let mut frame = Self {
            x: Spring::new(at.x, STIFFNESS),
            y: Spring::new(at.y, STIFFNESS),
            width: Spring::new(0.0, STIFFNESS),
            height: Spring::new(0.0, STIFFNESS),
            hand,
            content: None,
            fill: None,
            text_px,
        };
        frame.snap_size(shared, two);
        frame
    }

    /// The size outside a fill.
    pub fn resting_size(&self, shared: bool, two: bool) -> Size {
        let cap = auto_height_cap(shared);
        Size::new(
            self.hand.width.unwrap_or_else(|| auto_width(shared, two, self.text_px)),
            self.hand.height.unwrap_or_else(|| self.content.map_or(cap, |content| content.min(cap))),
        )
    }

    /// The rectangle the frame is heading for.
    pub fn target(&self, shared: bool, two: bool) -> Rectangle {
        let size = self.fill.unwrap_or_else(|| self.resting_size(shared, two));
        Rectangle::new(Point::new(self.x.target, self.y.target), size)
    }

    /// The rectangle as shown now.
    pub fn shown(&self) -> Rectangle {
        Rectangle {
            x: self.x.value,
            y: self.y.value,
            width: self.width.value,
            height: self.height.value,
        }
    }

    /// Heads for `at`; a part that is not finite is ignored.
    pub fn move_to(&mut self, at: Point) {
        self.x.set_target(at.x);
        self.y.set_target(at.y);
    }

    /// Stands at `at` at once.
    pub fn jump_to(&mut self, at: Point) {
        self.move_to(at);
        self.x.snap();
        self.y.snap();
    }

    /// The size set by hand.
    pub fn hand(&self) -> HandSize {
        self.hand
    }

    pub fn set_hand(&mut self, hand: HandSize) {
        self.hand = hand;
    }

    /// Sets a width or height by hand, within the limits and no further right or down than
    /// `map`, and shows it at once: the edge stays under the pointer. `None` leaves a part as
    /// it is.
    pub fn drag_size(&mut self, width: Option<f32>, height: Option<f32>, map: Rectangle) {
        let clamp = |wanted: f32, min: f32, max: f32, room: f32| wanted.min(room.min(max)).max(min);
        if let Some(wanted) = width.filter(|wanted| wanted.is_finite()) {
            let room = map.x + map.width - self.x.target;
            let width = clamp(wanted, MIN_SIZE.width, MAX_SIZE.width, room);
            self.hand.width = Some(width);
            self.width = Spring::new(width, STIFFNESS);
        }
        if let Some(wanted) = height.filter(|wanted| wanted.is_finite()) {
            let room = map.y + map.height - self.y.target;
            let height = clamp(wanted, MIN_SIZE.height, MAX_SIZE.height, room);
            self.hand.height = Some(height);
            self.height = Spring::new(height, STIFFNESS);
        }
    }

    pub fn set_text_px(&mut self, text_px: f32) {
        self.text_px = text_px;
    }

    /// The height the card wants. The first report is shown at once, so a new card does not open
    /// tall and shrink. Reports during a fill are dropped: they are for the wider card, and the
    /// old frame must come back as it was.
    pub fn set_content_height(&mut self, content: f32, shared: bool, two: bool) {
        if self.fill.is_some() || !content.is_finite() {
            return;
        }
        let first = self.content.replace(content.max(0.0)).is_none();
        if first {
            self.retarget(shared, two);
            self.height.snap();
        }
    }

    pub fn is_filled(&self) -> bool {
        self.fill.is_some()
    }

    /// Covers `view` less the inset on each side; the position stays, the camera comes to it.
    /// A view that is too small or not finite gives an empty side, never a negative one.
    pub fn fill(&mut self, view: Size) {
        let side = |length: f32| {
            if length.is_finite() {
                (length - 2.0 * FILL_INSET).max(0.0)
            } else {
                0.0
            }
        };
        self.fill = Some(Size::new(side(view.width), side(view.height)));
    }

    pub fn unfill(&mut self) {
        self.fill = None;
    }

    fn retarget(&mut self, shared: bool, two: bool) {
        let size = self.target(shared, two).size();
        self.width.set_target(size.width);
        self.height.set_target(size.height);
    }

    fn snap_size(&mut self, shared: bool, two: bool) {
        self.retarget(shared, two);
        self.width.snap();
        self.height.snap();
    }

    /// Ends every motion.
    pub fn snap(&mut self, shared: bool, two: bool) {
        self.snap_size(shared, two);
        self.x.snap();
        self.y.snap();
    }

    /// Advances by `dt` seconds; `true` while still moving.
    pub fn tick(&mut self, dt: f32, shared: bool, two: bool) -> bool {
        self.retarget(shared, two);
        let mut moving = false;
        for spring in [&mut self.x, &mut self.y, &mut self.width, &mut self.height] {
            spring.step(dt);
            moving |= !spring.is_settled();
        }
        moving
    }
}
