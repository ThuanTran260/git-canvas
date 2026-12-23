//! Where every node of the tree stands.

use iced::{Point, Rectangle, Size, Vector};

use super::tree::{Kind, Tree};

/// World px between a parent and its children.
const LEVEL_GAP: f32 = 74.0;
/// World px between two sibling branches.
const SIBLING_GAP: f32 = 13.0;
/// How far the comments of a pull request stand to the right of it.
const INDENT: f32 = 18.0;

/// The world rectangle of every node by index, `None` under a closed one. The root's top-left
/// is the origin, so `y` may be negative.
pub fn layout(tree: &Tree) -> Vec<Option<Rectangle>> {
    let mut out = vec![None; tree.nodes().len()];
    place(tree, 0, 0.0, 0.0, &mut out);
    if let Some(root) = out[0] {
        for rect in out.iter_mut().flatten() {
            *rect = *rect - Vector::new(root.x, root.y);
        }
    }
    out
}

/// The smallest rectangle around all of `rects`; empty at the origin when there is none.
pub fn bounds(rects: &[Option<Rectangle>]) -> Rectangle {
    rects
        .iter()
        .flatten()
        .copied()
        .reduce(|a, b| a.union(&b))
        .unwrap_or(Rectangle::new(Point::ORIGIN, Size::ZERO))
}

/// Lays the branch of `id` out from `top` down and returns its bottom. Branches are stacked
/// whole, so nodes of one level never overlap.
fn place(tree: &Tree, id: usize, x: f32, top: f32, out: &mut [Option<Rectangle>]) -> f32 {
    let node = &tree.nodes()[id];
    let size = node.kind.size();
    let children: &[usize] = if node.open { &node.children } else { &[] };
    // The comments of a pull request stay in its column, under it.
    if node.kind == Kind::Pr {
        out[id] = Some(Rectangle::new(Point::new(x, top), size));
        let mut bottom = top + size.height;
        for &child in children {
            bottom = place(tree, child, x + INDENT, bottom + SIBLING_GAP, out);
        }
        return bottom;
    }
    let mut bottom = top;
    for (i, &child) in children.iter().enumerate() {
        let child_top = if i == 0 { top } else { bottom + SIBLING_GAP };
        bottom = place(tree, child, x + size.width + LEVEL_GAP, child_top, out);
    }
    let mut y = top;
    let ends = children.first().zip(children.last());
    if let Some((first, last)) = ends.and_then(|(&a, &b)| out[a].zip(out[b])) {
        y = (first.y + last.y + last.height - size.height) / 2.0;
        if y < top {
            // Taller than its children: they move down instead of the parent moving up.
            let down = top - y;
            for &child in children {
                shift(tree, child, down, out);
            }
            bottom += down;
            y = top;
        }
    }
    out[id] = Some(Rectangle::new(Point::new(x, y), size));
    bottom.max(y + size.height)
}

