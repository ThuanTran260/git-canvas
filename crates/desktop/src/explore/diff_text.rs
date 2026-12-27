//! Pairing, marking and wrapping the lines of a diff.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

#[cfg(test)]
use git_canvas_core::browse::FileDiff;
use git_canvas_core::browse::{Line, LineKind};
use iced::advanced::text::{self, Paragraph as _};
use iced::{alignment, Pixels, Size};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::MONO_FONT;

/// The room a column has when it is given none.
const MIN_ROOM: f32 = 8.0;
/// The line-number columns are at least this many characters wide.
const MIN_DIGITS: usize = 4;
/// Characters are measured at this size, large enough that hinting does not show.
const MEASURE_SIZE: f32 = 100.0;
/// What rounding may add to a sum of advances.
const SLACK: f32 = 1e-3;

/// Most widths of clusters that are kept. A comment has fewer characters than this.
const MOST_WIDTHS: usize = 65_536;
/// Measuring a cluster that no font has takes about a millisecond, and one of thousands of marks
/// fifty times that, on the thread of the window. So one run of the app measures new clusters only
/// until this much time has gone into it. A number of clusters would not bound that time.
const MEASURING_TIME: Duration = Duration::from_millis(500);
/// The advances of a cluster that is not measured: a little wider than an emoji, so that a line
/// stays in its card.
const UNMEASURED: f32 = 2.5;

/// The widths known so far, and the time that measuring them has taken.
#[derive(Default)]
struct Widths(HashMap<Box<str>, f32>, Duration);

thread_local! {
    /// Of the thread that draws: the app has one, and each test has its own.
    static MEASURED: RefCell<Widths> = Default::default();
}

impl Widths {
    /// The width of `key`. A new one is measured until [`MEASURING_TIME`] is used up, and always
    /// when it stands for a `block` of characters. Either way it is kept, so that the next layout
    /// gives the same rows and costs nothing. `measure` gives the width and the time it took.
    fn of(&mut self, key: &str, block: bool, measure: impl FnOnce(&str) -> (f32, Duration)) -> f32 {
        if let Some(&wide) = self.0.get(key) {
            return wide;
        }
        let wide = if block {
            measure(key).0
        } else if self.1 < MEASURING_TIME {
            let (wide, took) = measure(key);
            self.1 += took;
            wide
        } else {
            UNMEASURED
        };
        self.keep(key, wide);
        wide
    }

    fn keep(&mut self, cluster: &str, wide: f32) {
        if self.0.len() >= MOST_WIDTHS {
            // Starting over costs a few measurements; what is on screen is wrapped already.
            self.0.clear();
        }
        self.0.insert(cluster.into(), wide);
    }
}

/// Width of one cluster as it is drawn, in advances of one [`MONO_FONT`] character. Fallback
/// fonts differ between PCs, so what the bundled font does not cover is measured, and kept.
fn cluster_width(cluster: &str) -> f32 {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else { return 0.0 };
    let (mut key, mut block) = (cluster, false);
    if chars.next().is_none() {
        // ASCII, Latin and Vietnamese are all in the font, one advance each.
        if matches!(first, '\0'..='\u{ac}' | '\u{ae}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' | '₫')
        {
            return 1.0;
        }
        // Every ideograph or syllable of a block is as wide as the next one.
        match first {
            '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}' => {
                (key, block) = ("中", true);
            }
            '\u{ac00}'..='\u{d7a3}' => (key, block) = ("한", true),
            _ => {}
        }
    }
    MEASURED.with_borrow_mut(|widths| widths.of(key, block, timed))
}

/// [`measure`], with the time it took.
fn timed(content: &str) -> (f32, Duration) {
    let start = Instant::now();
    let wide = measure(content);
    let took = start.elapsed();
    // A test gives the cost, so that a busy PC does not change what it sees.
    #[cfg(test)]
    let took = tests::COST.get().unwrap_or(took);
    (wide, took)
}

/// What iced's text shaping gives for `content`, in advances of "0".
fn measure(content: &str) -> f32 {
    // Tests have no app to load the bundled fonts.
    #[cfg(test)]
    crate::theme::register_bundled_fonts_for_test();

    let wide = |content: &str| {
        <iced::Renderer as text::Renderer>::Paragraph::with_text(text::Text {
            content,
            bounds: Size::INFINITE,
            size: Pixels(MEASURE_SIZE),
            line_height: text::LineHeight::default(),
            font: MONO_FONT,
            align_x: text::Alignment::Left,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        })
        .min_width()
    };
    wide(content) / wide("0")
}

/// The clusters of `text` with their byte offsets: extended grapheme clusters, which are never
/// split.
fn clusters(text: &str) -> impl Iterator<Item = (usize, &str)> {
    // In ASCII every byte is one (the data layer leaves no "\r\n" in a line).
    let ascii = text.is_ascii();
    let bytes = ascii.then(|| (0..text.len()).map(|at| (at, &text[at..at + 1])));
    let others = (!ascii).then(|| text.grapheme_indices(true));
    bytes.into_iter().flatten().chain(others.into_iter().flatten())
}

/// Width of `text` in character advances: where a mark or a piece of a line starts and ends.
pub fn width(text: &str) -> f32 {
    clusters(text).map(|(_, cluster)| cluster_width(cluster)).sum()
}

