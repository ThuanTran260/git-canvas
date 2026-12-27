//! The list of chosen files in the sidebar.

use git_canvas_core::{lang, t, tf};
use git_canvas_core::browse::Ci;
use iced::widget::{column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use super::chrome::{label, row_style};
use super::shaped::ShapedText;
use super::key::Key;
use crate::theme::{explore as palette, radii, role, type_scale, MONO_FONT};
use crate::views::shell_stage::SIDEBAR_W;
use crate::widgets::pressable::{pressable, ButtonKind};

/// The chosen files of one commit.
#[derive(Debug, Clone, PartialEq)]
pub struct ChosenGroup {
    pub title: String,
    /// SHA and date.
    pub meta: String,
    pub ci: Ci,
    pub rows: Vec<ChosenRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChosenRow {
    pub key: Key,
    pub name: String,
    pub added: u32,
    pub removed: u32,
    /// On a card of its own.
    pub pulled: bool,
}

const CI_DOT: f32 = 7.0;
const BAR_H: f32 = 4.0;

/// A rounded strip of one colour.
fn fill<'a, M: 'a>(width: Length, height: f32, color: Color) -> Element<'a, M> {
    container(space().width(Length::Fill).height(height))
        .width(width)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: radii::PILL.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

fn counts<'a, M: 'a>(added: u64, removed: u64) -> Element<'a, M> {
    let number = |word: String, color| label(word, type_scale::CAPTION2, color).wrapping(text::Wrapping::None);
    row![
        number(format!("+{added}"), palette::ADDED),
        number(format!("−{removed}"), palette::REMOVED),
    ]
    .spacing(6)
    .into()
}

/// The thousandths of the bar that are green and red; `None` when no line changed. A side that
/// has lines is always seen.
fn shares(added: u64, removed: u64) -> Option<(u16, u16)> {
    let total = u128::from(added) + u128::from(removed);
    if total == 0 {
        return None;
    }
    let mut green = (u128::from(added) * 1000 / total) as u16;
    if added > 0 {
        green = green.max(1);
    }
    if removed > 0 {
        green = green.min(999);
    }
    Some((green, 1000 - green))
}

fn change_bar<'a, M: 'a>(added: u64, removed: u64) -> Element<'a, M> {
    let Some((green, red)) = shares(added, removed) else {
        return fill(Length::Fill, BAR_H, role::SEPARATOR);
    };
    [(green, palette::ADDED), (red, palette::REMOVED)]
        .into_iter()
        .filter(|(share, _)| *share > 0)
        .fold(row![].spacing(2), |bar, (share, color)| {
            bar.push(fill(Length::FillPortion(share), BAR_H, color))
        })
        .into()
}

/// The width left to a file row: the sidebar less its padding, the list's and the row's own.
const ROW_W: f32 = SIDEBAR_W - 38.0;
/// Advance of one column of the mono face at the size of a file name.
const COLUMN_W: f32 = 7.2;

/// Columns `c` takes in the mono face; from the Hangul block up, most glyphs take two.
fn columns(c: char) -> usize {
    if c < '\u{1100}' {
        1
    } else {
        2
    }
}

/// `name`, or when it is wider than `room` columns its end behind "…": the file name is what
/// tells paths apart.
fn keep_end(name: &str, room: usize) -> String {
    if name.chars().map(columns).sum::<usize>() <= room {
        return name.to_string();
    }
    let mut left = room.saturating_sub(1);
    let start = name
        .char_indices()
        .rev()
        .take_while(|&(_, c)| {
            let fits = columns(c) <= left;
            left = if fits { left - columns(c) } else { 0 };
            fits
        })
        .last()
        .map_or(name.len(), |(at, _)| at);
    format!("…{}", &name[start..])
}

/// What a row shows of `name`, taken through the limit of the map's texts: all of it, or the end
/// of one too long for a line.
pub(super) fn row_name(texts: &ShapedText, name: &str) -> String {
    texts.listed(&keep_end(name, (ROW_W / COLUMN_W) as usize), MONO_FONT).to_string()
}

