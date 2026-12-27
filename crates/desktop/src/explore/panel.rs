//! What Explore puts on screen: the map with its controls, the panel without an account, and
//! the chosen files for the sidebar.

use git_canvas_core::t;
use std::collections::HashMap;

use git_canvas_core::browse::Ci;
use iced::widget::{column, container, opaque, row, space, Stack};
use iced::{Alignment, Element, Length, Point, Rectangle};

use super::chrome::{breadcrumb, label, refresh_button, zoom_bar, ZoomBarMessages};
use super::key::Key;
use super::map::map;
use super::minimap::minimap;
use super::side::{chosen_list, row_name, ChosenGroup, ChosenRow};
use super::state::Command;
use super::{Explore, Message};
use crate::theme::{role, type_scale};
use crate::widgets::pressable::{pressable, ButtonKind};

/// Space between the edge of the map and what stands over it.
const INSET: f32 = 12.0;
/// The words of the panel without an account wrap at this width.
const GATE_W: f32 = 380.0;

/// What the view needs to know of the app.
pub struct ViewProps<M> {
    /// Every change is immediate.
    pub still: bool,
    /// Nothing that takes the keys first is open.
    pub awake: bool,
    /// Signed in through `gh`, whatever source the app uses now.
    pub has_account: bool,
    pub on_sign_in: M,
    pub wrap: fn(Message) -> M,
}

impl Explore {
    pub fn view<'a, M: Clone + 'a>(&'a self, props: ViewProps<M>) -> Element<'a, M> {
        if self.login.is_none() {
            return gate(props.has_account, props.on_sign_in);
        }
        // The controls keep their place over the map, so the map keeps its widget state.
        let controls = if self.state.borrow().cards.filled().is_some() {
            space().into()
        } else {
            self.controls()
        };
        let slow = self.still_in_software;
        let map = map(&self.tree, &self.state, self, props.still, slow, props.awake);
        let screen = Stack::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(map.map(Message::Map))
            .push(controls);
        Element::from(screen).map(props.wrap)
    }

    /// Way, refresh, overview and zoom. Each is `opaque`, so the map does not see the pointer
    /// through it.
    fn controls(&self) -> Element<'_, Message> {
        let state = self.state.borrow();
        let way = breadcrumb(&self.tree, state.selected.as_ref(), Message::Show);
        let zoom = zoom_bar(
            (state.scale() * 100.0).round() as u32,
            state.can_go_back(),
            ZoomBarMessages {
                back: Message::Command(Command::Back),
                zoom_out: Message::Command(Command::ZoomOut),
                zoom_in: Message::Command(Command::ZoomIn),
                fit: Message::Command(Command::Fit),
            },
        );
        // Read when it is drawn: the map moves without a new view.
        let world = || {
            let state = self.state.borrow();
            (state.layout().to_vec(), state.seen())
        };
        let overview = minimap(world, |at| Message::Command(Command::Centre(at)));
        column![
            row![
                container(opaque(way)).width(Length::Fill),
                opaque(refresh_button(Message::Refresh)),
            ]
            .spacing(INSET),
            space().height(Length::Fill),
            opaque(overview),
            opaque(zoom),
        ]
        .spacing(8)
        .padding(INSET)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// The list of chosen files; nothing without an account, where there is none to choose.
    pub fn chosen<'a, M: Clone + 'a>(&self, wrap: fn(Message) -> M) -> Option<Element<'a, M>> {
        self.login.as_ref()?;
        Some(chosen_list(&self.chosen_groups(), Message::Show).map(wrap))
    }