/// The rows of the two-column view, as line indices for the left and the right side: a run of
/// removed lines stands beside the run of added lines that follows it. The "no newline" note of
/// either run comes after both.
fn pair(lines: &[Line]) -> Vec<(Option<usize>, Option<usize>)> {
    let kind = |at: usize| lines.get(at).map(|line| line.kind);
    let run = |from: usize, wanted| (from..).take_while(|&at| kind(at) == Some(wanted)).count();
    let note = |at: usize| (kind(at) == Some(LineKind::Note)).then_some(at);
    let mut rows = Vec::with_capacity(lines.len());
    let mut at = 0;
    while at < lines.len() {
        if !matches!(lines[at].kind, LineKind::Remove | LineKind::Add) {
            rows.push((Some(at), Some(at)));
            at += 1;
            continue;
        }
        let removed = at..at + run(at, LineKind::Remove);
        let old_note = note(removed.end).filter(|_| !removed.is_empty());
        let from = removed.end + usize::from(old_note.is_some());
        let added = from..from + run(from, LineKind::Add);
        let new_note = note(added.end).filter(|_| !added.is_empty());
        for row in 0..removed.len().max(added.len()) {
            rows.push((removed.clone().nth(row), added.clone().nth(row)));
        }
        if old_note.is_some() || new_note.is_some() {
            rows.push((old_note, new_note));
        }
        at = added.end + usize::from(new_note.is_some());
    }
    rows
}

/// The changed bytes of a removed line and of the added line beside it, when most of the
/// shorter one, without its indent, is still in the other. Sharing only brackets or punctuation
/// does not count. A side with nothing of its own has no mark.
fn changed(old: &str, new: &str) -> [Option<Range<usize>>; 2] {
    fn split(text: &str) -> (usize, Vec<&str>) {
        let code = text.trim_start();
        (text.len() - code.len(), clusters(code).map(|(_, cluster)| cluster).collect())
    }
    let ((old_indent, a), (new_indent, b)) = (split(old), split(new));
    let shortest = a.len().min(b.len());
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    let end = end.min(shortest - start);
    let mut shared = a[..start].iter().chain(&a[a.len() - end..]);
    let words = shared.any(|cluster| cluster.chars().any(char::is_alphanumeric));
    if !words || (start + end) * 2 < shortest {
        return [None, None];
    }
    let bytes = |parts: &[&str]| parts.iter().map(|part| part.len()).sum::<usize>();
    [(old, old_indent, &a), (new, new_indent, &b)].map(|(text, indent, parts)| {
        let from = indent + bytes(&parts[..start]);
        let to = text.len() - bytes(&parts[parts.len() - end..]);
        (from < to).then_some(from..to)
    })
}

/// A file's patch with what drawing it needs, worked out once.
pub struct DiffText {
    lines: Vec<Line>,
    pairs: Vec<(Option<usize>, Option<usize>)>,
    marks: Vec<Option<Range<usize>>>,
    digits: usize,
}

/// Without the lines: they are private code.
impl std::fmt::Debug for DiffText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DiffText({} lines)", self.lines.len())
    }
}

impl DiffText {
    /// A file without a patch has no lines.
    #[cfg(test)]
    pub fn new(file: &FileDiff) -> Self {
        Self::from_lines(file.lines.clone().unwrap_or_default())
    }

    /// The marks of changed words are bytes of these lines.
    pub fn from_lines(lines: Vec<Line>) -> Self {
        let pairs = pair(&lines);
        let mut marks = vec![None; lines.len()];
        for &(left, right) in &pairs {
            let (Some(left), Some(right)) = (left, right) else { continue };
            if lines[left].kind == LineKind::Remove && lines[right].kind == LineKind::Add {
                let [old, new] = changed(&lines[left].text, &lines[right].text);
                marks[left] = old;
                marks[right] = new;
            }
        }
        let largest = lines.iter().flat_map(|line| [line.old, line.new]).flatten().max();
        let digits = largest.and_then(u32::checked_ilog10).map_or(0, |log| log as usize + 1);
        Self { lines, pairs, marks, digits: digits.max(MIN_DIGITS) }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The bytes of a line's `text` to mark as changed.
    pub fn mark(&self, line: usize) -> Option<Range<usize>> {
        self.marks.get(line)?.clone()
    }

    /// How many characters a line number takes.
    pub fn number_chars(&self) -> usize {
        self.digits
    }
}

/// The room for code, without numbers and signs, in character advances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub two: bool,
    /// Of the left column, or of the only one.
    pub left: f32,
    /// Of the right column; unused with one.
    pub right: f32,
}

/// One row of the view, which is as many text rows high as its longest wrapped side.
///
/// With one column there is a row per line, in `left`, and `right` is `None`. With two, `left`
/// is the old side and `right` the new one; a context or hunk line, or a note after context, is
/// in both. A hunk line is drawn once across both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// Index into [`DiffText::lines`].
    pub left: Option<usize>,
    pub right: Option<usize>,
    /// Text rows above this row.
    pub top: usize,
    /// Text rows of this row, at least 1.
    pub height: usize,
}

/// What one text row shows of a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// Of the line's `text`. The pieces of a line follow each other and make it whole; spaces
    /// at the end of a piece may reach past the room.
    pub bytes: Range<usize>,
    /// Character advances to leave empty before `bytes`: 0 for the first piece, whose own
    /// leading spaces are in `bytes`, and the line's indent, at most half the room, for the rest.
    pub indent: f32,
}