/// Whether a name can share a line with its mark and numbers. Widths are estimates on the
/// generous side.
fn fits_one_line(file: &ChosenRow) -> bool {
    let digits = |n: u32| n.checked_ilog10().unwrap_or(0) + 2;
    let numbers = (digits(file.added) + digits(file.removed)) as f32 * 7.0 + 6.0;
    let mark = if file.pulled { 46.0 } else { 0.0 };
    let name = file.name.chars().map(columns).sum::<usize>() as f32 * COLUMN_W;
    name + 6.0 + mark + numbers <= ROW_W
}

/// One line: name, mark, numbers. A name too long for that has a line of its own above them.
fn file_row<'a, M: Clone + 'a>(file: &ChosenRow, on_show: fn(Key) -> M) -> Element<'a, M> {
    let name = |shown: String| {
        label(shown, type_scale::CAPTION, role::LABEL)
            .font(MONO_FONT)
            .width(Length::Fill)
            .wrapping(text::Wrapping::None)
    };
    let mut rest = row![].spacing(6).align_y(Alignment::Center);
    if file.pulled {
        rest = rest.push(
            label(t!("đã tách", "own card"), type_scale::CAPTION2, role::LABEL).wrapping(text::Wrapping::None),
        );
    }
    rest = rest.push(counts(file.added.into(), file.removed.into()));
    let content: Element<'a, M> = if fits_one_line(file) {
        row![name(file.name.clone()), rest]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    } else {
        let room = (ROW_W / COLUMN_W) as usize;
        column![
            name(keep_end(&file.name, room)),
            row![space().width(Length::Fill), rest],
        ]
        .spacing(2)
        .into()
    };
    pressable(content, ButtonKind::Row, Some(on_show(file.key.clone())))
        .width(Length::Fill)
        .padding([4, 6])
        .style(row_style)
        .into()
}

