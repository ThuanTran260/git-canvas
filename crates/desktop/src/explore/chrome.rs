//! The breadcrumb and the zoom bar.

use git_canvas_core::t;
use iced::widget::{button, container, row, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Theme};
use unicode_segmentation::UnicodeSegmentation;

use super::key::Key;
use super::tree::{Kind, Tree};
use crate::theme::{explore as palette, radii, role, type_scale, TextStyle};
use crate::widgets::pressable::{pressable, ButtonKind};

/// Most characters a breadcrumb step shows, as a reader counts them.
const CRUMB_CHARS: usize = 28;

/// What the buttons of the zoom bar send.
pub struct ZoomBarMessages<M> {
    pub back: M,
    pub zoom_out: M,
    pub zoom_in: M,
    pub fit: M,
}

/// The dark chip under anything that floats over the map.
pub fn chip_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::CHIP)),
        border: Border {
            color: role::GLASS_EDGE,
            width: 1.0,
            radius: radii::CONTROL.into(),
        },
        ..container::Style::default()
    }
}

/// Text in a style of the type scale.
pub(super) fn label<'a>(content: impl text::IntoFragment<'a>, style: TextStyle, color: Color) -> text::Text<'a> {
    text(content)
        .font(style.font)
        .size(style.size)
        .color(color)
}

/// A button over the map or in the list of chosen files: no fill at rest, darker under the
/// pointer. A lighter wash would take secondary and red text below 4.5:1.
pub(super) fn row_style(_theme: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hovered.then_some(Background::Color(role::INSET_FILL)),
        text_color: role::LABEL,
        border: Border {
            radius: radii::CONTROL.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

/// A button on a chip: no fill of its own until the pointer is on it.
fn chip_button<'a, M: Clone + 'a>(word: String, color: Color, on_press: Option<M>) -> Element<'a, M> {
    pressable(label(word, type_scale::CAPTION, color), ButtonKind::Row, on_press)
        .padding([4, 8])
        .style(row_style)
        .into()
}

/// `name` cut to [`CRUMB_CHARS`] with "…": at the end, or for a path at the start, because the
/// file name is what tells paths apart.
fn short(name: &str, path: bool) -> String {
    let mut parts = name.graphemes(true);
    if parts.clone().nth(CRUMB_CHARS).is_none() {
        name.to_string()
    } else if path {
        let start = parts.rev().take(CRUMB_CHARS - 1).map(str::len).sum::<usize>();
        format!("…{}", &name[name.len() - start..])
    } else {
        parts.by_ref().take(CRUMB_CHARS - 1).chain(std::iter::once("…")).collect()
    }
}

/// "Làm mới", on a chip of its own.
pub fn refresh_button<'a, M: Clone + 'a>(on_press: M) -> Element<'a, M> {
    let button = chip_button(t!("Làm mới", "Refresh").to_string(), role::LABEL, Some(on_press));
    container(button).padding(2).style(chip_style).into()
}

/// The way from the root to `selected`, each step a button to it. Only the root when nothing, or
/// something no longer in the tree, is selected. Wraps when the view is narrow.
pub fn breadcrumb<'a, M: Clone + 'a>(
    tree: &Tree,
    selected: Option<&Key>,
    on_go: fn(Key) -> M,
) -> Element<'a, M> {
    let mut path = selected.map(|key| tree.path(key)).unwrap_or_default();
    if path.is_empty() {
        path.push(0);
    }
    let mut steps = row![].spacing(2).align_y(Alignment::Center);
    for (place, &at) in path.iter().enumerate() {
        let node = &tree.nodes()[at];
        if place > 0 {
            steps = steps.push(label("›", type_scale::CAPTION, role::SECONDARY_LABEL));
        }
        let color = if place + 1 == path.len() {
            role::LABEL
        } else {
            role::SECONDARY_LABEL
        };
        steps = steps.push(chip_button(
            short(&node.title, node.kind == Kind::File),
            color,
            Some(on_go(node.key.clone())),
        ));
    }
    container(steps.wrap()).padding(2).style(chip_style).into()
}