/// Cuts `line` into pieces no wider than `room`: after a space or punctuation and around CJK
/// characters, or anywhere in a word that is longer than a row.
fn wrap(line: &str, room: f32, mut piece: impl FnMut(Range<usize>, f32)) {
    if line.len() as f32 <= room && line.is_ascii() {
        return piece(0..line.len(), 0.0);
    }
    let leading: f32 = clusters(line)
        .take_while(|(_, cluster)| cluster.starts_with(char::is_whitespace))
        .map(|(_, cluster)| cluster_width(cluster))
        .sum();
    let hanging = leading.min(room / 2.0);
    let (mut start, mut used, mut indent) = (0, 0.0_f32, 0.0);
    // Where the current piece may end, and the width up to there.
    let mut breakable: Option<(usize, f32)> = None;
    // The leading indent offers no break, which would leave a row of spaces; only an indent as
    // wide as the room fills one.
    let mut word_seen = false;
    for (at, cluster) in clusters(line) {
        let space = cluster.starts_with(char::is_whitespace);
        let cjk = cluster.starts_with(|c| {
            matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}'
                | '\u{ff00}'..='\u{ff60}' | '\u{20000}'..='\u{3ffff}')
        });
        let wide = cluster_width(cluster);
        if cjk && word_seen && at > start {
            breakable = Some((at, used));
        }
        // Spaces may hang past the end.
        if !space && at > start && used + wide > room - indent + SLACK {
            let (end, before) = breakable.take().unwrap_or((at, used));
            piece(start..end, indent);
            (start, used, indent) = (end, used - before, hanging);
            // What moved down may leave no room for this one.
            if at > start && used + wide > room - indent + SLACK {
                piece(start..at, indent);
                (start, used) = (at, 0.0);
            }
        }
        used += wide;
        word_seen |= !space;
        let punctuation = cluster.starts_with(|c: char| c.is_ascii_punctuation());
        if word_seen && (space || punctuation || cjk) {
            breakable = Some((at + cluster.len(), used));
        }
    }
    piece(start..line.len(), indent);
}

fn rows_of(line: &str, room: f32) -> usize {
    let mut rows = 0;
    wrap(line, room, |_, _| rows += 1);
    rows
}

/// A diff cut into rows for the room it has.
#[derive(Debug)]
pub struct Wrapped {
    columns: Columns,
    rows: Vec<Row>,
    /// Per line, the row it is in.
    line_rows: Vec<usize>,
}

impl Wrapped {
    /// A room of 0 or less counts as 8 characters.
    pub fn new(text: &DiffText, columns: Columns) -> Self {
        if columns.two {
            Self::cut(text, columns, text.pairs.iter().copied(), usize::MAX)
        } else {
            let one_each = (0..text.lines.len()).map(|line| (Some(line), None));
            Self::cut(text, columns, one_each, usize::MAX)
        }
    }

    /// Only the rows from the one that holds `line` on, until they are `rows` text rows high:
    /// what a frame needs while it is dragged. Their tops start at 0, and `row_of_line` knows
    /// only their lines.
    pub fn window(text: &DiffText, columns: Columns, line: usize, rows: f32) -> Self {
        let rows = rows.max(0.0).ceil() as usize;
        if columns.two {
            let holds = |&(left, right): &(Option<usize>, Option<usize>)| {
                left == Some(line) || right == Some(line)
            };
            let from = text.pairs.iter().position(holds).unwrap_or(text.pairs.len());
            Self::cut(text, columns, text.pairs[from..].iter().copied(), rows)
        } else {
            let rest = (line.min(text.lines.len())..text.lines.len()).map(|line| (Some(line), None));
            Self::cut(text, columns, rest, rows)
        }
    }

    /// Only the last rows, until they are `rows` text rows high: what a frame at the end of the
    /// content needs while it is dragged. Tops and `row_of_line` are as in [`Self::window`].
    pub fn tail(text: &DiffText, columns: Columns, rows: f32) -> Self {
        let rows = rows.max(0.0).ceil() as usize;
        if columns.two {
            let back = text.pairs.iter().rev().copied();
            let from = text.pairs.len() - Self::cut(text, columns, back, rows).rows.len();
            Self::cut(text, columns, text.pairs[from..].iter().copied(), usize::MAX)
        } else {
            let one_each = |line| (Some(line), None);
            let back = (0..text.lines.len()).rev().map(one_each);
            let from = text.lines.len() - Self::cut(text, columns, back, rows).rows.len();
            Self::cut(text, columns, (from..text.lines.len()).map(one_each), usize::MAX)
        }
    }

    /// Cuts the rows of `sides` until they are `enough` text rows high.
    fn cut(
        text: &DiffText,
        columns: Columns,
        sides: impl Iterator<Item = (Option<usize>, Option<usize>)>,
        enough: usize,
    ) -> Self {
        let room = |room: f32| if room > 0.0 { room } else { MIN_ROOM };
        let columns = Columns { left: room(columns.left), right: room(columns.right), ..columns };
        let mut wrapped =
            Self { columns, rows: Vec::new(), line_rows: vec![0; text.lines.len()] };
        let mut top = 0;
        for (left, right) in sides {
            if top >= enough {
                break;
            }
            let tall = |line: Option<usize>, on_right| {
                line.map_or(0, |line| {
                    let room = wrapped.room(&text.lines[line], on_right);
                    rows_of(&text.lines[line].text, room)
                })
            };
            let height = tall(left, false).max(tall(right, true));
            for line in [left, right].into_iter().flatten() {
                wrapped.line_rows[line] = wrapped.rows.len();
            }
            wrapped.rows.push(Row { left, right, top, height });
            top += height;
        }
        wrapped
    }

    fn room(&self, line: &Line, right: bool) -> f32 {
        let Columns { two, left, right: other } = self.columns;
        if !two {
            left
        } else if line.kind == LineKind::Hunk {
            left + other
        } else if right {
            other
        } else {
            left
        }
    }