fn commit_group<'a, M: Clone + 'a>(group: &ChosenGroup, on_show: fn(Key) -> M) -> Element<'a, M> {
    let ci = match group.ci {
        Ci::None => role::TERTIARY_LABEL,
        Ci::Running => role::WARNING,
        Ci::Passed => role::SUCCESS,
        Ci::Failed => role::DANGER,
    };
    let head = column![
        label(group.title.clone(), type_scale::CALLOUT, role::LABEL)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
        row![
            fill(Length::Fixed(CI_DOT), CI_DOT, ci),
            label(group.meta.clone(), type_scale::CAPTION2, role::SECONDARY_LABEL)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(2)
    .padding([0, 6]);
    group
        .rows
        .iter()
        .fold(column![head].spacing(2), |list, file| list.push(file_row(file, on_show)))
        .into()
}

/// The chosen files by commit under their totals; a click on one asks to show it. Says how to
/// choose when there is none. It does not scroll: the sidebar around it does.
pub fn chosen_list<'a, M: Clone + 'a>(
    groups: &[ChosenGroup],
    on_show: fn(Key) -> M,
) -> Element<'a, M> {
    let rows = || groups.iter().flat_map(|group| &group.rows);
    let chosen = rows().count();
    if chosen == 0 {
        return column![
            label(t!("Chưa chọn file", "No file selected"), type_scale::CALLOUT, role::LABEL),
            label(
                t!(
                    "Bấm một file trên bản đồ. Giữ Ctrl hoặc bấm ô vuông để chọn thêm.",
                    "Click a file on the map. Hold Ctrl or click its checkbox to add more."
                ),
                type_scale::CAPTION,
                role::SECONDARY_LABEL,
            )
            .width(Length::Fill),
        ]
        .spacing(4)
        .padding([0, 6])
        .width(Length::Fill)
        .into();
    }
    let added: u64 = rows().map(|file| u64::from(file.added)).sum();
    let removed: u64 = rows().map(|file| u64::from(file.removed)).sum();
    let totals = column![
        label(tf!("{chosen} file đang chọn"; "{} selected", lang::plural(chosen, "file")), type_scale::CALLOUT, role::LABEL),
        counts(added, removed),
        change_bar(added, removed),
    ]
    .spacing(4)
    .padding([0, 6]);
    groups
        .iter()
        .filter(|group| !group.rows.is_empty())
        .fold(column![totals].spacing(12), |list, group| list.push(commit_group(group, on_show)))
        // The scrollbar of the sidebar lies over the right edge.
        .padding(Padding {
            right: 6.0,
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use git_canvas_core::browse::{Ci, RepoId, Sha};
    use git_canvas_core::models::AuthMode;
    use git_canvas_core::workflow::{RepoVisibility, StepId, TargetRepoMeta};
    use iced::widget::{column, container};
    use iced::{Element, Length, Point, Rectangle, Size};

    use super::*;
    use crate::explore::chrome::{breadcrumb, zoom_bar, ZoomBarMessages};
    use crate::explore::minimap::minimap;
    use crate::explore::tree::Tree;
    use crate::glass::{composite_over, contrast_ratio, glass_panel};
    use crate::theme::role;
    use crate::ui_audit_tests::measure_and_audit;
    use crate::views::glass_gpu::SurfaceInput;
    use crate::views::guide_zone::overlay_harness;
    use crate::views::shell::{shell, ShellProps};
    use crate::views::shell_stage::SIDEBAR_W;
    use crate::views::sidebar::{sidebar, ExploreEntry, RepoChipTone, SidebarProps, StepGlyph, StepRow};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Show(Key),
        Other,
    }

    fn key(index: usize) -> Key {
        let repo = RepoId::parse("owner/repo").expect("repo");
        let sha = Sha::parse(&"c".repeat(40)).expect("sha");
        Key::File(repo, sha, format!("src/file-{index}.rs").into())
    }

    fn chosen(index: usize, pulled: bool) -> ChosenRow {
        ChosenRow {
            key: key(index),
            name: format!("src/file-{index}.rs"),
            added: 10 + index as u32,
            removed: index as u32,
            pulled,
        }
    }

    fn group(title: &str, rows: Vec<ChosenRow>) -> ChosenGroup {
        ChosenGroup { title: title.to_string(), meta: "abc1234 · 23/12/2026".to_string(), ci: Ci::Passed, rows }
    }

    fn texts(groups: &[ChosenGroup], size: Size) -> Vec<(Rectangle, String)> {
        crate::theme::register_bundled_fonts_for_test();
        overlay_harness::layout_with_texts(chosen_list(groups, Msg::Show), size).1
    }

    fn find<'t>(found: &'t [(Rectangle, String)], wanted: &str) -> &'t (Rectangle, String) {
        found
            .iter()
            .find(|(_, text)| text == wanted)
            .unwrap_or_else(|| panic!("missing {wanted:?} in {found:?}"))
    }

    const COLUMN: Size = Size::new(212.0, 700.0);

    #[test]
    fn nothing_chosen_says_how_to_choose() {
        for groups in [vec![], vec![group("Rỗng", vec![])]] {
            let found = texts(&groups, COLUMN);
            let words: Vec<&str> = found.iter().map(|(_, text)| text.as_str()).collect();
            assert_eq!(
                words,
                [
                    "Chưa chọn file",
                    "Bấm một file trên bản đồ. Giữ Ctrl hoặc bấm ô vuông để chọn thêm.",
                ]
            );
            assert!(found.iter().all(|(at, _)| at.x + at.width <= COLUMN.width));
        }
    }

    #[test]
    fn files_are_listed_by_commit_with_their_numbers_totals_and_pulled_mark() {
        let groups = [
            group("Sửa lỗi 漢字 🎉", vec![chosen(1, false), chosen(2, true)]),
            group("Thêm bản đồ", vec![chosen(3, false)]),
        ];
        let found = texts(&groups, COLUMN);
        find(&found, "3 file đang chọn");
        find(&found, "+36");
        find(&found, "−6");
        let first = find(&found, "Sửa lỗi 漢字 🎉").0;
        let second = find(&found, "Thêm bản đồ").0;
        let row = find(&found, "src/file-2.rs").0;
        assert!(first.y < row.y && row.y < second.y);
        find(&found, "abc1234 · 23/12/2026");
        find(&found, "+12");
        find(&found, "−2");
        let marks: Vec<Rectangle> =
            found.iter().filter(|(_, text)| text == "đã tách").map(|(at, _)| *at).collect();
        assert_eq!(marks.len(), 1, "only the pulled-out one");
        assert!((marks[0].center_y() - row.center_y()).abs() < row.height);
    }

    /// The width `name` takes on one line in a row's font.
    fn natural_width(name: &str) -> f32 {
        let line: Element<'_, Msg> = iced::widget::text(name)
            .font(crate::theme::MONO_FONT)
            .size(crate::theme::type_scale::CAPTION.size)
            .wrapping(iced::widget::text::Wrapping::None)
            .into();
        overlay_harness::layout(line, Size::new(10_000.0, 100.0)).bounds().width
    }

    #[test]
    fn a_long_path_takes_one_line_of_its_own_and_keeps_the_file_name() {
        let path = format!("{}/draw_the_map.rs", "very-deep-folder/".repeat(7).trim_end_matches('/'));
        assert!(path.len() >= 120, "{}", path.len());
        let wide = format!("{}/漢字漢字漢字漢字漢字.rs", "thư-mục/".repeat(14).trim_end_matches('/'));
        for (name, tail) in [(path, "/draw_the_map.rs"), (wide, "漢字.rs")] {
            let file = ChosenRow { name, added: 99_999, removed: 99_999, pulled: true, ..chosen(1, true) };
            let found = texts(&[group("A", vec![file])], COLUMN);
            let (at, shown) = found.iter().find(|(_, text)| text.ends_with(tail)).expect("the name");
            assert!(shown.starts_with('…'), "{shown}");
            assert!(at.height < 20.0, "one line: {at:?}");
            // The column, less the list's right padding and the row's own.
            assert!(natural_width(shown) <= COLUMN.width - 18.0, "{shown}: {}", natural_width(shown));
            for wanted in ["đã tách", "+99999", "−99999"] {
                // The last of each: the totals above show the same numbers.
                let mark = found.iter().rev().find(|(_, text)| text == wanted).expect(wanted).0;
                assert!(mark.y >= at.y + at.height - 0.5, "{wanted} under the name: {mark:?} {at:?}");
                assert!(mark.x + mark.width <= COLUMN.width - 6.0 && mark.height < 20.0, "{mark:?}");
            }
        }
    }

    #[test]
    fn a_click_on_a_file_asks_to_show_it() {
        let groups = [group("A", vec![chosen(1, false), chosen(2, false)])];
        let at = find(&texts(&groups, COLUMN), "src/file-2.rs").0.center();
        let hits = overlay_harness::click_each(chosen_list(&groups, Msg::Show), COLUMN, [at]);
        assert_eq!(hits, [Msg::Show(key(2))]);
    }

    #[test]
    fn the_bar_splits_by_added_and_removed_and_copes_with_none() {
        assert_eq!(shares(0, 0), None);
        assert_eq!(shares(3, 1), Some((750, 250)));
        assert_eq!(shares(5, 0), Some((1000, 0)));
        assert_eq!(shares(u64::MAX / 2, 1), Some((999, 1)), "a sliver is still seen");
    }

    #[test]
    fn the_numbers_keep_their_contrast_on_the_panel_and_under_the_pointer() {
        // The panel's glass at its lightest, over the base of the wallpaper.
        let panel = composite_over(role::GLASS_FILL_TOP, role::BACKDROP_BASE);
        let hovered = row_style(&crate::theme::dark_theme(), iced::widget::button::Status::Hovered);
        let Some(iced::Background::Color(wash)) = hovered.background else {
            panic!("a hovered row has a wash");
        };
        for surface in [panel, composite_over(wash, panel)] {
            for colour in [role::LABEL, palette::ADDED, palette::REMOVED] {
                let ratio = contrast_ratio(composite_over(colour, surface), surface);
                assert!(ratio >= 4.5, "{colour:?}: {ratio}");
            }
        }
        let ratio = contrast_ratio(composite_over(role::SECONDARY_LABEL, panel), panel);
        assert!(ratio >= 4.5, "the commit line and the hint: {ratio}");
    }

    fn props(groups: &[ChosenGroup]) -> SidebarProps<'static, Msg> {
        let row = |id: StepId| StepRow { id, label: "Bước", glyph: StepGlyph::Number(id.as_u8()), trailing: None };
        SidebarProps {
            auth_mode: AuthMode::Gh,
            account: None,
            synced_user: None,
            avatar_handle: None,
            target_meta: TargetRepoMeta {
                visibility: RepoVisibility::Public,
                github_web_url: None,
                display_remote: Some("owner/card-repo".to_string()),
                repo_parent_path: None,
                repo_leaf_name: None,
            },
            is_git_repo: true,
            repo_chip_tone: RepoChipTone::Ready,
            ahead_count: 2,
            branch: Some("main"),
            selected_step_id: StepId::Paint,
            active_drawer: None,
            is_syncing: false,
            spinner_phase: 0.0,
            reduced_motion: true,
            interactive_chips: true,
            on_toggle_drawer: |_| Msg::Other,
            on_select_step: |_| Msg::Other,
            on_set_language: |_| Msg::Other,
            update: None,
            steps: StepId::all().map(row),
            handover: None,
            explore: ExploreEntry {
                selected: true,
                on_select: Msg::Other,
                below: Some(chosen_list(groups, Msg::Show)),
            },
        }
    }

    /// The Explore screen with any names in the sidebar.
    fn screen<'a>(groups: &[ChosenGroup], tree: &Tree, rects: &'a [Option<Rectangle>]) -> Element<'a, Msg> {
        let commit = tree.nodes().iter().rfind(|node| node.children.is_empty()).map(|node| &node.key);
        let zoom = ZoomBarMessages { back: Msg::Other, zoom_out: Msg::Other, zoom_in: Msg::Other, fit: Msg::Other };
        let seen = Rectangle::new(Point::ORIGIN, Size::new(800.0, 600.0));
        let main = column![
            breadcrumb(tree, commit, Msg::Show),
            container(iced::widget::space()).height(Length::Fill),
            zoom_bar(8, false, zoom),
            minimap(move || (rects.to_vec(), seen), |_| Msg::Other),
        ];
        shell(ShellProps {
            sidebar: glass_panel(sidebar(props(groups))),
            rail: iced::widget::space().into(),
            steps: None,
            map: Some(glass_panel(main)),
            stage: 1.0,
            exploring: true,
            scale: 1.0,
            surface: SurfaceInput::STILL,
        })
    }

    #[test]
    fn thirty_files_scroll_inside_the_sidebar_and_nothing_leaves_the_window() {
        crate::theme::register_bundled_fonts_for_test();
        let groups = [
            group(&"Một tiêu đề commit rất dài 漢字 🎉 ".repeat(4), (0..15).map(|i| chosen(i, i == 3)).collect()),
            group("x", (15..30).map(|i| chosen(i, false)).collect()),
        ];
        let tree = crate::explore::sample::sample(120).0;
        let rects = crate::explore::layout::layout(&tree);
        for size in [Size::new(1120.0, 720.0), Size::new(1360.0, 860.0), Size::new(1900.0, 980.0)] {
            let (node, found, violations) =
                measure_and_audit(screen(&groups, &tree, &rects), size, "explore");
            assert!(violations.is_empty(), "{violations:#?}");
            assert_eq!(node.children()[0].bounds().width, SIDEBAR_W);
            assert!(
                found.scrollables.iter().any(|(shown, all)| shown.width <= SIDEBAR_W && all.height > shown.height),
                "the list scrolls: {:?}",
                found.scrollables
            );
            let card = find(&found.texts, "owner/card-repo").0;
            assert!(card.y + card.height <= size.height - 12.0, "the repo card stays: {card:?}");
            for (at, text) in &found.texts {
                assert!(at.x >= 0.0 && at.x + at.width <= size.width, "{text:?} {at:?}");
            }
        }
    }
}