fn shift(tree: &Tree, id: usize, down: f32, out: &mut [Option<Rectangle>]) {
    if let Some(rect) = &mut out[id] {
        rect.y += down;
        for &child in &tree.nodes()[id].children {
            shift(tree, child, down, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::key::Key;
    use crate::explore::sample::sample;
    use crate::explore::tree::Branch;

    fn rects(tree: &Tree) -> Vec<Rectangle> {
        layout(tree).into_iter().map(|r| r.expect("everything is open")).collect()
    }

    fn depth(tree: &Tree, i: usize) -> usize {
        tree.path(&tree.nodes()[i].key).len()
    }

    #[test]
    fn layout_uses_the_spec_sizes_and_gaps() {
        let (tree, _) = sample(600);
        let at = rects(&tree);
        assert_eq!(at[0].position(), Point::ORIGIN);
        let mut leaf_pairs = 0;
        for (i, node) in tree.nodes().iter().enumerate() {
            assert_eq!(at[i].size(), node.kind.size());
            let (Some(&first), Some(&last)) = (node.children.first(), node.children.last()) else {
                continue;
            };
            if node.kind == Kind::Pr {
                continue;
            }
            for &child in &node.children {
                assert!((at[child].x - (at[i].x + at[i].width + 74.0)).abs() < 0.01);
            }
            let middle = (at[first].y + at[last].y + at[last].height) / 2.0;
            assert!((at[i].center_y() - middle).abs() < 0.01, "node {i}");
            for pair in node.children.windows(2) {
                if pair.iter().all(|&c| tree.nodes()[c].children.is_empty()) {
                    let gap = at[pair[1]].y - (at[pair[0]].y + at[pair[0]].height);
                    assert!((gap - 13.0).abs() < 0.01, "gap {gap}");
                    leaf_pairs += 1;
                }
            }
        }
        assert!(leaf_pairs > 20);
    }

    #[test]
    fn pr_comments_stand_under_their_pr() {
        let (tree, _) = sample(600);
        let at = rects(&tree);
        let mut stacks = 0;
        for (i, node) in tree.nodes().iter().enumerate() {
            if node.kind != Kind::Pr || node.children.is_empty() {
                continue;
            }
            let mut above = at[i];
            for &child in &node.children {
                assert_eq!(at[child].x, at[i].x + 18.0);
                assert!((at[child].y - (above.y + above.height) - 13.0).abs() < 0.01);
                above = at[child];
            }
            stacks += 1;
        }
        assert!(stacks > 5);
    }

    #[test]
    fn nothing_under_a_commit_reaches_past_the_file_column() {
        let (mut tree, _) = sample(600);
        // Every kind of helper under commits and pull requests as well.
        let commits: Vec<Key> = tree
            .nodes()
            .iter()
            .filter(|n| matches!(n.kind, Kind::Commit | Kind::Pr))
            .map(|n| n.key.clone())
            .collect();
        for (i, key) in commits.iter().enumerate().take(9) {
            let branch = [Branch::Loading, Branch::Failed("x".into()), Branch::Empty];
            tree.set_branch(key, branch[i % 3].clone());
        }
        let at = rects(&tree);
        for (i, node) in tree.nodes().iter().enumerate() {
            let commit = tree.path(&node.key).into_iter().find(|&p| tree.nodes()[p].kind == Kind::Commit);
            if let Some(commit) = commit.filter(|&c| c != i) {
                let column = at[commit].x + at[commit].width + 74.0;
                assert!(at[i].x + at[i].width <= column + 222.0, "{:?}", node.key);
            }
        }
    }

    #[test]
    fn a_parent_taller_than_its_children_still_keeps_its_distance() {
        use git_canvas_core::browse::{RepoEntry, RepoId};
        let mut tree = Tree::new();
        let repos: Vec<RepoEntry> = ["o/a", "o/b"]
            .map(|id| RepoEntry {
                id: RepoId::parse(id).expect("valid"),
                private: false,
                url: String::new(),
            })
            .into();
        tree.set_repos(repos);
        for i in 0..2 {
            let key = tree.nodes()[tree.nodes()[0].children[i]].key.clone();
            tree.set_branch(&key, Branch::Empty);
            tree.set_open(&key, true);
        }
        let at = rects(&tree);
        let [a, b] = [0, 1].map(|i| tree.nodes()[0].children[i]);
        // A repo (46) is taller than its one helper (36), which moves down instead.
        assert!((at[b].y - (at[a].y + at[a].height) - 13.0).abs() < 0.01);
    }

    #[test]
    fn layout_never_overlaps_nodes_of_one_level() {
        let (tree, _) = sample(600);
        let at = rects(&tree);
        let deepest = (0..at.len()).map(|i| depth(&tree, i)).max().unwrap();
        for level in 1..=deepest {
            let mut column: Vec<Rectangle> =
                (0..at.len()).filter(|&i| depth(&tree, i) == level).map(|i| at[i]).collect();
            column.sort_by(|a, b| a.y.total_cmp(&b.y));
            for pair in column.windows(2) {
                assert!(pair[0].y + pair[0].height <= pair[1].y + 0.01, "level {level}: {pair:?}");
            }
        }
        // Comments share a column with the files of their commit.
        for (i, a) in at.iter().enumerate() {
            for b in &at[i + 1..] {
                assert!(a.intersection(b).is_none_or(|o| o.width < 0.01 || o.height < 0.01));
            }
        }
    }

    #[test]
    fn closed_branches_have_no_rectangles() {
        let (mut tree, _) = sample(200);
        let repo = tree.nodes()[tree.nodes()[0].children[0]].key.clone();
        let id = tree.find(&repo).unwrap();
        tree.set_open(&repo, false);
        let at = layout(&tree);
        assert!(at[id].is_some());
        for (i, rect) in at.iter().enumerate() {
            let hidden = i != id && tree.path(&tree.nodes()[i].key).contains(&id);
            assert_eq!(rect.is_none(), hidden, "node {i}");
        }
        tree.set_open(&repo, true);
        assert!(layout(&tree).iter().all(Option::is_some));
    }

    #[test]
    fn bounds_cover_every_rectangle() {
        let rect = |x, y| Some(Rectangle::new(Point::new(x, y), Size::new(10.0, 20.0)));
        let around = bounds(&[rect(0.0, 0.0), None, rect(100.0, -50.0)]);
        assert_eq!(around, Rectangle::new(Point::new(0.0, -50.0), Size::new(110.0, 70.0)));
        assert_eq!(bounds(&[None]), Rectangle::new(Point::ORIGIN, Size::ZERO));
        let root = layout(&Tree::new());
        assert_eq!(bounds(&root), Rectangle::new(Point::ORIGIN, Kind::Root.size()));
    }
}