    /// In text rows.
    pub fn height(&self) -> usize {
        self.rows.last().map_or(0, |row| row.top + row.height)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The rows that show between `from` and `to`, in text rows from the top, a part of a row
    /// included.
    pub fn visible(&self, from: f32, to: f32) -> Range<usize> {
        let start = self.rows.partition_point(|row| (row.top + row.height) as f32 <= from);
        let end = self.rows.partition_point(|row| (row.top as f32) < to);
        if to > from {
            start..end.max(start)
        } else {
            start..start
        }
    }

    /// The text rows of `line`, a line of the `text` this was made from. `right` asks for the
    /// new side of two columns; it makes no difference to a hunk line or with one column.
    pub fn pieces(&self, text: &DiffText, line: usize, right: bool) -> Vec<Piece> {
        let line = &text.lines[line];
        let mut pieces = Vec::new();
        wrap(&line.text, self.room(line, right), |bytes, indent| {
            pieces.push(Piece { bytes, indent });
        });
        pieces
    }

    /// The row that holds `line`; 0 for a line that is not there.
    pub fn row_of_line(&self, line: usize) -> usize {
        self.line_rows.get(line).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use git_canvas_core::browse::FileStatus;
    use LineKind::{Add, Context, Hunk, Note, Remove};

    use super::*;

    thread_local! {
        /// What [`timed`] says a measurement took; the real time while there is none.
        pub(super) static COST: std::cell::Cell<Option<Duration>> = Default::default();
    }

    fn costs(microseconds: u64) {
        COST.set(Some(Duration::from_micros(microseconds)));
    }

    fn line(kind: LineKind, text: &str) -> Line {
        Line { kind, old: None, new: None, text: text.into(), full: None }
    }

    fn diff(lines: Vec<Line>) -> DiffText {
        DiffText::new(&FileDiff {
            path: "a.rs".into(),
            old_path: None,
            status: FileStatus::Modified,
            added: 0,
            removed: 0,
            lines: Some(lines),
            url: String::new(),
        })
    }

    fn one(room: f32) -> Columns {
        Columns { two: false, left: room, right: 0.0 }
    }

    fn two(left: f32, right: f32) -> Columns {
        Columns { two: true, left, right }
    }

    /// The pieces of a context line with `room` in one column, as text and indent.
    fn wrap(content: &str, room: f32) -> Vec<(String, f32)> {
        let text = diff(vec![line(Context, content)]);
        let wrapped = Wrapped::new(&text, one(room));
        let pieces = wrapped.pieces(&text, 0, false);
        assert_eq!(wrapped.height(), pieces.len(), "{content:?} at {room}");
        pieces
            .into_iter()
            .map(|piece| (content[piece.bytes].to_string(), piece.indent))
            .collect()
    }

    fn texts(content: &str, room: f32) -> Vec<String> {
        wrap(content, room).into_iter().map(|(text, _)| text).collect()
    }

    /// Advance of `c`, drawn on its own.
    fn advance(c: char) -> f32 {
        width(c.encode_utf8(&mut [0; 4]))
    }

    #[test]
    fn the_kept_widths_have_a_limit() {
        let mut widths = Widths::default();
        for n in 0..3 * MOST_WIDTHS {
            widths.keep(&n.to_string(), n as f32);
            assert!(widths.0.len() <= MOST_WIDTHS);
            assert_eq!(widths.0.get(n.to_string().as_str()), Some(&(n as f32)));
        }
    }

    /// The time this test has spent measuring, and the widths it keeps.
    fn measured() -> (Duration, usize) {
        MEASURED.with_borrow(|widths| (widths.1, widths.0.len()))
    }

    #[test]
    fn latin_vietnamese_and_cjk_never_count() {
        costs(1_000);
        width("fn abc() { } Tiếng Việt ₫ 中文語あア한글𠀋");
        assert_eq!(measured().0, Duration::ZERO);
        width("\u{5d0}");
        assert_eq!(measured().0, Duration::from_millis(1));
        // Also when nothing more may be measured.
        MEASURED.with_borrow_mut(|widths| *widths = Widths(HashMap::new(), MEASURING_TIME));
        for c in ['中', '한'] {
            assert!((1.2..1.99).contains(&advance(c)), "{c:?}: {}", advance(c));
        }
        assert_eq!(advance('\u{5d0}'), UNMEASURED);
    }

    #[test]
    fn new_clusters_are_measured_until_measuring_has_taken_half_a_second() {
        costs(100_000);
        let hebrew = ['\u{5d0}', '\u{5d1}', '\u{5d2}', '\u{5d3}', '\u{5d4}'];
        let first = hebrew.map(advance);
        assert!(first.iter().all(|&wide| wide < UNMEASURED), "{first:?}");
        assert_eq!(advance('\u{5d5}'), UNMEASURED);
        // What is known stays, and what stands for a whole block is measured all the same.
        assert_eq!(hebrew.map(advance), first);
        for c in ['中', '한'] {
            assert!((1.2..1.99).contains(&advance(c)), "{c:?}: {}", advance(c));
        }
        assert_eq!(advance('\u{5d5}'), UNMEASURED);
    }

    /// Thai and Hindi: more clusters in one text than any fixed number should stand in for.
    #[test]
    fn a_long_text_in_a_usual_script_is_measured_whole() {
        // 1104 clusters that take 14 ms to measure, as they do in a release build.
        costs(13);
        let chars = |from: u32, to: u32| (from..=to).map(|c| char::from_u32(c).expect("a letter"));
        let vowels = [
            "", "\u{e31}", "\u{e34}", "\u{e35}", "\u{e36}", "\u{e37}", "\u{e38}", "\u{e39}",
        ];
        let mut thai = Vec::new();
        for consonant in chars(0xe01, 0xe2e) {
            for vowel in vowels {
                for tone in ["", "\u{e48}", "\u{e49}"] {
                    thai.push(format!("{consonant}{vowel}{tone}"));
                }
            }
        }
        assert_eq!(thai.len(), 1104);
        let signs = [
            "", "\u{93e}", "\u{93f}", "\u{940}", "\u{941}", "\u{942}", "\u{947}", "\u{948}",
            "\u{94b}", "\u{94c}", "\u{902}",
        ];
        let hindi: Vec<String> = chars(0x915, 0x939)
            .flat_map(|consonant| signs.map(|sign| format!("{consonant}{sign}")))
            .collect();
        let room = 60.0;
        for (name, all) in [("Thai", thai), ("Hindi", hindi)] {
            let text = diff(all.chunks(40).map(|chunk| line(Add, &chunk.concat())).collect());
            let wrapped = Wrapped::new(&text, one(room));
            for (at, chunk) in all.chunks(40).enumerate() {
                let drawn: Vec<f32> = chunk.iter().map(|cluster| measure(cluster)).collect();
                let counted: Vec<f32> = chunk.iter().map(|cluster| width(cluster)).collect();
                assert_eq!(counted, drawn, "{name}, line {at}");
                if drawn.iter().sum::<f32>() <= room {
                    assert_eq!(wrapped.pieces(&text, at, false).len(), 1, "{name}, line {at}");
                }
            }
        }
    }

    #[test]
    fn a_second_layout_gives_the_same_lines_and_measures_nothing() {
        // Different clusters of a letter and two marks, 30 to a line.
        let mark = |n: usize| char::from_u32(0x300 + n as u32).expect("a mark");
        let lines: Vec<Line> = (0..30)
            .map(|at| {
                let letter = |n: usize| char::from(b'a' + n as u8 % 26);
                let cluster = |n| format!("{}{}{}", letter(n), mark(n / 26), mark(at));
                line(Add, &(0..30).map(cluster).collect::<String>())
            })
            .collect();
        let text = diff(lines);
        // So the time is used up after 250 of the 900.
        costs(2_000);
        let layout = || {
            let wrapped = Wrapped::new(&text, one(20.0));
            let pieces = |at| wrapped.pieces(&text, at, false);
            (0..text.lines().len()).map(pieces).collect::<Vec<_>>()
        };
        let first = layout();
        let after = measured();
        assert_eq!(after.0, MEASURING_TIME);
        // What is not measured counts wider: 8 of the 30 clusters go to a row of 20.
        assert_eq!(first[29].len(), 4);
        assert_eq!(layout(), first);
        assert_eq!(measured(), after, "nothing was measured");
    }

    #[test]
    fn latin_and_vietnamese_are_one_advance_as_measured() {
        let vietnamese = "aàáảãạăằắẳẵặâầấẩẫậđeèéẻẽẹêềếểễệiìíỉĩịoòóỏõọôồốổỗộơờớởỡợuùúủũụưừứửữựyỳýỷỹỵ";
        let upper = vietnamese.to_uppercase();
        for c in vietnamese.chars().chain(upper.chars()).chain("0 ~{}₫".chars()) {
            assert_eq!(advance(c), 1.0, "{c:?}");
            let drawn = measure(&c.to_string());
            assert!((drawn - 1.0).abs() < 0.01, "{c:?} measures {drawn}");
        }
    }

    #[test]
    fn wide_characters_are_measured() {
        costs(0);
        for c in ['中', '語', 'あ', '한', '😀', '🚀'] {
            let wide = advance(c);
            assert!((1.2..3.0).contains(&wide), "{c:?}: {wide}");
            assert_eq!(advance(c), wide, "the same from the cache");
        }
        assert_eq!(advance('中'), advance('語'));
        for c in ['\u{301}', '\u{323}', '\u{200d}', '\u{fe0f}'] {
            assert_eq!(advance(c), 0.0, "{c:?}");
        }
    }

    /// What a reader takes for one character, in scripts and sequences made of several.
    const CLUSTERS: [(&str, &str); 13] = [
        ("Hebrew with a sin dot", "\u{5e9}\u{5c2}"),
        ("Hebrew with a rafe", "\u{5d1}\u{5bf}"),
        ("Arabic with a superscript alef", "\u{644}\u{670}"),
        ("Arabic with a small high mark", "\u{645}\u{6e2}"),
        ("Tamil vowel sign", "\u{ba8}\u{bbf}"),
        ("Tamil virama", "\u{bae}\u{bcd}"),
        ("Khmer vowel", "\u{1780}\u{17b6}"),
        ("half-width katakana", "\u{ff76}\u{ff9e}"),
        ("decomposed Vietnamese", "e\u{302}\u{301}"),
        ("ZWJ family", "👨\u{200d}👩\u{200d}👧"),
        ("flag", "🇻🇳"),
        ("Hangul jamo", "\u{1112}\u{1161}\u{11ab}"),
        ("late Hangul jamo", "\u{1100}\u{d7b0}\u{d7cb}"),
    ];

    #[test]
    fn marks_and_sequences_are_one_cluster_in_every_script() {
        for (name, cluster) in CLUSTERS {
            let content = cluster.repeat(3);
            assert_eq!(texts(&content, 0.01), [cluster; 3], "{name}");
        }
    }

    #[test]
    fn a_cluster_is_as_wide_as_what_is_drawn() {
        costs(0);
        let more = [("skin tone", "👍🏽"), ("emoji style", "❤\u{fe0f}"), ("keycap", "1\u{fe0f}\u{20e3}")];
        for (name, cluster) in CLUSTERS.into_iter().chain(more) {
            let (shown, drawn) = (width(cluster), measure(cluster));
            assert!((shown - drawn).abs() < 0.01, "{name}: {shown}, drawn {drawn}");
        }
        // Inside a line, where a mark is placed after it.
        for content in ["ab🇻🇳cd🇯🇵ef", "x = \"👨\u{200d}👩\u{200d}👧\"; // Tie\u{302}\u{301}ng"] {
            let (shown, drawn) = (width(content), measure(content));
            assert!((shown - drawn).abs() < 0.05, "{content}: {shown}, drawn {drawn}");
        }
        assert_eq!(width("Tie\u{302}\u{301}ng"), 5.0);        assert_eq!(width(""), 0.0);
    }

    #[test]
    fn two_columns_pair_removed_with_added() {
        let kinds = [Hunk, Context, Remove, Remove, Add, Add, Add, Context, Add, Remove];
        let text = diff(kinds.map(|kind| line(kind, "x")).into());
        let wrapped = Wrapped::new(&text, two(40.0, 40.0));
        let rows: Vec<_> = wrapped.rows().iter().map(|row| (row.left, row.right)).collect();
        assert_eq!(
            rows,
            [
                (Some(0), Some(0)),
                (Some(1), Some(1)),
                (Some(2), Some(4)),
                (Some(3), Some(5)),
                (None, Some(6)),
                (Some(7), Some(7)),
                (None, Some(8)),
                (Some(9), None),
            ]
        );
        for (at, row) in wrapped.rows().iter().enumerate() {
            for index in [row.left, row.right].into_iter().flatten() {
                assert_eq!(wrapped.row_of_line(index), at);
            }
        }
    }

    #[test]
    fn a_note_does_not_break_a_pair() {
        let text = diff([Remove, Note, Add, Note, Context, Note].map(|kind| line(kind, "x")).into());
        let wrapped = Wrapped::new(&text, two(40.0, 40.0));
        let rows: Vec<_> = wrapped.rows().iter().map(|row| (row.left, row.right)).collect();
        assert_eq!(
            rows,
            [(Some(0), Some(2)), (Some(1), Some(3)), (Some(4), Some(4)), (Some(5), Some(5))]
        );
        let text = diff([Add, Note].map(|kind| line(kind, "x")).into());
        let wrapped = Wrapped::new(&text, two(40.0, 40.0));
        let rows: Vec<_> = wrapped.rows().iter().map(|row| (row.left, row.right)).collect();
        assert_eq!(rows, [(None, Some(0)), (None, Some(1))]);
    }

    #[test]
    fn one_column_has_a_row_per_line() {
        let text = diff([Hunk, Remove, Add].map(|kind| line(kind, "x")).into());
        let wrapped = Wrapped::new(&text, one(40.0));
        let rows: Vec<_> = wrapped.rows().iter().map(|row| (row.left, row.right)).collect();
        assert_eq!(rows, [(Some(0), None), (Some(1), None), (Some(2), None)]);
        assert_eq!(wrapped.row_of_line(2), 2);
    }

    #[test]
    fn changed_words_are_marked_in_bytes() {
        let text = diff(vec![
            line(Remove, "let wait = old_delay(1);"),
            line(Add, "let wait = new_pause(1);"),
            line(Add, "nothing alike"),
        ]);
        assert_eq!(text.mark(0), Some(11..20));
        assert_eq!(text.mark(1), Some(11..20));
        assert_eq!(text.mark(2), None);
        assert_eq!(text.mark(99), None);

        let (old, new) = ("chờ đã lâu 中 rồi", "chờ đã mau 中 rồi");
        let text = diff(vec![line(Remove, old), line(Add, new)]);
        assert_eq!(&old[text.mark(0).unwrap()], "lâ");
        assert_eq!(&new[text.mark(1).unwrap()], "ma");
    }

    #[test]
    fn a_mark_never_cuts_a_cluster_and_is_never_empty() {
        let (old, new) = ("abc e\u{302}\u{301} xyz", "abc e\u{302}\u{300} xyz");
        let text = diff(vec![line(Remove, old), line(Add, new)]);
        assert_eq!(&old[text.mark(0).unwrap()], "e\u{302}\u{301}");
        assert_eq!(&new[text.mark(1).unwrap()], "e\u{302}\u{300}");

        let text = diff(vec![line(Remove, "call(a);"), line(Add, "call(a, b);")]);
        assert_eq!(text.mark(0), None, "nothing was taken out of the old line");
        assert_eq!(text.mark(1), Some(6..9));
    }

    #[test]
    fn wraps_after_spaces_and_punctuation() {
        assert_eq!(texts("alpha beta gamma", 11.0), ["alpha beta ", "gamma"]);
        assert_eq!(texts("state.pending.clear()", 14.0), ["state.pending.", "clear()"]);
        assert_eq!(texts("abcd efgh", 4.0), ["abcd ", "efgh"]);
        assert_eq!(texts("fits", 4.0), ["fits"]);
        assert_eq!(texts("", 4.0), [""]);
    }

    #[test]
    fn a_word_longer_than_the_room_is_cut_anywhere() {
        assert_eq!(texts("abcdefghij", 4.0), ["abcd", "efgh", "ij"]);
        assert_eq!(texts("ab cdefghij", 4.0), ["ab ", "cdef", "ghij"]);
    }

    #[test]
    fn continuations_keep_the_indent_of_the_line() {
        assert_eq!(
            wrap("    alpha beta gamma", 12.0),
            [("    alpha ".into(), 0.0), ("beta ".into(), 4.0), ("gamma".into(), 4.0)]
        );
        // At most half the room.
        let deep = wrap("            abcdefgh", 16.0);
        assert_eq!(deep, [("            abcd".into(), 0.0), ("efgh".into(), 8.0)]);
    }

    #[test]
    fn combining_marks_and_emoji_sequences_are_never_split() {
        let content = "e\u{302}\u{301}e\u{302}\u{301}👨\u{200d}👩\u{200d}👧👍🏽🇻🇳🇯🇵❤\u{fe0f}";
        let whole = [
            "e\u{302}\u{301}",
            "e\u{302}\u{301}",
            "👨\u{200d}👩\u{200d}👧",
            "👍🏽",
            "🇻🇳",
            "🇯🇵",
            "❤\u{fe0f}",
        ];
        assert_eq!(texts(content, 1.0), whole);
    }

    #[test]
    fn cjk_breaks_between_characters() {
        let room = advance('中') * 3.0 + 0.1;
        assert_eq!(texts("中文中文中文中", room), ["中文中", "文中文", "中"]);
        assert_eq!(texts("abc 中文中文", 4.0 + advance('中') * 2.0 + 0.1), ["abc 中文", "中文"]);
    }

    #[test]
    fn pieces_give_the_line_back_and_fit_the_room() {
        let lines = [
            "    let value = compute(alpha, beta) + gamma_delta_epsilon_zeta; // tổng cộng",
            "中文代码 mixed with emoji 🚀🚀🚀 and Tie\u{302}\u{301}ng Vie\u{323}\u{302}t",
            "                                        x",
            "a_very_long_identifier_without_any_break_at_all_really_none_of_them_here",
            "\u{fffd}\u{200b}\u{feff}  trailing spaces          ",
        ];
        for content in lines {
            for room in [1.0, 3.0, 8.0, 13.5, 40.0, 500.0] {
                let pieces = wrap(content, room);
                let joined: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
                assert_eq!(joined, content, "at {room}");
                for (piece, indent) in &pieces {
                    assert!(!piece.is_empty());
                    let shown = width(piece.trim_end()) + indent;
                    // One cluster wider than the room still has to go somewhere.
                    let single = clusters(piece.trim_end()).count() <= 1;
                    assert!(shown <= room + 0.01 || single, "{piece:?} is {shown} at {room}");
                }
            }
        }
    }

    #[test]
    fn two_columns_make_both_sides_as_tall_as_the_taller() {
        let text = diff(vec![
            line(Remove, "short"),
            line(Add, "a much longer line that wraps"),
            line(Context, "a much longer line that wraps"),
            line(Hunk, "@@ -1 +1 @@ a much longer line that wraps"),
        ]);
        let wrapped = Wrapped::new(&text, two(10.0, 20.0));
        let [changed, context, hunk] = wrapped.rows() else { panic!("{:?}", wrapped.rows()) };
        assert_eq!(changed.height, wrapped.pieces(&text, 1, true).len());
        assert!(changed.height > 1);
        let (left, right) = (wrapped.pieces(&text, 2, false), wrapped.pieces(&text, 2, true));
        assert!(left.len() > right.len(), "the narrow side wraps more");
        assert_eq!(context.height, left.len());
        assert_eq!(context.top, changed.height);
        // A hunk header spans both sides.
        assert_eq!(wrapped.pieces(&text, 3, false), wrapped.pieces(&text, 3, true));
        assert_eq!(hunk.height, wrapped.pieces(&text, 3, false).len());
        assert!(hunk.height < wrapped.pieces(&text, 2, false).len());
        assert_eq!(wrapped.height(), hunk.top + hunk.height);
    }

    #[test]
    fn visible_agrees_with_a_slow_scan() {
        let lines = (0..300).map(|at| line(Context, &"word ".repeat(at % 9))).collect();
        let text = diff(lines);
        let wrapped = Wrapped::new(&text, one(12.0));
        let mut random = fastrand::Rng::with_seed(7);
        let span = wrapped.height() as f32 + 20.0;
        for _ in 0..200 {
            let from = (random.f32() * span - 10.0).floor() + [0.0, 0.5][random.usize(..2)];
            let to = from + 1.0 + (random.f32() * 40.0).floor();
            let slow: Vec<usize> = (0..wrapped.rows().len())
                .filter(|&at| {
                    let row = wrapped.rows()[at];
                    (row.top as f32) < to && (row.top + row.height) as f32 > from
                })
                .collect();
            let shown: Vec<usize> = wrapped.visible(from, to).collect();
            assert_eq!(shown, slow, "{from}..{to}");
        }
        assert!(wrapped.visible(f32::NAN, f32::NAN).is_empty());
        assert!(wrapped.visible(50.0, 10.0).is_empty());
    }

    fn marked(old: &str, new: &str) -> [Option<String>; 2] {
        let text = diff(vec![line(Remove, old), line(Add, new)]);
        [(0, old), (1, new)].map(|(at, line)| text.mark(at).map(|bytes| line[bytes].to_string()))
    }

    #[test]
    fn a_short_line_that_grew_is_marked() {
        let old = "    self.status = Status::Idle;";
        let new = "    self.status = Status::from_result(&result, self.last_good_sync);";
        let grown = "from_result(&result, self.last_good_sync)";
        assert_eq!(marked(old, new), [Some("Idle".into()), Some(grown.into())]);
    }

    #[test]
    fn lines_that_share_only_an_indent_or_a_bracket_are_not_marked() {
        for (old, new) in [
            ("        alpha", "        beta_gamma_delta"),
            ("    }", "    let value = compute();}"),
            ("    first(one)", "    second[two])"),
            ("})", "    wait_for(queue)})"),
            ("", "    let a = 1;"),
        ] {
            assert_eq!(marked(old, new), [None, None], "{old:?} {new:?}");
        }
    }

    #[test]
    fn a_window_wraps_only_the_rows_asked_for_from_its_line() {
        let lines = (0..100).map(|at| line(Context, &format!("line {at} of them"))).collect();
        let text = diff(lines);
        let whole = Wrapped::new(&text, one(8.0));
        let window = Wrapped::window(&text, one(8.0), 40, 6.0);
        let first = window.rows()[0];
        assert_eq!((first.left, first.top), (Some(40), 0));
        assert!(window.height() >= 6 && window.rows().len() <= 4, "{}", window.rows().len());
        assert_eq!(first.height, whole.rows()[whole.row_of_line(40)].height);
        assert_eq!(window.row_of_line(41), 1);
        let pairs = diff(vec![line(Context, "a"), line(Remove, "b"), line(Add, "c")]);
        let window = Wrapped::window(&pairs, two(8.0, 8.0), 2, 1.0);
        assert_eq!((window.rows()[0].left, window.rows()[0].right), (Some(1), Some(2)));
        assert_eq!(Wrapped::window(&text, one(8.0), 100_000, 4.0).height(), 0);
    }

    #[test]
    fn large_line_numbers_widen_the_number_column() {
        let numbered = |old, new| {
            diff(vec![Line { old, new, ..line(Context, "x") }]).number_chars()
        };
        assert_eq!(numbered(Some(1), Some(1)), 4);
        assert_eq!(numbered(Some(12345), Some(1)), 5);
        assert_eq!(numbered(None, Some(123456)), 6);
        assert_eq!(numbered(None, None), 4);
    }

    #[test]
    fn no_room_counts_as_eight_characters() {
        let content = "abcdefghijklmnopqrstuvwxyz";
        for room in [0.0, -5.0, f32::NAN] {
            assert_eq!(texts(content, room), texts(content, 8.0), "{room}");
        }
        let text = diff(vec![line(Context, content)]);
        assert_eq!(Wrapped::new(&text, two(0.0, -1.0)).height(), 4);
    }

    #[test]
    fn a_file_without_a_patch_is_empty() {
        let text = DiffText::new(&FileDiff {
            path: "a.png".into(),
            old_path: None,
            status: FileStatus::Added,
            added: 0,
            removed: 0,
            lines: None,
            url: String::new(),
        });
        let wrapped = Wrapped::new(&text, two(40.0, 40.0));
        assert!(text.lines().is_empty() && wrapped.rows().is_empty());
        assert_eq!(wrapped.height(), 0);
        assert_eq!(wrapped.visible(0.0, 10.0), 0..0);
        assert_eq!(wrapped.row_of_line(3), 0);
    }

    /// 20,000 changed lines, some long, some not ASCII.
    fn large() -> DiffText {
        let lines = (0..20_000)
            .map(|at| {
                let text = match at % 10 {
                    0 => format!("    // Bước {at}: đồng bộ trạng thái 中文 🚀"),
                    1 => "    state.apply(event)?; ".repeat(8),
                    _ => format!("    let wait_{at} = backoff_delay(state, {at});"),
                };
                line(if at % 2 == 0 { Remove } else { Add }, &text)
            })
            .collect();
        diff(lines)
    }

    fn wraps_within(limit: std::time::Duration) {
        let text = large();
        // Loading the fonts and measuring a character happen once in the app's life.
        width("中🚀");
        // The best of five, so that a busy PC does not fail it.
        let taken = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                let wrapped = Wrapped::new(&text, two(40.0, 40.0));
                let taken = start.elapsed();
                assert!(wrapped.height() > 10_000);
                taken
            })
            .min()
            .expect("five runs");
        assert!(taken < limit, "{taken:?}");
    }

