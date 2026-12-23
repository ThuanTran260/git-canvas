//! Lists whose rows move to their new places.
//!
//! The widget draws its texts itself, so a removed row can still be drawn and every row has an
//! alpha of its own. The share of its place that a row takes runs on a spring: a new row opens
//! its place while it fades in, a removed one fades while its place closes, and the rows after
//! them glide. Rows are known by their key, not by their position. Only rows on screen before or
//! after a change move, at most [`MOST_MOVING`] of them; everything else is put in place in the
//! same frame, as is all of it on the first layout, after a resize, with reduced motion and with
//! a software renderer or GPU. A list never waits for a release: the heatmap is painted by
//! dragging with the button held.
//!
//! No row is ever seen off its way. Where places cannot open one by one (more than
//! [`MOST_MOVING`] changes, or a new row would show before the ones above it have made room),
//! every row stands at its new place at once and the new ones fade in together. When that many
//! only leave, they fade where they are and give up their places together afterwards.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::panic::Location;
use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{renderer, Clipboard, Renderer as _, Shell};
use iced::widget::container::draw_background;
use iced::widget::text::{LineHeight, Shaping, Wrapping};
use iced::{
    alignment, mouse, window, Color, Element, Event, Font, Length, Point, Rectangle, Renderer,
    Size, Theme,
};

use crate::glass;
use crate::motion::{self, FrameClock, Spring, ARRIVE_MAX, ARRIVE_STEP_SECS, GLIDE_STIFFNESS};
use crate::theme::role;
use crate::widgets::tick::draw_tick;

/// Most rows that move at once.
const MOST_MOVING: usize = 24;
/// A row's paddings and the hairline between two, those of `grouped_list` and the dry-run table.
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 10.0;
const LINE: f32 = 1.0;
const CELL_SPACING: f32 = 8.0;
/// Seconds a row or the empty message takes to fade in or out.
const FADE_SECS: f32 = 0.2;
/// The tick of a ticked row, centred in the row's right padding.
const TICK_SIZE: f32 = 10.0;
const TICK_WIDTH: f32 = 1.5;

/// One text of a row.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    pub font: Font,
    pub size: f32,
    pub color: Color,
    pub width: Length,
    /// Breaks inside a word that does not fit; otherwise as iced's texts do by default.
    pub wrap: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What the row is known by; see [`row_key`]. Equal keys are told apart by their order.
    pub key: u64,
    pub cells: Vec<Cell>,
    /// How much of a tick is drawn at the right edge.
    pub ticked: Option<f32>,
}

/// The paddings and hairlines of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Those of `grouped_list`, on its inset surface; cells stand at the top of their row.
    Grouped,
    /// Those of the dry-run table, on the table's card; cells are centred in their row.
    Table,
}

pub fn row_key(parts: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The rows of a list, which move to their new places when the view brings other rows.
#[track_caller]
pub fn moving_list<'a, M: 'a>(rows: Vec<Row>, look: Look) -> Element<'a, M> {
    list(rows, look).into()
}

/// [`moving_list`] whose ticks are counted from the first row on screen: the `n`-th row seen
/// draws the tick of `rows[n]`, so they run down what is seen however far the list is scrolled.
#[track_caller]
pub fn screen_ticked_list<'a, M: 'a>(rows: Vec<Row>, look: Look) -> Element<'a, M> {
    let mut list = list(rows, look);
    list.ticks_on_screen = true;
    list.into()
}

/// [`moving_list`] with what stands there while there is no row, built at an opacity. The two
/// swap through a fade.
#[track_caller]
pub fn moving_list_or<'a, M: 'a>(
    rows: Vec<Row>,
    look: Look,
    empty: impl Fn(f32) -> Element<'a, M> + 'a,
) -> Element<'a, M> {
    list(rows, look).or(empty).into()
}

#[track_caller]
fn list<'a, M>(rows: Vec<Row>, look: Look) -> MovingList<'a, M> {
    MovingList {
        rows,
        look,
        empty: None,
        current: None,
        still_in_software: true,
        ticks_on_screen: false,
        site: Location::caller(),
    }
}

/// Makes what stands in an empty list, at an opacity.
type Empty<'a, M> = Box<dyn Fn(f32) -> Element<'a, M> + 'a>;

struct MovingList<'a, M> {
    rows: Vec<Row>,
    look: Look,
    empty: Option<Empty<'a, M>>,
    /// The empty message while it can be seen; built by `layout`.
    current: Option<Element<'a, M>>,
    still_in_software: bool,
    ticks_on_screen: bool,
    /// Where the view made this list: state handed over from another one starts afresh.
    site: &'static Location<'static>,
}

impl<'a, M> MovingList<'a, M> {
    fn or(mut self, empty: impl Fn(f32) -> Element<'a, M> + 'a) -> Self {
        self.empty = Some(Box::new(empty));
        self
    }

    #[cfg(test)]
    fn moving_in_software(mut self) -> Self {
        self.still_in_software = false;
        self
    }
}

impl<'a, M: 'a> From<MovingList<'a, M>> for Element<'a, M> {
    fn from(list: MovingList<'a, M>) -> Self {
        Element::new(list)
    }
}

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// A row in the widget tree, also while it leaves.
struct Item {
    /// The key, and how many rows before this one have the same.
    id: (u64, u32),
    cells: Vec<Cell>,
    ticked: Option<f32>,
    /// Each cell's text and where it stands inside the row's paddings.
    texts: Vec<(Paragraph, Rectangle)>,
    /// Height of the whole row, paddings included.
    height: f32,
    /// Share of its place that is open. It heads for 0 while the row leaves.
    open: Spring,
    /// Leaving together with many others: the place stays until all of them have faded.
    held: bool,
    alpha: f32,
    /// Seconds before an arriving row starts.
    wait: f32,
}

impl Item {
    /// The row, simply there.
    fn new(id: (u64, u32), row: &Row) -> Self {
        Self {
            id,
            cells: row.cells.clone(),
            ticked: row.ticked,
            texts: Vec::new(),
            height: 0.0,
            open: Spring::new(1.0, GLIDE_STIFFNESS),
            held: false,
            alpha: 1.0,
            wait: 0.0,
        }
    }

    /// Takes the row's place away again, to open it `wait` seconds from now.
    fn arrive(&mut self, wait: f32) {
        self.open = Spring::new(0.0, GLIDE_STIFFNESS);
        self.open.set_target(1.0);
        self.alpha = 0.0;
        self.wait = wait;
    }

    fn leaving(&self) -> bool {
        self.held || self.open.target == 0.0
    }

    /// The share of its place as shown: a turn at speed may carry the spring past an end.
    fn share(&self) -> f32 {
        self.open.value.clamp(0.0, 1.0)
    }

    fn is_moving(&self) -> bool {
        if self.held {
            return self.alpha > 0.0;
        }
        self.wait > 0.0 || !self.open.is_settled() || self.alpha != self.open.target
    }

    fn land(&mut self) {
        if self.held {
            self.alpha = 0.0;
            return;
        }
        self.open.snap();
        self.alpha = self.open.target;
        self.wait = 0.0;
    }

    fn step(&mut self, dt: f32) {
        if self.held {
            self.alpha = toward(self.alpha, 0.0, dt / FADE_SECS);
            return;
        }
        let moving_for = dt - self.wait;
        self.wait = (self.wait - dt).max(0.0);
        if moving_for > 0.0 {
            self.open.step(moving_for);
            self.alpha = toward(self.alpha, self.open.target, moving_for / FADE_SECS);
        }
    }

    /// Takes over what the view says about this row now.
    fn take(&mut self, row: &Row, width: f32, look: Look) {
        if self.cells != row.cells {
            self.cells.clone_from(&row.cells);
            self.shape(width, look);
        }
        self.ticked = row.ticked;
    }

