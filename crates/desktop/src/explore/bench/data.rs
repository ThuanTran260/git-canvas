//! The files the bench puts on its cards: modifications, so that both columns have text, with
//! word marks and lines that wrap. `sample` keeps its own, which other tests stand on.

use git_canvas_core::browse::{FileDiff, FileStatus, Line, LineKind};

/// Lines of one hunk; a gap of unchanged lines stands between two.
const HUNK: usize = 100;
const GAP: u32 = 40;

/// What a line of a block of ten is, and whether it is longer than a column.
const BLOCK: [(LineKind, bool); 10] = [
    (LineKind::Context, false),
    (LineKind::Context, true),
    (LineKind::Remove, false),
    (LineKind::Add, false),
    (LineKind::Remove, true),
    (LineKind::Add, true),
    (LineKind::Context, false),
    // Alone: an added line in one block, a removed one in the next.
    (LineKind::Add, false),
    (LineKind::Context, false),
    (LineKind::Context, false),
];

/// The text of line `n`; the removed and the added line of a pair differ in a word.
fn text(n: usize, kind: LineKind, long: bool) -> String {
    let call = if kind == LineKind::Remove { "cộng_dồn" } else { "cộng_nhanh" };
    match (long, kind) {
        (false, _) => format!("    let tổng_{} = {call}(&ngày, {n});", n / 10),
        (true, LineKind::Context) => format!(
            "    // Dòng {n}: giữ kết quả cũ trên màn hình trong lúc tải, để người dùng không \
             thấy bảng trống khi mạng chậm hoặc khi GitHub trả lời muộn hơn thường lệ."
        ),
        (true, _) => format!(
            "    let kết_quả_{} = self.danh_sách.iter().filter(|ngày| ngày.đóng_góp > {n})\
             .map(|ngày| {call}(ngày, {n})).fold(0, |tổng, số| tổng + số).min(GIỚI_HẠN_TRÊN);",
            n / 10
        ),
    }
}

/// `old` as a modification of `lines` lines, in hunks, under the same path.
pub fn modified(old: &FileDiff, lines: usize) -> FileDiff {
    let body: Vec<(LineKind, bool)> = (0..lines)
        .map(|n| {
            let (kind, long) = BLOCK[n % BLOCK.len()];
            let lone = n % BLOCK.len() == 7 && (n / BLOCK.len()) % 2 == 1;
            (if lone { LineKind::Remove } else { kind }, long)
        })
        .collect();
    let mut out = Vec::new();
    let (mut before, mut after) = (1, 1);
    let (mut added, mut removed) = (0, 0);
    for (hunk, chunk) in body.chunks(HUNK).enumerate() {
        let count = |not| chunk.iter().filter(|(kind, _)| *kind != not).count();
        let header = format!(
            "@@ -{before},{} +{after},{} @@",
            count(LineKind::Add),
            count(LineKind::Remove)
        );
        out.push(Line { kind: LineKind::Hunk, old: None, new: None, text: header, full: None });
        for (at, &(kind, long)) in chunk.iter().enumerate() {
            let old = (kind != LineKind::Add).then_some(before);
            let new = (kind != LineKind::Remove).then_some(after);
            before += u32::from(old.is_some());
            after += u32::from(new.is_some());
            added += u32::from(kind == LineKind::Add);
            removed += u32::from(kind == LineKind::Remove);
            let text = text(hunk * HUNK + at, kind, long);
            out.push(Line { kind, old, new, text, full: None });
        }
        before += GAP;
        after += GAP;
    }
    FileDiff {
        path: old.path.clone(),
        old_path: None,
        status: FileStatus::Modified,
        added,
        removed,
        lines: Some(out),
        url: old.url.clone(),
    }
}