    /// Pairing and marking alone: 10,000 removed lines beside 10,000 added ones.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "timed in a release build")]
    fn a_large_diff_is_marked_fast_in_release() {
        let lines: Vec<Line> = (0..20_000)
            .map(|at| {
                let kind = if (at / 100) % 2 == 0 { Remove } else { Add };
                // The two lines of a pair differ only in their last number.
                let name = at % 100;
                line(kind, &format!("    let wait_{name} = backoff_delay(state, {at});"))
            })
            .collect();
        let file = FileDiff {
            path: "a.rs".into(),
            old_path: None,
            status: FileStatus::Modified,
            added: 0,
            removed: 0,
            lines: Some(lines),
            url: String::new(),
        };
        // The best of five, so that a busy PC does not fail it.
        let taken = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                let text = DiffText::new(&file);
                let taken = start.elapsed();
                assert!(text.mark(100).is_some(), "the lines are paired and marked");
                taken
            })
            .min()
            .expect("five runs");
        assert!(taken < std::time::Duration::from_millis(25), "{taken:?}");
    }

    #[test]
    fn a_large_diff_wraps_within_a_second() {
        wraps_within(std::time::Duration::from_secs(1));
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "timed in a release build")]
    fn a_large_diff_wraps_fast_in_release() {
        wraps_within(std::time::Duration::from_millis(50));
    }
}