    /// The chosen items by commit, in the order they are on the cards. All words come from the
    /// tree or from a card, which have made them safe to draw.
    pub(super) fn chosen_groups(&self) -> Vec<ChosenGroup> {
        let state = self.state.borrow();
        let mut groups: Vec<ChosenGroup> = Vec::new();
        let mut places: HashMap<Key, usize> = HashMap::new();
        for card in state.cards.all() {
            // By key, as a commit can have thousands of files.
            let slots = state.bodies.get(card.id).into_iter().flat_map(|body| &body.slots);
            let sources: HashMap<&Key, _> = slots.map(|slot| (&slot.key, &slot.source)).collect();
            for section in &card.sections {
                let Some(commit) = section.key.commit() else { continue };
                let at = *places.entry(commit).or_insert_with_key(|commit| {
                    groups.push(self.group(commit));
                    groups.len() - 1
                });
                let source = sources.get(&section.key);
                let node = self.tree.get(&section.key);
                // A reload can take away a node whose text is still on its card.
                let name = node
                    .map(|node| node.title.clone())
                    .or_else(|| source.map(|source| source.title.clone()));
                let (added, removed) = node
                    .map(|node| (node.added, node.removed))
                    .or_else(|| source.map(|source| (source.added, source.removed)))
                    .unwrap_or_default();
                groups[at].rows.push(ChosenRow {
                    key: section.key.clone(),
                    name: row_name(&state.texts, &name.unwrap_or_default()),
                    added,
                    removed,
                    pulled: !card.shared,
                });
            }
        }
        groups
    }

    /// The head of a commit's group.
    fn group(&self, commit: &Key) -> ChosenGroup {
        let sha = match commit {
            Key::Commit(_, sha) => sha.short(),
            _ => "",
        };
        let node = self.tree.get(commit);
        let day = node.and_then(|node| node.parent).map(|day| &self.tree.nodes()[day].title);
        let title = node.map_or("Commit", |node| &node.title);
        let font = type_scale::CALLOUT.font;
        ChosenGroup {
            title: self.state.borrow().texts.listed(title, font).to_string(),
            meta: day.map_or(sha.to_string(), |day| format!("{sha} · {day}")),
            ci: node.map_or(Ci::None, |node| node.ci),
            rows: Vec::new(),
        }
    }
}

/// Stands in for the map without an account to read with.
fn gate<'a, M: Clone + 'a>(has_account: bool, on_sign_in: M) -> Element<'a, M> {
    let (title, why, action) = if has_account {
        (
            t!("Khám phá cần nguồn GitHub CLI", "Explore needs the GitHub CLI source"),
            t!(
                "Bản đồ repo chỉ đọc được qua tài khoản gh. Chế độ Public và PAT chưa dùng được ở đây. \
             Hãy chọn lại GitHub CLI ở bước Đồng bộ GitHub.",
                "The repo map is read through your gh account only. Public and PAT do not work here yet. Choose GitHub CLI again in the Sync GitHub step."
            ),
            t!("Chọn nguồn dữ liệu", "Choose the source"),
        )
    } else {
        (
            t!(
                "Khám phá cần đăng nhập GitHub CLI",
                "Explore needs you to sign in to GitHub CLI"
            ),
            t!(
                "Bản đồ repo, commit và pull request được đọc qua tài khoản gh của bạn. \
             Hãy đăng nhập ở bước Đồng bộ GitHub rồi quay lại đây.",
                "The map of repos, commits and pull requests is read through your gh account. Sign in at the Sync GitHub step, then come back."
            ),
            t!("Mở bước đăng nhập", "Open the sign-in step"),
        )
    };
    let words = column![
        label(title, type_scale::HEADLINE, role::LABEL),
        label(why, type_scale::BODY, role::SECONDARY_LABEL).center().width(Length::Fill),
        pressable(
            label(action, type_scale::CALLOUT, role::LABEL),
            ButtonKind::Primary,
            Some(on_sign_in),
        )
        .padding([8, 16]),
    ]
    .spacing(12)
    .align_x(Alignment::Center)
    .max_width(GATE_W);
    container(words).center(Length::Fill).padding(INSET).into()
}

impl super::state::MapState {
    /// The part of the world on screen.
    pub(super) fn seen(&self) -> Rectangle {
        let corner = self.camera.to_world(Point::ORIGIN);
        Rectangle::new(corner, self.view() * (1.0 / self.scale()))
    }
}