    /// Shapes the texts for a list `width` wide, placing them as an iced row of texts would.
    fn shape(&mut self, width: f32, look: Look) {
        #[cfg(test)]
        SHAPED.with(|count| count.set(count.get() + self.cells.len()));
        let spacing = CELL_SPACING * self.cells.len().saturating_sub(1) as f32;
        let mut available = (width - 2.0 * PAD_X).max(0.0) - spacing;
        // First the cells with a width of their own, then the others share what is left.
        let fills: u16 = self.cells.iter().map(|cell| cell.width.fill_factor()).sum();
        let mut texts: Vec<Option<(Paragraph, f32)>> = self.cells.iter().map(|_| None).collect();
        for (cell, text) in self.cells.iter().zip(&mut texts) {
            if cell.width.fill_factor() == 0 {
                let most = match cell.width {
                    Length::Fixed(fixed) => fixed.min(available).max(0.0),
                    _ => available.max(0.0),
                };
                let paragraph = paragraph(cell, most);
                let own = match cell.width {
                    Length::Fixed(_) => most,
                    _ => paragraph.min_bounds().width.min(most),
                };
                available -= own;
                *text = Some((paragraph, own));
            }
        }
        let left = available.max(0.0);
        for (cell, text) in self.cells.iter().zip(&mut texts) {
            let factor = cell.width.fill_factor();
            if factor != 0 {
                let share = left * f32::from(factor) / f32::from(fills);
                *text = Some((paragraph(cell, share), share));
            }
        }
        let tallest = texts
            .iter()
            .flatten()
            .map(|(paragraph, _)| paragraph.min_bounds().height)
            .fold(0.0, f32::max);
        let mut x = 0.0;
        self.texts = texts
            .into_iter()
            .flatten()
            .map(|(paragraph, width)| {
                let height = paragraph.min_bounds().height;
                let y = match look {
                    Look::Grouped => 0.0,
                    Look::Table => (tallest - height) / 2.0,
                };
                let place = Rectangle::new(Point::new(x, y), Size::new(width, height));
                x += width + CELL_SPACING;
                (paragraph, place)
            })
            .collect();
        self.height = tallest + 2.0 * PAD_Y;
    }
}

fn paragraph(cell: &Cell, width: f32) -> Paragraph {
    Paragraph::with_text(text::Text {
        content: cell.text.as_str(),
        bounds: Size::new(width, f32::INFINITY),
        size: cell.size.into(),
        line_height: LineHeight::default(),
        font: cell.font,
        align_x: text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: Shaping::default(),
        wrapping: if cell.wrap { Wrapping::WordOrGlyph } else { Wrapping::default() },
    })
}

fn toward(value: f32, target: f32, step: f32) -> f32 {
    if target > value {
        (value + step).min(target)
    } else {
        (value - step).max(target)
    }
}

/// Where a row stands now: from the list's top, the hairline above it and the row itself.
struct Slot {
    top: f32,
    line: f32,
    height: f32,
}

fn slots(items: &[Item]) -> impl Iterator<Item = (&Item, Slot)> {
    let mut top = 0.0;
    // How open the most open row above is: a hairline needs a row on both its sides.
    let mut above = 0.0_f32;
    items.iter().map(move |item| {
        let share = item.share();
        let slot = Slot { top, line: LINE * share.min(above), height: item.height * share };
        above = above.max(share);
        top += slot.line;
        top += slot.height;
        (item, slot)
    })
}

fn rows_height(items: &[Item]) -> f32 {
    slots(items).last().map_or(0.0, |(_, slot)| slot.top + slot.line + slot.height)
}

/// Whether a place `height` high at `top` is inside the part of the list on screen.
fn on_screen(visible: Option<(f32, f32)>, top: f32, height: f32) -> bool {
    visible.is_some_and(|(from, to)| top < to && top + height > from)
}

struct State {
    site: Option<&'static Location<'static>>,
    /// The rows in the order they stand in, the leaving ones included.
    items: Vec<Item>,
    /// Share of its place that the empty message takes.
    message: Spring,
    message_alpha: f32,
    /// The part of the list that was last on screen, from its top.
    visible: Option<(f32, f32)>,
    clock: FrameClock,
    /// Width of the last layout.
    width: f32,
    /// False until the first layout.
    placed: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            site: None,
            items: Vec::new(),
            message: Spring::new(0.0, GLIDE_STIFFNESS),
            message_alpha: 0.0,
            visible: None,
            clock: FrameClock::default(),
            width: 0.0,
            placed: false,
        }
    }
}

impl State {
    /// Whether the rows that are not leaving are already those of the view.
    fn shows(&self, rows: &[Row]) -> bool {
        let mut staying = self.items.iter().filter(|item| !item.leaving());
        rows.iter().all(|row| {
            staying.next().is_some_and(|item| {
                item.id.0 == row.key && item.ticked == row.ticked && item.cells == row.cells
            })
        }) && staying.next().is_none()
    }

    /// Takes over the rows of the view. With `jump` nothing starts to move.
    fn retarget(&mut self, rows: &[Row], width: f32, look: Look, jump: bool) {
        // A fade of many removed rows ends as soon as the view changes again.
        if self.items.iter().any(|item| item.held) {
            self.land();
        }
        let mut equals: HashMap<u64, u32> = HashMap::new();
        let ids: Vec<(u64, u32)> = rows
            .iter()
            .map(|row| {
                let before = equals.entry(row.key).or_default();
                let id = (row.key, *before);
                *before += 1;
                id
            })
            .collect();
        let wanted: HashSet<(u64, u32)> = ids.iter().copied().collect();

        let staying: HashSet<(u64, u32)> =
            self.items.iter().filter(|item| !item.leaving()).map(|item| item.id).collect();
        let arriving = ids.iter().filter(|id| !staying.contains(id)).count();
        let departing = staying.iter().filter(|id| !wanted.contains(id)).count();

        let visible = if jump { None } else { self.visible };
        if arriving == 0 && departing > MOST_MOVING {
            self.fade_away(rows, &ids, width, look, visible);
            return;
        }
        let moving = self.items.iter().filter(|item| item.is_moving()).count();
        let mut room = MOST_MOVING.saturating_sub(moving);

        // Rows the view still has, and the others after the one of those they followed.
        let tops: Vec<f32> = slots(&self.items).map(|(_, slot)| slot.top).collect();
        let mut kept = HashMap::new();
        let mut gone: HashMap<Option<(u64, u32)>, Vec<Item>> = HashMap::new();
        let mut after = None;
        for (mut item, top) in std::mem::take(&mut self.items).into_iter().zip(tops) {
            if wanted.contains(&item.id) {
                after = Some(item.id);
                kept.insert(item.id, item);
                continue;
            }
            if !item.leaving() {
                let takes = usize::from(!item.is_moving());
                if takes > room || !on_screen(visible, top, item.height) {
                    continue;
                }
                room -= takes;
                item.open.set_target(0.0);
                item.wait = 0.0;
            }
            gone.entry(after).or_default().push(item);
        }

        let mut items = gone.remove(&None).unwrap_or_default();
        // The top of each row once everything has landed.
        let mut landed = 0.0;
        let mut arrived = 0;
        // The rows that are new here, and where those that open no place of their own belong.
        let mut new = HashSet::new();
        let mut unopened = HashMap::new();
        for (index, (row, id)) in rows.iter().zip(ids).enumerate() {
            let top = landed;
            if index > 0 {
                landed += LINE;
            }
            let item = match kept.remove(&id) {
                Some(mut item) => {
                    item.take(row, width, look);
                    item.open.set_target(1.0);
                    item
                }
                None => {
                    let mut item = Item::new(id, row);
                    item.shape(width, look);
                    new.insert(id);
                    if room > 0 && on_screen(visible, top, item.height) {
                        room -= 1;
                        // Beside rows that leave, they open together as those close: what
                        // one side gives up the other takes, so no row swings off its way.
                        let step = if departing > 0 { 0 } else { arrived.min(ARRIVE_MAX - 1) };
                        item.arrive(ARRIVE_STEP_SECS * step as f32);
                        arrived += 1;
                    } else {
                        unopened.insert(id, top);
                    }
                    item
                }
            };
            landed += item.height;
            items.push(item);
            items.extend(gone.remove(&Some(id)).unwrap_or_default());
        }
        // A row taken back before its place had opened has nothing left to close.
        items.retain(|item| !item.leaving() || item.is_moving());
        self.items = items;

        // A row that is simply there would show on the way of the ones still making room.
        let astray = slots(&self.items).any(|(item, slot)| {
            unopened.get(&item.id).is_some_and(|&end| {
                (slot.top - end).abs() > 0.5
                    && (on_screen(visible, slot.top, item.height)
                        || on_screen(visible, end, item.height))
            })
        });
        if arriving + departing > MOST_MOVING || astray {
            self.fade_in(&new, visible);
        }
    }