/// "Quay lại", "−", the zoom in percent, "+" and "Vừa khung".
pub fn zoom_bar<'a, M: Clone + 'a>(
    percent: u32,
    can_go_back: bool,
    on: ZoomBarMessages<M>,
) -> Element<'a, M> {
    let back = if can_go_back {
        role::LABEL
    } else {
        role::TERTIARY_LABEL
    };
    let bar = row![
        chip_button(t!("Quay lại", "Back").to_string(), back, can_go_back.then_some(on.back)),
        chip_button("−".to_string(), role::LABEL, Some(on.zoom_out)),
        // Room for "300%", so the buttons stay put while the number changes.
        container(label(format!("{percent}%"), type_scale::CAPTION, role::LABEL))
            .center_x(Length::Fixed(44.0)),
        chip_button("+".to_string(), role::LABEL, Some(on.zoom_in)),
        chip_button(t!("Vừa khung", "Fit").to_string(), role::LABEL, Some(on.fit)),
    ]
    .spacing(2)
    .align_y(Alignment::Center);
    container(bar).padding(3).style(chip_style).into()
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, FixedOffset};
    use git_canvas_core::browse::{CommitEntry, History, RepoEntry, RepoId, Sha};
    use iced::{Element, Point, Rectangle, Size};

    use super::*;
    use crate::glass::{composite_over, contrast_ratio};
    use crate::theme::{explore as palette, role};
    use crate::ui_audit_tests::measure_and_audit;
    use crate::views::guide_zone::overlay_harness;

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Go(Key),
        Back,
        Out,
        In,
        Fit,
    }

    const SIZE: Size = Size::new(900.0, 200.0);

    fn bar<'a>(percent: u32, can_go_back: bool) -> Element<'a, Msg> {
        let on = ZoomBarMessages { back: Msg::Back, zoom_out: Msg::Out, zoom_in: Msg::In, fit: Msg::Fit };
        zoom_bar(percent, can_go_back, on)
    }

    fn texts(view: Element<'_, Msg>, size: Size) -> Vec<(Rectangle, String)> {
        crate::theme::register_bundled_fonts_for_test();
        overlay_harness::layout_with_texts(view, size).1
    }

    fn at(found: &[(Rectangle, String)], wanted: &str) -> Point {
        found
            .iter()
            .find(|(_, text)| text == wanted)
            .unwrap_or_else(|| panic!("missing {wanted:?} in {found:?}"))
            .0
            .center()
    }

    #[test]
    fn the_zoom_bar_shows_its_controls_in_order_and_each_answers() {
        let found = texts(bar(125, true), SIZE);
        let names: Vec<&str> = found.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(names, ["Quay lại", "−", "125%", "+", "Vừa khung"]);
        let points = ["Quay lại", "−", "125%", "+", "Vừa khung"].map(|name| at(&found, name));
        let hits = overlay_harness::click_each(bar(125, true), SIZE, points);
        assert_eq!(hits, [Msg::Back, Msg::Out, Msg::In, Msg::Fit], "the percent is not a button");
    }

    #[test]
    fn back_is_dead_with_nowhere_to_go() {
        let found = texts(bar(100, false), SIZE);
        let hits = overlay_harness::click_each(bar(100, false), SIZE, [at(&found, "Quay lại")]);
        assert!(hits.is_empty(), "{hits:?}");
    }

    #[test]
    fn a_long_name_is_cut_between_the_characters_a_reader_sees() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let names = family.repeat(40);
        assert_eq!(short(&names, false), format!("{}…", family.repeat(CRUMB_CHARS - 1)));
        assert_eq!(short(&names, true), format!("…{}", family.repeat(CRUMB_CHARS - 1)));
        // As many as fit stay whole, however many code points they are made of.
        let fits = "e\u{302}\u{301}".repeat(CRUMB_CHARS);
        assert_eq!(short(&fits, false), fits);
        assert_eq!(short(&fits, true), fits);
        assert_eq!(short("", true), "");
    }

    fn repo() -> RepoId {
        RepoId::parse("owner/repo").expect("valid repo")
    }

    fn sha() -> Sha {
        Sha::parse(&"a".repeat(40)).expect("valid sha")
    }

    fn tree(title: &str) -> Tree {
        let mut tree = Tree::new();
        tree.set_repos(vec![RepoEntry { id: repo(), private: false, url: String::new() }]);
        let at = DateTime::parse_from_rfc3339("2026-12-20T10:00:00Z").expect("date").to_utc();
        let commit = CommitEntry {
            sha: sha(),
            author: String::new(),
            parents: 1,
            title: title.to_string(),
            at,
            added: 1,
            removed: 0,
            ci: git_canvas_core::browse::Ci::None,
            url: String::new(),
        };
        let offset = FixedOffset::east_opt(0).expect("offset");
        tree.add_history(&repo(), History { commits: vec![commit], next: None }, true, offset);
        tree
    }

    fn crumbs<'a>(tree: &Tree, selected: Option<&Key>) -> Element<'a, Msg> {
        breadcrumb(tree, selected, Msg::Go)
    }

    fn words(found: &[(Rectangle, String)]) -> Vec<&str> {
        found.iter().map(|(_, text)| text.as_str()).filter(|text| *text != "›").collect()
    }

    #[test]
    fn the_breadcrumb_walks_from_the_root_to_the_selection_and_each_step_answers() {
        let tree = tree("Sửa lỗi đăng nhập");
        let commit = Key::Commit(repo(), sha());
        let found = texts(crumbs(&tree, Some(&commit)), SIZE);
        assert_eq!(words(&found), ["GitHub", "repo", "20/12/2026", "Sửa lỗi đăng nhập"]);
        let points = [at(&found, "GitHub"), at(&found, "Sửa lỗi đăng nhập")];
        let hits = overlay_harness::click_each(crumbs(&tree, Some(&commit)), SIZE, points);
        assert_eq!(hits, [Msg::Go(Key::Root), Msg::Go(commit)]);
    }

    #[test]
    fn with_nothing_or_an_unknown_key_selected_only_the_root_is_shown() {
        let tree = tree("x");
        let gone = Key::Commit(repo(), Sha::parse(&"b".repeat(40)).expect("sha"));
        for selected in [None, Some(&gone)] {
            assert_eq!(words(&texts(crumbs(&tree, selected), SIZE)), ["GitHub"]);
        }
    }

    #[test]
    fn long_names_are_cut_and_a_path_keeps_its_end() {
        assert_eq!(short("ngắn", false), "ngắn");
        let long = "đ".repeat(60);
        assert_eq!(short(&long, false), format!("{}…", "đ".repeat(CRUMB_CHARS - 1)));
        let path = format!("{}/draw.rs", "sâu/".repeat(20));
        let cut = short(&path, true);
        assert_eq!(cut.chars().count(), CRUMB_CHARS);
        assert!(cut.starts_with('…') && cut.ends_with("/draw.rs"), "{cut}");
    }

    #[test]
    fn a_narrow_breadcrumb_wraps_instead_of_leaving_the_view() {
        let tree = tree(&"Một tiêu đề rất dài 漢字 🎉 ".repeat(6));
        let commit = Key::Commit(repo(), sha());
        for width in [1120.0, 320.0, 240.0] {
            crate::theme::register_bundled_fonts_for_test();
            let size = Size::new(width, 400.0);
            let (_, _, violations) =
                measure_and_audit(crumbs(&tree, Some(&commit)), size, "breadcrumb");
            assert!(violations.is_empty(), "{violations:#?}");
        }
    }

    /// The map's brightest content must not take a chip's text below 4.5:1, at rest, under the
    /// pointer or pressed.
    #[test]
    fn text_on_the_chips_keeps_its_contrast_over_anything() {
        use iced::widget::button::Status;

        let chip = composite_over(palette::CHIP, iced::Color::WHITE);
        for status in [Status::Active, Status::Hovered, Status::Pressed] {
            let surface = match row_style(&crate::theme::dark_theme(), status).background {
                Some(iced::Background::Color(wash)) => composite_over(wash, chip),
                Some(iced::Background::Gradient(iced::Gradient::Linear(linear))) => linear
                    .stops
                    .iter()
                    .flatten()
                    .fold(chip, |_, stop| composite_over(stop.color, chip)),
                None => chip,
            };
            for colour in [role::LABEL, role::SECONDARY_LABEL] {
                let ratio = contrast_ratio(composite_over(colour, surface), surface);
                assert!(ratio >= 4.5, "{status:?} {colour:?}: {ratio}");
            }
        }
        let style = chip_style(&crate::theme::dark_theme());
        assert_eq!(style.background, Some(iced::Background::Color(palette::CHIP)));
    }
}