    /// Puts every row at its new place at once; the new ones on screen fade in together.
    fn fade_in(&mut self, new: &HashSet<(u64, u32)>, visible: Option<(f32, f32)>) {
        self.items.retain(|item| !item.leaving());
        for item in &mut self.items {
            item.open.snap();
            item.wait = 0.0;
        }
        let fading =
            self.items.iter().filter(|item| !new.contains(&item.id) && item.alpha != 1.0).count();
        let mut room = MOST_MOVING.saturating_sub(fading);
        let tops: Vec<f32> = slots(&self.items).map(|(_, slot)| slot.top).collect();
        for (item, top) in self.items.iter_mut().zip(tops) {
            if new.contains(&item.id) {
                let fades = room > 0 && on_screen(visible, top, item.height);
                room -= usize::from(fades);
                item.alpha = if fades { 0.0 } else { 1.0 };
            }
        }
    }

    /// Many rows leave and none arrive: those on screen fade where they are, and all of them
    /// give up their places together once that is done.
    fn fade_away(
        &mut self,
        rows: &[Row],
        ids: &[(u64, u32)],
        width: f32,
        look: Look,
        visible: Option<(f32, f32)>,
    ) {
        self.land();
        let staying: HashMap<(u64, u32), &Row> = ids.iter().copied().zip(rows).collect();
        let tops: Vec<f32> = slots(&self.items).map(|(_, slot)| slot.top).collect();
        let mut room = MOST_MOVING;
        for (item, top) in self.items.iter_mut().zip(tops) {
            match staying.get(&item.id) {
                Some(row) => item.take(row, width, look),
                None => {
                    let fades = room > 0 && on_screen(visible, top, item.height);
                    room -= usize::from(fades);
                    item.held = true;
                    item.alpha = if fades { 1.0 } else { 0.0 };
                }
            }
        }
        // None of them can be seen: there is nothing to wait for.
        if room == MOST_MOVING {
            self.items.retain(|item| !item.held);
        }
    }

    fn is_moving(&self) -> bool {
        !self.message.is_settled()
            || self.message_alpha != self.message.target
            || self.items.iter().any(Item::is_moving)
    }

    /// Puts everything at its end state.
    fn land(&mut self) {
        self.items.retain(|item| !item.leaving());
        self.items.iter_mut().for_each(Item::land);
        self.message.snap();
        self.message_alpha = self.message.target;
        self.clock = FrameClock::default();
    }

    /// Puts the rows that are no longer on screen at their end state.
    fn land_unseen(&mut self) {
        let tops: Vec<f32> = slots(&self.items).map(|(_, slot)| slot.top).collect();
        for (item, top) in self.items.iter_mut().zip(tops) {
            if item.is_moving() && !on_screen(self.visible, top, item.height) {
                item.land();
            }
        }
    }

    fn step(&mut self, now: Instant) {
        let dt = self.clock.dt(now);
        let held = self.items.iter().any(|item| item.held);
        for item in &mut self.items {
            item.step(dt);
        }
        if held && !self.items.iter().any(|item| item.held && item.is_moving()) {
            // The faded rows give up their places: the list is at its end state.
            self.land();
            return;
        }
        // A held row out of sight stays as long as the ones that fade.
        self.items.retain(|item| item.held || !item.leaving() || item.is_moving());
        self.message.step(dt);
        self.message_alpha = toward(self.message_alpha, self.message.target, dt / FADE_SECS);
        self.clock.mark(now, self.is_moving());
    }
}

impl<M> Widget<M, Theme, Renderer> for MovingList<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State { site: Some(self.site), ..State::default() })
    }

    /// The only child is the empty message, there only while it can be seen.
    fn children(&self) -> Vec<Tree> {
        vec![Tree::empty()]
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.state.downcast_ref::<State>().site != Some(self.site) {
            tree.state = self.state();
            tree.children = self.children();
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let still = motion::reduced_motion()
            || motion::software_gpu()
            || (self.still_in_software && motion::stands_still(renderer));

        let state = tree.state.downcast_mut::<State>();
        let jump = still || !state.placed || (state.width - width).abs() > 0.5;
        if state.width != width {
            state.items.iter_mut().for_each(|item| item.shape(width, self.look));
        }
        state.placed = true;
        state.width = width;
        if !state.shows(&self.rows) {
            state.retarget(&self.rows, width, self.look, jump);
        }
        let message = self.empty.is_some() && self.rows.is_empty();
        state.message.set_target(if message { 1.0 } else { 0.0 });
        if jump {
            state.land();
        }

        let seen = message || state.message_alpha > 0.0 || !state.message.is_settled();
        self.current =
            self.empty.as_ref().filter(|_| seen).map(|build| build(state.message_alpha));
        let empty = match &mut self.current {
            Some(element) => {
                tree.children[0].diff(element.as_widget());
                element.as_widget_mut().layout(&mut tree.children[0], renderer, &limits.loose())
            }
            None => layout::Node::new(Size::ZERO),
        };

        let rows = rows_height(&state.items);
        let message = empty.size().height;
        let height = if state.items.iter().any(|item| item.held) {
            // Rows that fade where they are keep their room; the message shows over them.
            rows.max(message)
        } else {
            // Both move on springs of one stiffness, so the height goes straight from one to
            // the other.
            rows + message * state.message.value.clamp(0.0, 1.0)
        };
        #[cfg(test)]
        PROBE.with(|probe| {
            *probe.borrow_mut() = Probe {
                rows: state
                    .items
                    .iter()
                    .map(|item| Seen {
                        key: item.id.0,
                        open: item.share(),
                        alpha: item.alpha,
                        leaving: item.leaving(),
                    })
                    .collect(),
                places: slots(&state.items).map(|(_, slot)| slot.top + slot.line).collect(),
                height,
            };
        });
        let size = limits.resolve(Length::Fill, Length::Shrink, Size::new(0.0, height));
        layout::Node::with_children(size, vec![empty])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let Some(visible) = bounds.intersection(viewport) else {
            return;
        };
        if self.look == Look::Grouped && !state.items.is_empty() {
            let surface = Rectangle { height: rows_height(&state.items), ..bounds };
            let alpha = 1.0 - state.message_alpha;
            let look = glass::faded(glass::grouped_list_style(theme), alpha);
            draw_background(renderer, &look, surface);
        }

        // Rows drawn so far.
        let mut seen = 0;
        for (item, slot) in slots(&state.items) {
            let top = bounds.y + slot.top;
            if top >= viewport.y + viewport.height {
                break;
            }
            if top + slot.line + slot.height <= viewport.y {
                continue;
            }
            let ticked = if self.ticks_on_screen {
                state.items.get(seen).and_then(|item| item.ticked)
            } else {
                item.ticked
            };
            seen += 1;
            if slot.line > 0.0 {
                let line = Rectangle { y: top, height: slot.line, ..bounds };
                // The hairline of a row that fades in its place fades with it.
                let alpha = if item.held { item.alpha } else { 1.0 };
                let look = glass::faded(glass::hairline_style(theme), alpha);
                draw_background(renderer, &look, line);
            }
            let row = Rectangle {
                y: bounds.y + (slot.top + slot.line),
                height: slot.height,
                ..bounds
            };
            // A row that is opening or closing shows only what fits in its place.
            let clip = if item.share() < 1.0 {
                row.intersection(viewport)
            } else {
                Some(*viewport)
            };
            let Some(clip) = clip else {
                continue;
            };
            for ((paragraph, place), cell) in item.texts.iter().zip(&item.cells) {
                let at = Point::new(row.x + PAD_X + place.x, row.y + PAD_Y + place.y);
                renderer.fill_paragraph(paragraph, at, cell.color.scale_alpha(item.alpha), clip);
            }
            if let Some(progress) = ticked {
                let tick = Rectangle {
                    x: row.x + row.width - (PAD_X + TICK_SIZE) / 2.0,
                    y: row.y + (item.height - TICK_SIZE) / 2.0,
                    width: TICK_SIZE,
                    height: TICK_SIZE,
                };
                if tick.y + tick.height <= row.y + row.height {
                    let color = role::SUCCESS.scale_alpha(item.alpha);
                    draw_tick(renderer, tick, progress, color, TICK_WIDTH);
                }
            }
        }

        if let (Some(element), Some(empty)) = (&self.current, layout.children().next()) {
            let draw = |renderer: &mut Renderer| {
                element.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    empty,
                    cursor,
                    viewport,
                );
            };
            // Only a place still opening or closing needs a layer to cut the message off.
            if empty.bounds().height <= bounds.height {
                draw(renderer);
            } else {
                renderer.with_layer(visible, draw);
            }
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let origin = layout.position();
        for (item, slot) in slots(&state.items).filter(|(item, _)| !item.leaving()) {
            for ((_, place), cell) in item.texts.iter().zip(&item.cells) {
                let bounds = Rectangle {
                    x: origin.x + PAD_X + place.x,
                    y: origin.y + slot.top + slot.line + PAD_Y + place.y,
                    ..*place
                };
                operation.text(None, bounds, &cell.text);
            }
        }
        if state.message.target == 1.0 {
            if let (Some(element), Some(empty)) = (&mut self.current, layout.children().next()) {
                element.as_widget_mut().operate(&mut tree.children[0], empty, renderer, operation);
            }
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        // Rows and the empty message take no input.
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let from = viewport.y - bounds.y;
        state.visible = Some((from, from + viewport.height));

        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        if !state.is_moving() {
            // A change can bring everything to rest without a step: the next motion must not
            // count the time since then.
            state.clock = FrameClock::default();
            return;
        }
        if bounds.y >= viewport.y + viewport.height || bounds.y + bounds.height < viewport.y {
            state.land();
            shell.invalidate_layout();
            return;
        }
        state.land_unseen();
        state.step(*now);
        shell.invalidate_layout();
        if state.is_moving() {
            shell.request_redraw();
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Default)]
struct Probe {
    rows: Vec<Seen>,
    /// The top of each of `rows`, from the list's top.
    places: Vec<f32>,
    height: f32,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    key: u64,
    open: f32,
    alpha: f32,
    leaving: bool,
}

#[cfg(test)]
thread_local! {
    /// What the last layout on this thread left in the state.
    static PROBE: std::cell::RefCell<Probe> = std::cell::RefCell::default();
    /// Texts shaped on this thread.
    static SHAPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use iced::widget::{button, column, container, row, scrollable, space, text};
    use iced::{mouse, Alignment, Background, Event};

    use super::*;
    use crate::glass;
    use crate::motion;
    use crate::theme::{self, role};
    use crate::views::steps::{grouped_list, sub_card};
    use crate::widgets::test_rig::{Rig, Shot};

    const WIDTH: f32 = 200.0;
    const HEIGHT: f32 = 240.0;
    const EMPTY: &str = "Chưa có gì.";
    const LONG: &str = "chore: một lời nhắn đủ dài để phải xuống hàng trong cột cuối cùng này";

    fn cell(words: &str, color: Color, width: Length, wrap: bool) -> Cell {
        Cell { text: words.to_string(), font: theme::MONO_FONT, size: 12.0, color, width, wrap }
    }

    /// A day of the draft.
    fn day(name: &str) -> Row {
        Row {
            key: row_key(&[name]),
            cells: vec![
                cell(name, role::LABEL, Length::Fill, false),
                cell("1 commit", role::SECONDARY_LABEL, Length::Shrink, false),
            ],
            ticked: None,
        }
    }

    fn days(names: &[&str]) -> Vec<Row> {
        names.iter().map(|name| day(name)).collect()
    }

    fn numbered(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("d{n:04}")).collect()
    }

    fn refs(names: &[String]) -> Vec<&str> {
        names.iter().map(String::as_str).collect()
    }

    fn empty_message<'a>(alpha: f32) -> Element<'a, ()> {
        container(text(EMPTY).size(12).color(role::SECONDARY_LABEL.scale_alpha(alpha)))
            .padding(12)
            .width(Length::Fill)
            .style(move |theme| glass::faded(glass::sub_card_style(theme), alpha))
            .into()
    }

    /// A white button right under the list: its top edge says how tall the list is.
    fn marker<'a>() -> Element<'a, ()> {
        button(space())
            .width(Length::Fill)
            .height(30)
            .on_press(())
            .style(|_, _| button::Style {
                background: Some(Background::Color(Color::WHITE)),
                ..button::Style::default()
            })
            .into()
    }

    fn under<'a>(list: impl Into<Element<'a, ()>>) -> Element<'a, ()> {
        column![list.into(), marker()].into()
    }

    /// A list of rows with motion on, also on tiny-skia. One place in the view: its state stays.
    fn view_of<'a>(rows: Vec<Row>) -> Element<'a, ()> {
        under(list(rows, Look::Grouped).or(empty_message).moving_in_software())
    }

    fn moving<'a>(names: &[&str]) -> Element<'a, ()> {
        view_of(days(names))
    }

    /// The same as the app would have it on this renderer.
    fn plain<'a>(names: &[&str]) -> Element<'a, ()> {
        under(list(days(names), Look::Grouped).or(empty_message))
    }

    fn rig() -> Rig {
        tall(HEIGHT)
    }

    fn tall(height: f32) -> Rig {
        motion::set_reduced_motion(false);
        Rig::new(WIDTH, height)
    }

    fn marker_top(shot: &Shot) -> u32 {
        (0..HEIGHT as u32)
            .find(|&y| shot.pixel(100, y) == [255, 255, 255])
            .expect("the marker is on screen")
    }

    /// What a list shows that was never anything else.
    fn fresh(names: &[&str]) -> Shot {
        rig().frame(0, moving(names))
    }

    /// Draws every 16 ms from `from` for `ms`; the last frame.
    fn run(rig: &mut Rig, from: u64, ms: u64, names: &[&str]) -> Shot {
        let mut shot = rig.frame(from, moving(names));
        for at in (from + 16..=from + ms).step_by(16) {
            shot = rig.frame(at, moving(names));
        }
        shot
    }

    fn probe() -> Probe {
        PROBE.with(|probe| probe.borrow().clone())
    }

    fn seen(name: &str) -> Seen {
        let key = row_key(&[name]);
        *probe().rows.iter().find(|row| row.key == key).expect("the row is in the state")
    }

    /// Rows not at their end state.
    fn on_the_way() -> Vec<Seen> {
        probe()
            .rows
            .into_iter()
            .filter(|row| row.leaving || row.open != 1.0 || row.alpha != 1.0)
            .collect()
    }

    /// Where every row of the state stands, the leaving ones included.
    fn places() -> HashMap<u64, f32> {
        let probe = probe();
        probe.rows.iter().zip(&probe.places).map(|(row, &at)| (row.key, at)).collect()
    }

    /// Where the rows of a list stand that was never anything else.
    fn places_of(names: &[&str]) -> HashMap<u64, f32> {
        fresh(names);
        places()
    }

    #[test]
    fn keys_tell_the_parts_apart() {
        assert_eq!(row_key(&["2026-01-01", "1"]), row_key(&["2026-01-01", "1"]));
        assert_ne!(row_key(&["ab", "c"]), row_key(&["a", "bc"]));
        assert_ne!(row_key(&["a"]), row_key(&["b"]));
    }

    #[test]
    fn a_new_row_opens_its_place() {
        let end = fresh(&["a", "b", "c"]);
        let mut rig = rig();
        let start = marker_top(&rig.frame(0, moving(&["a", "c"])));
        let first = rig.frame(16, moving(&["a", "b", "c"]));
        assert_eq!(marker_top(&first), start);
        assert!(first.asks);
        let mut last = start;
        let mut between = false;
        let mut faint = false;
        let mut shot = first;
        for at in (32..1200).step_by(16) {
            shot = rig.frame(at, moving(&["a", "b", "c"]));
            let top = marker_top(&shot);
            assert!(top >= last, "no overshoot or step back: {last} -> {top}");
            between |= top > start && top < marker_top(&end);
            faint |= seen("b").alpha > 0.0 && seen("b").alpha < 1.0;
            last = top;
        }
        assert!(between && faint);
        assert_eq!(shot.pixels(), end.pixels());
        assert!(!shot.asks);
    }

    #[test]
    fn a_removed_row_fades_and_the_rest_close_up() {
        let end = fresh(&["a", "c"]);
        let mut rig = rig();
        let start = marker_top(&rig.frame(0, moving(&["a", "b", "c"])));
        let first = rig.frame(16, moving(&["a", "c"]));
        assert_eq!(marker_top(&first), start);
        assert!(first.asks);
        rig.frame(32, moving(&["a", "c"]));
        let mid = rig.frame(96, moving(&["a", "c"]));
        assert!(marker_top(&mid) < start && marker_top(&mid) > marker_top(&end));
        let gone = seen("b");
        assert!(gone.leaving && gone.alpha > 0.0 && gone.alpha < 1.0, "{gone:?}");
        let shot = run(&mut rig, 112, 1200, &["a", "c"]);
        assert_eq!(shot.pixels(), end.pixels());
        assert_eq!(probe().rows.len(), 2);
        assert!(!shot.asks);
    }

    #[test]
    fn rows_are_known_by_key_not_by_place() {
        let mut rig = rig();
        rig.frame(0, moving(&["a", "b", "c"]));
        rig.frame(16, moving(&["b", "c"]));
        rig.frame(32, moving(&["b", "c"]));
        assert!(seen("a").leaving);
        for name in ["b", "c"] {
            let row = seen(name);
            assert!(!row.leaving && row.open == 1.0 && row.alpha == 1.0, "{name}: {row:?}");
        }
        run(&mut rig, 48, 1200, &["b", "c"]);
        rig.frame(1300, moving(&["z", "b", "c"]));
        rig.frame(1316, moving(&["z", "b", "c"]));
        assert!(seen("z").open < 1.0);
        for name in ["b", "c"] {
            assert_eq!((seen(name).open, seen(name).alpha), (1.0, 1.0), "{name}");
        }
    }

    #[test]
    fn a_row_that_changes_its_words_stays_in_place() {
        let edited = |words: &str| {
            let mut rows = days(&["a", "b"]);
            rows[1].cells[1].text = words.to_string();
            under(list(rows, Look::Grouped).moving_in_software())
        };
        let mut rig = rig();
        rig.frame(0, edited("1 commit"));
        let shot = rig.frame(16, edited("2 commit"));
        assert!(!shot.asks);
        assert_eq!(shot.pixels(), self::rig().frame(0, edited("2 commit")).pixels());
    }

    #[test]
    fn arrivals_follow_each_other() {
        let names = numbered(13);
        let all = refs(&names);
        let mut rig = tall(800.0);
        rig.frame(0, moving(&all[..1]));
        rig.frame(16, moving(&all));
        rig.frame(32, moving(&all));
        assert!(seen(all[1]).open > 0.0);
        assert_eq!(seen(all[2]).open, 0.0, "28 ms after the one before");
        for at in (48..400).step_by(16) {
            rig.frame(at, moving(&all));
            assert!(seen(all[2]).open <= seen(all[1]).open);
            // Eight steps at most: the ninth and later come with the eighth.
            assert_eq!(seen(all[9]).open, seen(all[8]).open);
            assert_eq!(seen(all[12]).open, seen(all[8]).open);
        }
    }

    #[test]
    fn at_most_24_rows_move() {
        let names = numbered(60);
        let all = refs(&names);
        // Fifty rows are on screen.
        let mut rig = tall(2000.0);
        rig.frame(0, moving(&all[..10]));
        rig.frame(16, moving(&all[..50]));
        rig.frame(32, moving(&all[..50]));
        rig.frame(64, moving(&all[..50]));
        let under_way = on_the_way();
        assert_eq!(under_way.len(), 24, "of 40 new rows");
        // More than 24 changes: together, in no order.
        assert!(under_way.iter().all(|row| *row
            == Seen { key: row.key, ..under_way[0] }), "{under_way:?}");
        assert!(under_way[0].alpha > 0.0 && under_way[0].alpha < 1.0);
        for at in (80..1400).step_by(16) {
            rig.frame(at, moving(&all[..50]));
        }
        assert!(on_the_way().is_empty());

        // The same limit holds for changes one after another, as when painting.
        let mut rig = tall(2000.0);
        rig.frame(0, moving(&all[..1]));
        for step in 1..50 {
            rig.frame(step as u64 * 16, moving(&all[..1 + step]));
            assert!(on_the_way().len() <= 24, "step {step}: {}", on_the_way().len());
        }
    }

    /// The first and a middle frame of a change to `names` whose rows all stand at `ends` at
    /// once: those on screen that were not there before fade in together.
    fn fades_in_at_its_places(
        rig: &mut Rig,
        names: &[&str],
        ends: &HashMap<u64, f32>,
        before: &[&str],
    ) {
        let old: Vec<u64> = before.iter().map(|name| row_key(&[name])).collect();
        for (at, middle) in [(16, false), (96, true)] {
            if middle {
                rig.frame(32, moving(names));
            }
            assert!(rig.frame(at, moving(names)).asks);
            assert_eq!(&places(), ends, "{at} ms");
            for row in probe().rows {
                assert!(!row.leaving && row.open == 1.0, "{at} ms: {row:?}");
                if old.contains(&row.key) || ends[&row.key] >= rig.size.height {
                    assert_eq!(row.alpha, 1.0, "{at} ms: {row:?}");
                } else if middle {
                    assert!(row.alpha > 0.0 && row.alpha < 1.0, "{at} ms: {row:?}");
                } else {
                    assert_eq!(row.alpha, 0.0, "{at} ms: {row:?}");
                }
            }
        }
    }

    #[test]
    fn more_new_rows_than_fit_stand_at_their_places_at_once() {
        for count in [20, 300] {
            let names = numbered(count);
            let all = refs(&names);
            let end = fresh(&all);
            let ends = places();
            let mut rig = rig();
            rig.frame(0, moving(&[]));
            fades_in_at_its_places(&mut rig, &all, &ends, &[]);
            let shot = run(&mut rig, 112, 1200, &all);
            assert_eq!(shot.pixels(), end.pixels(), "{count}");
            assert!(!shot.asks);
        }
    }

    #[test]
    fn many_rows_among_a_few_stand_at_their_places_at_once() {
        let names = numbered(300);
        let all = refs(&names);
        let spread: Vec<&str> = all.iter().copied().step_by(30).collect();
        // Ten rows among the others, and the first ten in a window they do not fill.
        for (few, height) in [(spread, HEIGHT), (all[..10].to_vec(), 480.0)] {
            let end = tall(height).frame(0, moving(&all));
            let ends = places();
            let mut rig = tall(height);
            rig.frame(0, moving(&few));
            fades_in_at_its_places(&mut rig, &all, &ends, &few);
            let shot = run(&mut rig, 112, 1200, &all);
            assert_eq!(shot.pixels(), end.pixels(), "{height}");
            assert!(!shot.asks);
        }
    }

    #[test]
    fn rows_replaced_above_a_kept_one_do_not_shift_it() {
        let old = ["a", "b", "c", "d", "e", "z"];
        let new = ["f", "g", "h", "i", "j", "z"];
        let stays = places_of(&old)[&row_key(&["z"])];
        let mut rig = tall(800.0);
        rig.frame(0, moving(&old));
        for at in (16..700).step_by(16) {
            rig.frame(at, moving(&new));
            let now = places()[&row_key(&["z"])];
            assert!((now - stays).abs() < 0.5, "{at} ms: {now}, not {stays}");
        }
        assert!(on_the_way().is_empty());
    }

    #[test]
    fn a_list_replaced_whole_fades_in_at_its_places() {
        let names = numbered(40);
        let all = refs(&names);
        let (old, new) = all.split_at(20);
        tall(800.0).frame(0, moving(new));
        let ends = places();
        let mut rig = tall(800.0);
        rig.frame(0, moving(old));
        fades_in_at_its_places(&mut rig, new, &ends, &[]);
    }

    #[test]
    fn rows_added_below_opening_ones_do_not_show_above_them() {
        let names = numbered(9);
        let all = refs(&names);
        let ends = places_of(&all);
        let mut rig = rig();
        rig.frame(0, moving(&[]));
        rig.frame(16, moving(&all[..7]));
        rig.frame(32, moving(&all[..7]));
        assert!(seen(all[0]).open < 1.0);
        // The last two belong below the screen.
        for at in [48, 64, 160] {
            rig.frame(at, moving(&all));
            assert_eq!(places(), ends, "{at} ms");
        }
    }

    #[test]
    fn a_mass_removal_fades_where_it_is_and_then_is_at_its_end() {
        let names = numbered(300);
        let all = refs(&names);
        let few: Vec<&str> = all.iter().copied().step_by(30).collect();
        for left in [Vec::new(), few] {
            let end = fresh(&left);
            let kept: Vec<u64> = left.iter().map(|name| row_key(&[name])).collect();
            let mut rig = rig();
            rig.frame(0, moving(&all));
            let (old, height) = (places(), probe().height);
            for (at, middle) in [(16, false), (96, true)] {
                if middle {
                    rig.frame(32, moving(&left));
                }
                let shot = rig.frame(at, moving(&left));
                assert!(shot.asks);
                assert_ne!(shot.pixels(), end.pixels());
                assert_eq!(places(), old, "{at} ms");
                assert_eq!(probe().height, height, "{at} ms");
                for row in probe().rows {
                    assert_eq!(row.leaving, !kept.contains(&row.key), "{at} ms: {row:?}");
                    assert_eq!(row.open, 1.0, "{at} ms: {row:?}");
                    if !row.leaving {
                        assert_eq!(row.alpha, 1.0, "{at} ms: {row:?}");
                    } else if old[&row.key] >= HEIGHT {
                        assert_eq!(row.alpha, 0.0, "{at} ms: {row:?}");
                    } else if middle {
                        assert!(row.alpha > 0.0 && row.alpha < 1.0, "{at} ms: {row:?}");
                    } else {
                        assert_eq!(row.alpha, 1.0, "{at} ms: {row:?}");
                    }
                }
            }
            // As soon as the rows have faded, 0.2 s after they started to.
            let shot = run(&mut rig, 112, 160, &left);
            assert_eq!(shot.pixels(), end.pixels(), "{} left", left.len());
            assert_eq!(probe().rows.len(), left.len());
            assert!(!shot.asks);
        }
    }

    #[test]
    fn another_change_ends_the_fade_of_a_mass_removal() {
        let names = numbered(300);
        let all = refs(&names);
        let mut rig = rig();
        rig.frame(0, moving(&all));
        rig.frame(16, moving(&[]));
        rig.frame(32, moving(&[]));
        rig.frame(48, moving(&["a", "b"]));
        assert_eq!(probe().rows.len(), 2);
        let shot = run(&mut rig, 64, 1200, &["a", "b"]);
        assert_eq!(shot.pixels(), fresh(&["a", "b"]).pixels());
        assert!(!shot.asks);
    }

    #[test]
    fn a_mass_removal_off_screen_asks_for_nothing() {
        let names = numbered(300);
        let all = refs(&names);
        let mut left = all.clone();
        left.drain(100..131);
        let mut rig = rig();
        rig.frame(0, moving(&all));
        assert!(!rig.frame(16, moving(&left)).asks);
        assert_eq!(probe().rows.len(), 269);
        assert!(on_the_way().is_empty());
    }

    #[test]
    fn removed_rows_on_screen_close_and_the_rest_come_up() {
        let names = numbered(300);
        let all = refs(&names);
        // In the higher window all ten are on screen, in the other only some of them.
        for (height, first) in [(480.0, 1), (HEIGHT, 0)] {
            let mut left = all.clone();
            left.drain(first..first + 10);
            let end = tall(height).frame(0, moving(&left));
            let ends = places();
            let mut rig = tall(height);
            rig.frame(0, moving(&all));
            let old = places();
            for at in [16, 32, 96, 160] {
                rig.frame(at, moving(&left));
                for (row, now) in probe().rows.iter().zip(probe().places) {
                    // Nothing is below where it was, or above where it goes.
                    assert!(now <= old[&row.key] + 0.5, "{at} ms: {row:?} at {now}");
                    if !row.leaving {
                        assert!(now >= ends[&row.key] - 0.5, "{at} ms: {row:?} at {now}");
                    }
                }
                let removed = seen(all[first]);
                assert!(removed.leaving);
                assert_eq!(removed.alpha == 1.0, at == 16, "{at} ms: {removed:?}");
            }
            let shot = run(&mut rig, 176, 1200, &left);
            assert_eq!(shot.pixels(), end.pixels(), "{height}");
            assert_eq!(probe().rows.len(), 290);
            assert!(!shot.asks);
        }
    }

    #[test]
    fn a_list_scrolled_inside_a_scrollable_moves_what_is_seen() {
        fn scrolled<'a>(names: &[&str]) -> Element<'a, ()> {
            scrollable(moving(names)).height(Length::Fill).into()
        }
        let names = numbered(60);
        let all = refs(&names);
        let mut rig = rig();
        rig.frame(0, scrolled(&all));
        rig.point(100.0, 100.0);
        // Twenty rows down.
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -732.0 };
        rig.send(scrolled(&all), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        rig.frame(16, scrolled(&all));
        let mut without = all.clone();
        without.remove(22);
        rig.frame(32, scrolled(&without));
        rig.frame(48, scrolled(&without));
        let gone = seen(all[22]);
        assert!(gone.leaving && gone.alpha < 1.0, "{gone:?}");
        for at in (64..1300).step_by(16) {
            rig.frame(at, scrolled(&without));
        }
        // A row above the screen is simply gone.
        without.remove(2);
        rig.frame(1300, scrolled(&without));
        assert_eq!(probe().rows.len(), 58);
        assert!(on_the_way().is_empty());
    }

    #[test]
    fn clearing_400_rows_lands_right() {
        let names = numbered(400);
        let all = refs(&names);
        let empty = fresh(&[]);
        let empty_height = probe().height;
        let mut rig = rig();
        rig.frame(0, moving(&all));
        rig.frame(16, moving(&[]));
        let fading = on_the_way().iter().filter(|row| row.alpha > 0.0).count();
        assert!((1..=24).contains(&fading), "{fading}");
        let shot = run(&mut rig, 32, 1400, &[]);
        assert_eq!(shot.pixels(), empty.pixels());
        assert_eq!(probe().height, empty_height);
        assert!(probe().rows.is_empty(), "no removed row is left");
        assert!(!shot.asks);

        // And back: auto-fill of hundreds of days.
        rig.frame(1500, moving(&all));
        let shot = run(&mut rig, 1516, 1400, &all);
        self::rig().frame(0, moving(&all));
        let height = probe().height;
        rig.frame(3000, moving(&all));
        assert_eq!(probe().height, height);
        assert_eq!(probe().rows.len(), 400);
        assert!(on_the_way().is_empty() && !shot.asks);
    }

    #[test]
    fn two_changes_in_a_row_mid_way() {
        let mut rig = rig();
        let mut last = marker_top(&rig.frame(0, moving(&["a", "b", "c"])));
        let mut follow = |rig: &mut Rig, at: u64, names: &[&str]| {
            let top = marker_top(&rig.frame(at, moving(names)));
            assert!(top <= last && last - top <= 12, "no jump at {at}: {last} -> {top}");
            last = top;
        };
        for at in [16, 32, 48, 64] {
            follow(&mut rig, at, &["a", "c"]);
        }
        for at in (80..1300).step_by(16) {
            follow(&mut rig, at, &["c"]);
        }
        assert_eq!(rig.frame(1300, moving(&["c"])).pixels(), fresh(&["c"]).pixels());

        // Removed and painted again before it has gone: it turns round where it is.
        let mut rig = self::rig();
        rig.frame(0, moving(&["a", "b"]));
        run(&mut rig, 16, 96, &["a"]);
        let (open, top) = (seen("b").open, marker_top(&rig.frame(112, moving(&["a"]))));
        assert!(open > 0.0 && open < 1.0);
        let turned = rig.frame(128, moving(&["a", "b"]));
        assert!(!seen("b").leaving);
        assert!(marker_top(&turned).abs_diff(top) <= 8, "no jump");
        assert_eq!(run(&mut rig, 144, 1200, &["a", "b"]).pixels(), fresh(&["a", "b"]).pixels());
    }

    #[test]
    fn off_screen_rows_do_not_ask_for_frames() {
        let names = numbered(40);
        let all = refs(&names);
        let mut without = all.clone();
        without.remove(30);
        let mut rig = rig();
        rig.frame(0, moving(&all));
        let shot = rig.frame(16, moving(&without));
        assert!(!shot.asks);
        assert!(on_the_way().is_empty());
        assert_eq!(probe().rows.len(), 39);

        // The whole list below the window.
        fn far<'a>(names: &[&str]) -> Element<'a, ()> {
            column![space().height(HEIGHT + 100.0), moving(names)].into()
        }
        let mut rig = self::rig();
        rig.frame(0, far(&["a"]));
        assert!(!rig.frame(16, far(&["a", "b"])).asks);
        assert!(on_the_way().is_empty());
    }

    #[test]
    fn a_row_scrolled_away_stops_asking() {
        fn at<'a>(above: f32, names: &[&str]) -> Element<'a, ()> {
            column![space().height(above), moving(names)].into()
        }
        let mut rig = rig();
        rig.frame(0, at(0.0, &["a"]));
        rig.frame(16, at(0.0, &["a", "b"]));
        assert!(rig.frame(32, at(0.0, &["a", "b"])).asks);
        // The list leaves the window while the row is opening.
        rig.frame(48, at(HEIGHT + 100.0, &["a", "b"]));
        assert!(!rig.frame(64, at(HEIGHT + 100.0, &["a", "b"])).asks);
        assert!(on_the_way().is_empty());
    }

    #[test]
    fn a_row_taken_back_before_it_started_leaves_nothing() {
        let mut rig = rig();
        rig.frame(0, moving(&["a"]));
        rig.frame(16, moving(&["a", "b", "c"]));
        // `c` still waits its 28 ms: it has no place to close.
        rig.frame(32, moving(&["a", "b"]));
        run(&mut rig, 48, 1200, &["a", "b"]);
        assert_eq!(probe().rows.len(), 2);
    }

    #[test]
    fn a_row_taken_back_at_once_asks_for_nothing() {
        let mut rig = rig();
        rig.frame(0, moving(&["a"]));
        rig.send(moving(&["a", "b"]), &[Event::Mouse(mouse::Event::CursorLeft)]);
        let shot = rig.frame(16, moving(&["a"]));
        assert_eq!(probe().rows.len(), 1);
        assert!(!shot.asks);
    }

    #[test]
    fn a_change_long_after_a_taken_back_row_still_moves() {
        let mut rig = rig();
        let start = marker_top(&rig.frame(0, moving(&["a"])));
        // Added and taken back before a frame has moved anything.
        rig.frame(16, moving(&["a", "b"]));
        rig.frame(32, moving(&["a"]));
        rig.frame(5000, moving(&["a", "b"]));
        let mid = marker_top(&rig.frame(5064, moving(&["a", "b"])));
        assert!(mid > start && mid < marker_top(&fresh(&["a", "b"])), "{mid}");
    }

    #[test]
    fn rows_that_are_there_from_the_start_are_in_place_at_once() {
        // A draft the app already holds when its list is first shown.
        let names = numbered(370);
        let names = refs(&names);
        let mut rig = rig();
        let first = rig.frame(0, moving(&names));
        assert_eq!((on_the_way(), first.asks), (vec![], false));
        let places = probe().places;
        let later = rig.frame(200, moving(&names));
        assert_eq!(probe().places, places);
        assert!(later.pixels() == first.pixels(), "nothing moved");
    }

    #[test]
    fn rows_with_the_same_key_twice_do_not_panic() {
        let lists: [&[&str]; 6] =
            [&["a", "a"], &["a"], &["a", "a", "a"], &["b", "a", "b"], &[], &["a", "a"]];
        let mut rig = rig();
        let mut at = 0;
        for names in lists {
            // Some changes come half way through the one before.
            for _ in 0..3 {
                rig.frame(at, moving(names));
                at += 16;
            }
        }
        let shot = run(&mut rig, at, 1200, &["a", "a"]);
        assert_eq!(shot.pixels(), fresh(&["a", "a"]).pixels());
        assert_eq!(probe().rows.len(), 2);
    }

    #[test]
    fn unchanged_rows_are_not_shaped_again() {
        let names = numbered(1000);
        let all = refs(&names);
        let mut rig = rig();
        SHAPED.with(|count| count.set(0));
        rig.frame(0, moving(&all));
        let shaped = || SHAPED.with(std::cell::Cell::get);
        assert_eq!(shaped(), 2000);
        rig.frame(16, moving(&all));
        rig.send(moving(&all), &[Event::Mouse(mouse::Event::CursorLeft)]);
        rig.frame(32, moving(&all));
        assert_eq!(shaped(), 2000);
        let mut rows = days(&all);
        rows[3].cells[1].text = "2 commit".to_string();
        rig.frame(48, view_of(rows));
        assert_eq!(shaped(), 2002);
    }

    /// The draft list as iced widgets drew it before.
    fn old_days<'a>(names: &[&'static str]) -> Element<'a, ()> {
        if names.is_empty() {
            return sub_card(text(EMPTY).size(12).color(role::SECONDARY_LABEL));
        }
        grouped_list(names.iter().map(|name| {
            row![
                text(*name)
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(role::LABEL)
                    .width(Length::Fill),
                text("1 commit")
                    .font(theme::MONO_FONT)
                    .size(12)
                    .color(role::SECONDARY_LABEL),
            ]
            .spacing(8)
            .into()
        }))
    }

    const COMMITS: [(&str, &str, &str); 4] = [
        ("2026-01-10", "10:00:00", "chore: ngắn"),
        ("2026-01-11", "11:30:00", LONG),
        ("2026-01-12", "09:15:00", "chore: supercalifragilisticexpialidocious"),
        ("2026-01-13", "12:00:00", "修复：提交日志 🎉 コミット 한글"),
    ];

    fn commits<'a>() -> Element<'a, ()> {
        let rows = COMMITS
            .iter()
            .map(|(date, time, message)| Row {
                key: row_key(&[date, time]),
                cells: vec![
                    cell(date, role::LABEL, Length::Fixed(76.0), false),
                    cell(time, role::SECONDARY_LABEL, Length::Fixed(66.0), false),
                    cell(message, role::LABEL, Length::Fill, true),
                ],
                ticked: None,
            })
            .collect();
        under(list(rows, Look::Table))
    }

    /// The dry-run rows as iced widgets drew them before.
    fn old_commits<'a>() -> Element<'a, ()> {
        let mut list = column![].spacing(0).width(Length::Fill);
        for (index, (date, time, message)) in COMMITS.iter().enumerate() {
            if index > 0 {
                list = list.push(
                    container(space::Space::new().width(Length::Fill).height(1))
                        .width(Length::Fill)
                        .height(Length::Fixed(1.0))
                        .style(glass::hairline_style),
                );
            }
            list = list.push(
                container(
                    row![
                        text(*date)
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(role::LABEL)
                            .width(Length::Fixed(76.0)),
                        text(*time)
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(role::SECONDARY_LABEL)
                            .width(Length::Fixed(66.0)),
                        text(*message)
                            .font(theme::MONO_FONT)
                            .size(12)
                            .color(role::LABEL)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12])
                .width(Length::Fill),
            );
        }
        under(list)
    }

    #[test]
    fn at_rest_the_pixels_equal_the_old_list() {
        for width in [WIDTH, 288.0, 517.0] {
            // Tall enough for every row: outside a scrollable a text is cut at the window.
            let shot = |view: Element<'_, ()>| Rig::new(width, 2000.0).frame(0, view);
            for names in [&[][..], &["2026-01-10"], &["2026-01-10", "2026-01-11", "2026-01-12"]] {
                let old = shot(under(old_days(names)));
                assert_eq!(shot(moving(names)).pixels(), old.pixels(), "{width} {names:?}");
            }
            assert_eq!(shot(commits()).pixels(), shot(old_commits()).pixels(), "{width} table");
        }
    }

    #[test]
    fn the_empty_message_and_the_list_swap_through_a_fade() {
        for (from, to) in [(&[][..], &["a", "b"][..]), (&["a", "b"][..], &[][..])] {
            let (start, end) = (fresh(from), fresh(to));
            let mut rig = rig();
            rig.frame(0, moving(from));
            rig.frame(16, moving(to));
            rig.frame(32, moving(to));
            let mid = rig.frame(96, moving(to));
            assert_ne!(mid.pixels(), start.pixels());
            assert_ne!(mid.pixels(), end.pixels());
            let (a, b) = (marker_top(&start), marker_top(&end));
            assert!((a.min(b)..=a.max(b)).contains(&marker_top(&mid)), "no jump");
            let shot = run(&mut rig, 112, 1200, to);
            assert_eq!(shot.pixels(), end.pixels());
            assert!(!shot.asks);
        }
    }

    #[test]
    fn a_held_button_does_not_hold_the_list_back() {
        // Days are painted by dragging with the button held.
        let mut rig = rig();
        let start = marker_top(&rig.frame(0, moving(&["a"])));
        let down = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        rig.send(moving(&["a"]), &[down]);
        let shot = run(&mut rig, 16, 1200, &["a", "b"]);
        assert!(marker_top(&shot) > start);
        assert_eq!(shot.pixels(), fresh(&["a", "b"]).pixels());
    }

    #[test]
    fn a_resize_lands_on_the_end_state() {
        let mut rig = rig();
        rig.frame(0, moving(&["a"]));
        rig.frame(16, moving(&["a", "b"]));
        rig.size.width = 260.0;
        let shot = rig.frame(32, moving(&["a", "b"]));
        let mut fresh = Rig::new(260.0, HEIGHT);
        assert_eq!(shot.pixels(), fresh.frame(0, moving(&["a", "b"])).pixels());
        assert!(!shot.asks);
    }

    #[test]
    fn rest_asks_for_no_frame() {
        for names in [&[][..], &["a", "b"][..]] {
            let mut rig = rig();
            rig.frame(0, moving(names));
            assert!(!rig.frame(16, moving(names)).asks);
        }
    }

    /// Changes a list mid-way and at rest with `view`, and expects the end state at once.
    fn jumps(view: fn(&[&str]) -> Element<'static, ()>) {
        for (from, to) in [
            (&["a", "c"][..], &["a", "b", "c"][..]),
            (&["a", "b", "c"][..], &["a"][..]),
            (&["a"][..], &[][..]),
            (&[][..], &["a"][..]),
        ] {
            let expected = Rig::new(WIDTH, HEIGHT).frame(0, view(to));
            let mut rig = Rig::new(WIDTH, HEIGHT);
            rig.frame(0, view(from));
            let shot = rig.frame(16, view(to));
            assert_eq!(shot.pixels(), expected.pixels(), "{from:?} -> {to:?}");
            assert!(!shot.asks, "{from:?} -> {to:?}");
        }
    }

    #[test]
    fn reduced_motion_jumps() {
        motion::set_reduced_motion(true);
        jumps(moving);
        motion::set_reduced_motion(false);

        // Switched on in the middle of the way.
        let mut rig = rig();
        rig.frame(0, moving(&["a"]));
        rig.frame(16, moving(&["a", "b"]));
        rig.frame(32, moving(&["a", "b"]));
        motion::set_reduced_motion(true);
        let shot = rig.frame(48, moving(&["a", "b"]));
        motion::set_reduced_motion(false);
        assert_eq!(shot.pixels(), fresh(&["a", "b"]).pixels());
        assert!(!shot.asks);
    }

    #[test]
    fn software_renderer_jumps() {
        jumps(plain);
        // wgpu on a software adapter moves as little.
        motion::set_software_gpu(true);
        jumps(moving);
        motion::set_software_gpu(false);
    }

    #[test]
    fn ticks_counted_on_screen_run_down_what_is_seen() {
        // Only the first two ticks of the list are drawn so far.
        let view = |ticked: bool, on_screen: bool| -> Element<'static, ()> {
            let names = numbered(60);
            let mut rows = days(&refs(&names));
            if ticked {
                for (index, row) in rows.iter_mut().enumerate() {
                    row.ticked = Some(if index < 2 { 1.0 } else { 0.0 });
                }
            }
            let list = if on_screen {
                screen_ticked_list(rows, Look::Grouped)
            } else {
                moving_list(rows, Look::Grouped)
            };
            // Clear of the scrollbar, as the panels of the app are.
            scrollable(container(list).padding(iced::Padding::ZERO.right(16))).height(Length::Fill).into()
        };
        let scrolled = |ticked: bool, on_screen: bool| {
            let mut rig = rig();
            rig.frame(0, view(ticked, on_screen));
            rig.point(100.0, 100.0);
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -732.0 };
            rig.send(view(ticked, on_screen), &[Event::Mouse(mouse::Event::WheelScrolled { delta })]);
            rig.leave();
            rig.frame(16, view(ticked, on_screen)).pixels().to_vec()
        };
        let bare = scrolled(false, true);
        assert_ne!(scrolled(true, true), bare, "the rows now on top are ticked");
        assert_eq!(scrolled(true, false), bare, "by their place in the list they are not");
    }

    #[test]
    fn a_ticked_row_draws_its_tick_at_the_right_edge() {
        let with = |ticked: Option<f32>| {
            let mut rows = days(&["a"]);
            rows[0].ticked = ticked;
            rig().frame(0, under(list(rows, Look::Grouped).moving_in_software()))
        };
        let (none, started, done) = (with(None), with(Some(0.0)), with(Some(1.0)));
        assert_eq!(started.pixels(), none.pixels());
        let changed: Vec<u32> = (0..WIDTH as u32)
            .filter(|&x| (0..36).any(|y| done.pixel(x, y) != none.pixel(x, y)))
            .collect();
        assert!(!changed.is_empty());
        assert!(changed.iter().all(|&x| x >= WIDTH as u32 - 12), "{changed:?}");
    }
}
