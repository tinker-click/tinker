//! The windows of one app, tiled like a split view, and the `split_ui` tool
//! that arranges them. Window 0 is the app itself
//! (what `render_ui` shows); windows 1, 2, … are the extra ones `split_ui`
//! and `apps_open` open after it. The screen is a tree: every node is either
//! a pane (one window) or a split that lays its children side by side
//! (`right`) or one above the other (`down`), each child with a share of the
//! split in whole percent. Any pane can be split again, so a column can hold
//! rows and a row can hold columns. Only window 0 has a history; the extra
//! windows are saved with the app as they stand, but their changes are not
//! tracked (see `Cache::set_windows`).
//!
//! The same family as Doom's BSP tree, but for windows: see "A little history"
//! in docs/ARCHITECTURE.md.

use serde_json::{json, Value};

/// The least share of a split a child gets, in percent (less only when a
/// split has more than 20 children). It also caps the columns setting at 20.
pub const MIN_WIDTH: f64 = 5.0;
pub const MAX_COLUMNS: usize = (100.0 / MIN_WIDTH) as usize;
/// Columns a new screen gets unless the settings say otherwise: while the
/// screen is still a plain grid, new windows fill rows of this many.
pub const DEFAULT_COLUMNS: usize = 4;
/// Most windows on one screen, the app's own included.
pub const MAX_WINDOWS: usize = 100;
/// The proportions assumed when "the longer side" of a pane decides how to
/// split it (the stage is about this shape).
const STAGE_ASPECT: f64 = 16.0 / 9.0;

/// One extra window.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Window {
    pub title: String,
    pub html: String,
    /// Opened by the shell (`/w`): on screen, but never saved with the app.
    pub shell: bool,
}

/// How a split lays out its children.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Side by side, left to right.
    Right,
    /// One above the other, top to bottom.
    Down,
}

/// Where a window goes next to another one. The same four words are used
/// by `split_ui`, `/w`, the split buttons and the drop zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Right,
    Left,
    Below,
    Above,
}

impl Side {
    pub const WORDS: &'static str = "right, left, below or above";

    pub fn parse(word: &str) -> Option<Side> {
        match word.trim().to_ascii_lowercase().as_str() {
            "right" => Some(Side::Right),
            "left" => Some(Side::Left),
            "below" | "down" => Some(Side::Below),
            "above" | "up" => Some(Side::Above),
            _ => None,
        }
    }

    fn axis(self) -> Axis {
        match self {
            Side::Right | Side::Left => Axis::Right,
            Side::Below | Side::Above => Axis::Down,
        }
    }

    /// "to the right of", "below", …
    pub fn words(self) -> &'static str {
        match self {
            Side::Right => "to the right of",
            Side::Left => "to the left of",
            Side::Below => "below",
            Side::Above => "above",
        }
    }

    /// Left and above put the new window first.
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Above)
    }
}

/// A window placed next to window `beside`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub beside: usize,
    pub side: Side,
}

/// A node of the screen: one window, or a split of several nodes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Node {
    Pane(usize),
    Split(Split),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Split {
    pub split: Axis,
    /// Each child's share in whole percent, adding up to 100.
    pub sizes: Vec<u32>,
    pub children: Vec<Node>,
}

impl Default for Node {
    fn default() -> Self {
        Node::Pane(0)
    }
}

/// The extra windows of an app in order, the columns setting the screen was
/// started with, and how the windows are tiled. With no extra windows the
/// tree is the app's pane alone. `check` states the rules; every change keeps them.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Windows {
    pub extra: Vec<Window>,
    pub columns: usize,
    /// Older layouts (and older library servers) have none: rebuilt as a grid.
    #[serde(default)]
    pub tree: Node,
    /// Room the user made with a split button (or `/w below 1`): the next
    /// new window placed nowhere in particular goes here. Never saved.
    #[serde(skip)]
    pub pending: Option<Place>,
}

impl Default for Windows {
    fn default() -> Self {
        Windows {
            extra: Vec::new(),
            columns: DEFAULT_COLUMNS,
            tree: Node::Pane(0),
            pending: None,
        }
    }
}

/// Scale `weights` to add up to 100, give none less than `MIN_WIDTH`, and
/// round to whole percent (the rounding error goes to the largest remainders).
pub fn normalize(weights: &[f64]) -> Result<Vec<u32>, String> {
    if weights.len() > MAX_COLUMNS {
        return Err(format!("A row holds 1 to {MAX_COLUMNS} windows."));
    }
    normalize_min(weights, MIN_WIDTH)
}

/// `normalize` for one split of any size: the minimum shrinks when the
/// children would not fit at 5 % each.
fn normalize_split(weights: &[f64]) -> Result<Vec<u32>, String> {
    normalize_min(weights, MIN_WIDTH.min(100.0 / weights.len().max(1) as f64))
}

/// Scale `weights` to add up to 100 with none below `min`, in whole percent.
fn normalize_min(weights: &[f64], min: f64) -> Result<Vec<u32>, String> {
    let n = weights.len();
    if n == 0 {
        return Err("There must be at least one size.".into());
    }
    if weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
        return Err("Sizes must be positive numbers.".into());
    }
    let sum: f64 = weights.iter().sum();
    let mut share: Vec<f64> = weights.iter().map(|w| w / sum * 100.0).collect();
    // Lift the small ones to the minimum and take that from the others.
    let mut pinned = vec![false; n];
    loop {
        let mut changed = false;
        for i in 0..n {
            if !pinned[i] && share[i] < min {
                pinned[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
        let fixed = pinned.iter().filter(|p| **p).count() as f64;
        let free_sum: f64 = (0..n).filter(|i| !pinned[*i]).map(|i| share[i]).sum();
        let room = 100.0 - min * fixed;
        for i in 0..n {
            share[i] = if pinned[i] {
                min
            } else {
                share[i] / free_sum * room
            };
        }
    }
    let mut whole: Vec<u32> = share.iter().map(|s| s.floor() as u32).collect();
    let mut left = 100 - whole.iter().sum::<u32>() as i64;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| {
        let (fa, fb) = (share[*a].fract(), share[*b].fract());
        fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal)
    });
    for i in order {
        if left <= 0 {
            break;
        }
        whole[i] += 1;
        left -= 1;
    }
    Ok(whole)
}

/// The columns setting, kept within what a row can hold.
pub fn clamp_columns(columns: usize) -> usize {
    columns.clamp(1, MAX_COLUMNS)
}

fn adds_to_100(sizes: &[u32]) -> bool {
    !sizes.is_empty() && sizes.iter().sum::<u32>() == 100
}

/// How a newcomer gets its room in a split.
#[derive(Clone, Copy)]
enum Room {
    /// It takes this percentage of the pane it is placed beside (a split button, `/w below 1`).
    Of(f64),
    /// It gets 1/k of the whole split and the others give way proportionally (filling a grid).
    Even,
}

impl Node {
    fn split(axis: Axis, sizes: Vec<u32>, children: Vec<Node>) -> Node {
        Node::Split(Split {
            split: axis,
            sizes,
            children,
        })
    }

    /// The windows in reading order (left to right, top to bottom within each split).
    fn panes(&self) -> Vec<usize> {
        let mut out = Vec::new();
        self.walk(&mut |n| {
            if let Node::Pane(p) = n {
                out.push(*p);
            }
        });
        out
    }

    fn walk(&self, f: &mut impl FnMut(&Node)) {
        f(self);
        if let Node::Split(s) = self {
            for c in &s.children {
                c.walk(f);
            }
        }
    }

    fn walk_mut(&mut self, f: &mut impl FnMut(&mut Node)) {
        f(self);
        if let Node::Split(s) = self {
            for c in &mut s.children {
                c.walk_mut(f);
            }
        }
    }

    /// Where pane `p` is: the child indices from the root.
    fn path_of(&self, p: usize) -> Option<Vec<usize>> {
        match self {
            Node::Pane(q) => (*q == p).then(Vec::new),
            Node::Split(s) => s.children.iter().enumerate().find_map(|(i, c)| {
                let mut path = c.path_of(p)?;
                path.insert(0, i);
                Some(path)
            }),
        }
    }

    fn at_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        match path.split_first() {
            None => Some(self),
            Some((i, rest)) => match self {
                Node::Split(s) => s.children.get_mut(*i)?.at_mut(rest),
                Node::Pane(_) => None,
            },
        }
    }

    /// Take pane `p` out of its split (its share goes to the others). The
    /// root pane cannot be removed this way.
    fn remove_pane(&mut self, p: usize) -> bool {
        let Node::Split(s) = self else {
            return false;
        };
        if let Some(i) = s.children.iter().position(|c| *c == Node::Pane(p)) {
            s.children.remove(i);
            s.sizes.remove(i);
            return true;
        }
        s.children.iter_mut().any(|c| c.remove_pane(p))
    }

    /// Put pane `pane` next to the node at `path`, on `side`.
    fn insert_near(&mut self, path: &[usize], side: Side, pane: usize, room: Room) {
        let axis = side.axis();
        let new = Node::Pane(pane);
        // Beside a child of a split that already runs this way: become its sibling.
        if let Some((last, parent)) = path.split_last() {
            if let Some(Node::Split(s)) = self.at_mut(parent) {
                if s.split == axis {
                    let at = last + usize::from(!side.first());
                    s.sizes = grow(&s.sizes, *last, at, room);
                    s.children.insert(at, new);
                    return;
                }
            }
        }
        let Some(target) = self.at_mut(path) else {
            return;
        };
        // A split that runs this way takes the newcomer at its end (or start).
        if let Node::Split(s) = target {
            if s.split == axis {
                let at = if side.first() { 0 } else { s.children.len() };
                let near = if side.first() {
                    0
                } else {
                    s.children.len() - 1
                };
                s.sizes = grow(&s.sizes, near, at, room);
                s.children.insert(at, new);
                return;
            }
        }
        // Otherwise the target is split in two.
        let old = std::mem::take(target);
        let mine = match room {
            Room::Of(share) => share.clamp(MIN_WIDTH, 100.0 - MIN_WIDTH),
            Room::Even => 50.0,
        };
        let mine = mine.round() as u32;
        *target = if side.first() {
            Node::split(axis, vec![mine, 100 - mine], vec![new, old])
        } else {
            Node::split(axis, vec![100 - mine, mine], vec![old, new])
        };
    }

    /// Bring the tree into its canonical form: no split with one child, no
    /// split directly inside a split of the same direction, every split's
    /// sizes one per child and adding up to 100.
    fn tidy(&mut self) {
        let Node::Split(s) = self else {
            return;
        };
        for c in &mut s.children {
            c.tidy();
        }
        if s.sizes.len() != s.children.len() || s.sizes.contains(&0) {
            s.sizes = vec![1; s.children.len()];
        }
        // Lift same-direction children into this split, keeping their space.
        let mut weights = Vec::new();
        let mut children = Vec::new();
        for (c, size) in std::mem::take(&mut s.children).into_iter().zip(&s.sizes) {
            match c {
                Node::Split(inner) if inner.split == s.split => {
                    let total: u32 = inner.sizes.iter().sum::<u32>().max(1);
                    for (g, gs) in inner.children.into_iter().zip(inner.sizes) {
                        weights.push(*size as f64 * gs as f64 / total as f64);
                        children.push(g);
                    }
                }
                other => {
                    weights.push(*size as f64);
                    children.push(other);
                }
            }
        }
        match children.len() {
            0 => *self = Node::Pane(0),
            1 => *self = children.pop().unwrap_or_default(),
            _ => {
                let weights: Vec<f64> = weights.iter().map(|w| w.max(0.01)).collect();
                s.sizes = normalize_split(&weights).unwrap_or_else(|_| vec![1; children.len()]);
                s.children = children;
            }
        }
    }

    /// Every pane's rectangle (x, y, width, height) in percent of the stage.
    fn rects(&self, x: f64, y: f64, w: f64, h: f64, out: &mut Vec<(usize, [f64; 4])>) {
        match self {
            Node::Pane(p) => out.push((*p, [x, y, w, h])),
            Node::Split(s) => {
                let mut at = 0.0;
                for (c, size) in s.children.iter().zip(&s.sizes) {
                    let part = *size as f64 / 100.0;
                    match s.split {
                        Axis::Right => c.rects(x + at * w, y, part * w, h, out),
                        Axis::Down => c.rects(x, y + at * h, w, part * h, out),
                    }
                    at += part;
                }
            }
        }
    }

    fn describe(&self) -> String {
        match self {
            Node::Pane(p) => p.to_string(),
            Node::Split(s) => {
                let parts: Vec<String> = s
                    .children
                    .iter()
                    .zip(&s.sizes)
                    .map(|(c, size)| format!("{size}% {}", c.describe()))
                    .collect();
                let word = match s.split {
                    Axis::Right => "right",
                    Axis::Down => "down",
                };
                format!("{word}[{}]", parts.join(", "))
            }
        }
    }
}

/// `sizes` with a newcomer inserted at `at`, taking its room as `room` says
/// (`near` is the child it was placed beside).
fn grow(sizes: &[u32], near: usize, at: usize, room: Room) -> Vec<u32> {
    let mut w: Vec<f64> = sizes.iter().map(|s| *s as f64).collect();
    let new = match room {
        Room::Of(share) => {
            let taken = w[near] * share.clamp(1.0, 99.0) / 100.0;
            w[near] -= taken;
            taken
        }
        Room::Even => {
            let k = (w.len() + 1) as f64;
            w.iter_mut().for_each(|s| *s *= (k - 1.0) / k);
            100.0 / k
        }
    };
    w.insert(at, new);
    let w: Vec<f64> = w.iter().map(|s| s.max(0.01)).collect();
    normalize_split(&w).unwrap_or_else(|_| vec![1; w.len()])
}

/// What `apps.layout` (or an older layout file) stores: the tree, or the old
/// grid of rows (`columns`, `widths` per window, `heights` per row).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedLayout {
    pub columns: Option<usize>,
    pub tree: Option<Node>,
    pub widths: Option<Vec<u32>>,
    pub heights: Option<Vec<u32>>,
}

impl Windows {
    /// How many windows are on screen, the app's own included.
    pub fn count(&self) -> usize {
        1 + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.extra.is_empty()
    }

    /// The rules every change keeps: every window 0, 1, … appears in the tree
    /// exactly once; every split has two or more children, one size each,
    /// adding up to 100, and no child split runs the same way as its parent.
    pub fn check(&self) -> Result<(), String> {
        let mut panes = self.tree.panes();
        panes.sort_unstable();
        if panes != (0..self.count()).collect::<Vec<_>>() {
            return Err(format!(
                "The tree must hold windows 0 to {} once each.",
                self.count() - 1
            ));
        }
        let mut bad = None;
        self.tree.walk(&mut |n| {
            if let Node::Split(s) = n {
                if s.children.len() < 2
                    || s.sizes.len() != s.children.len()
                    || !adds_to_100(&s.sizes)
                {
                    bad =
                        Some("Every split needs two or more children with sizes adding up to 100.");
                }
                if s.children
                    .iter()
                    .any(|c| matches!(c, Node::Split(i) if i.split == s.split))
                {
                    bad = Some("A split cannot hold a split of the same direction.");
                }
            }
        });
        if self.pending.is_some_and(|p| p.beside >= self.count()) {
            bad = Some("The room waiting for a window is next to a window that is gone.");
        }
        bad.map_or(Ok(()), |b| Err(b.into()))
    }

    /// Keep room next to `place.beside` for the next new window (a split
    /// button, `/w below 1`). Replaces any room kept before.
    pub fn make_room(&mut self, place: Place) -> Result<(), String> {
        self.known(place.beside)?;
        self.pending = Some(place);
        Ok(())
    }

    /// Tidy the tree after a change, and make sure the rules hold (in debug builds).
    fn settle(&mut self) {
        self.tree.tidy();
        if self.check().is_err() {
            // Only a damaged tree from outside gets here: start again as a grid.
            self.tree = grid(self.count(), self.columns, None, None);
        }
        debug_assert_eq!(self.check(), Ok(()), "{:?}", self.tree);
    }

    /// The grid row lengths while the screen is still a plain grid of
    /// `columns` (windows in reading order, every row but the last full);
    /// `None` once someone placed a window themselves.
    fn grid_rows(&self) -> Option<Vec<usize>> {
        let row = |n: &Node| -> Option<usize> {
            match n {
                Node::Pane(_) => Some(1),
                Node::Split(s)
                    if s.split == Axis::Right
                        && s.children.iter().all(|c| matches!(c, Node::Pane(_))) =>
                {
                    Some(s.children.len())
                }
                _ => None,
            }
        };
        let rows: Vec<usize> = match &self.tree {
            Node::Split(s) if s.split == Axis::Down => {
                s.children.iter().map(row).collect::<Option<_>>()?
            }
            other => vec![row(other)?],
        };
        let panes = self.tree.panes(); // the new window is not in the tree yet
        let in_order = panes == (0..panes.len()).collect::<Vec<_>>();
        let full = rows.split_last().is_some_and(|(last, rest)| {
            *last <= self.columns && rest.iter().all(|r| *r == self.columns)
        });
        (in_order && full).then_some(rows)
    }

    /// Place the new window `n` where nobody asked for a spot: in the grid
    /// while there is one, otherwise by splitting the largest pane along its
    /// longer side.
    fn auto_place(&mut self, n: usize) {
        if let Some(rows) = self.grid_rows() {
            let last = *rows.last().unwrap_or(&0);
            if last < self.columns {
                let path = self.tree.path_of(n - 1).unwrap_or_default();
                self.tree.insert_near(&path, Side::Right, n, Room::Even);
            } else {
                self.tree.insert_near(&[], Side::Below, n, Room::Even);
            }
            return;
        }
        let mut rects = Vec::new();
        self.tree.rects(0.0, 0.0, 100.0, 100.0, &mut rects);
        let area = |r: &[f64; 4]| r[2] * STAGE_ASPECT * r[3];
        let Some((p, r)) = rects
            .iter()
            .max_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
        else {
            return;
        };
        let side = if r[2] * STAGE_ASPECT >= r[3] {
            Side::Right
        } else {
            Side::Below
        };
        let path = self.tree.path_of(*p).unwrap_or_default();
        self.tree.insert_near(&path, side, n, Room::Of(50.0));
    }

    fn known(&self, window: usize) -> Result<(), String> {
        if window >= self.count() {
            let last = self.count() - 1;
            return Err(match last {
                0 => "Only window 0 (the app) is on screen.".to_string(),
                _ => format!("There is no window {window}; the windows on screen are 0 to {last}."),
            });
        }
        Ok(())
    }

    /// Open window `index` with `window`: replace the one there, or add one
    /// at the end when `index` is the next number. A new window goes next to
    /// `place.beside` when given (taking half of that pane), otherwise where
    /// `auto_place` puts it. `columns` is the grid width for a screen that
    /// has no extra window yet. Returns true when a window was added.
    pub fn set(
        &mut self,
        index: usize,
        window: Window,
        place: Option<Place>,
        columns: usize,
    ) -> Result<bool, String> {
        if index == 0 {
            return Err("Window 0 is the app itself; use render_ui for it.".into());
        }
        let count = self.count();
        if index > count {
            return Err(format!(
                "Windows are numbered one after another: {count} is the next one to open (there are {count} now)."
            ));
        }
        if index < count {
            self.extra[index - 1] = window;
            if let Some(p) = place {
                self.move_to(index, p)?;
            }
            return Ok(false);
        }
        if count + 1 > MAX_WINDOWS {
            return Err(format!("A screen holds at most {MAX_WINDOWS} windows."));
        }
        if let Some(p) = place {
            self.known(p.beside)?;
        }
        if self.is_empty() {
            self.columns = clamp_columns(columns);
        }
        self.extra.push(window);
        match place.or(self.pending.take()) {
            Some(p) => {
                let path = self.tree.path_of(p.beside).unwrap_or_default();
                self.tree.insert_near(&path, p.side, index, Room::Of(50.0));
            }
            None => self.auto_place(index),
        }
        self.settle();
        Ok(true)
    }

    /// Move window `n` next to `place.beside` (dragged onto its edge).
    pub fn move_to(&mut self, n: usize, place: Place) -> Result<(), String> {
        self.known(n)?;
        self.known(place.beside)?;
        if n == place.beside {
            return Err("A window cannot be placed next to itself.".into());
        }
        if self.tree == Node::Pane(n) || !self.tree.remove_pane(n) {
            return Err(format!("Window {n} cannot be moved."));
        }
        self.tree.tidy();
        let path = self.tree.path_of(place.beside).unwrap_or_default();
        self.tree.insert_near(&path, place.side, n, Room::Of(50.0));
        self.settle();
        Ok(())
    }

    /// Swap the places of windows `a` and `b` (dropped on the middle of the other).
    pub fn swap(&mut self, a: usize, b: usize) -> Result<(), String> {
        self.known(a)?;
        self.known(b)?;
        self.tree.walk_mut(&mut |n| {
            if let Node::Pane(p) = n {
                *p = if *p == a {
                    b
                } else if *p == b {
                    a
                } else {
                    *p
                };
            }
        });
        self.settle();
        Ok(())
    }

    /// Set the sizes of the split at `path` (one weight per child, scaled to 100).
    pub fn resize(&mut self, path: &[usize], weights: &[f64]) -> Result<(), String> {
        match self.tree.at_mut(path) {
            Some(Node::Split(s)) if s.children.len() == weights.len() => {
                s.sizes = normalize_split(weights)?;
            }
            Some(Node::Split(s)) => {
                return Err(format!(
                    "That split has {} parts; give one size for each.",
                    s.children.len()
                ))
            }
            _ => return Err("There is no split there.".into()),
        }
        self.settle();
        Ok(())
    }

    /// Give window `n` `percent` of the split it is in; the others there
    /// share the rest as before.
    pub fn set_share(&mut self, n: usize, percent: f64) -> Result<(), String> {
        self.known(n)?;
        let path = self.tree.path_of(n).unwrap_or_default();
        let Some((i, parent)) = path.split_last() else {
            return Err("The app is alone on screen; there is nothing to share.".into());
        };
        let Some(Node::Split(s)) = self.tree.at_mut(parent) else {
            return Err("There is no split there.".into());
        };
        let rest: f64 = (0..s.sizes.len())
            .filter(|j| j != i)
            .map(|j| s.sizes[j] as f64)
            .sum();
        let share = percent.clamp(1.0, 99.0);
        let weights: Vec<f64> = (0..s.sizes.len())
            .map(|j| {
                if j == *i {
                    share
                } else {
                    s.sizes[j] as f64 / rest.max(1.0) * (100.0 - share)
                }
            })
            .collect();
        s.sizes = normalize_split(&weights)?;
        self.settle();
        Ok(())
    }

    /// Close window `index` (1 or more); the windows after it move up one
    /// number, and its share goes to its neighbours.
    pub fn close(&mut self, index: usize) -> Result<(), String> {
        if index == 0 {
            return Err("Window 0 is the app itself and cannot be closed.".into());
        }
        if index > self.extra.len() {
            return Err(format!(
                "There is no window {index} (there are {} now).",
                self.count()
            ));
        }
        self.extra.remove(index - 1);
        self.pending = match self.pending {
            Some(p) if p.beside == index => None,
            Some(p) if p.beside > index => Some(Place {
                beside: p.beside - 1,
                ..p
            }),
            other => other,
        };
        self.tree.remove_pane(index);
        self.tree.walk_mut(&mut |n| {
            if let Node::Pane(p) = n {
                if *p > index {
                    *p -= 1;
                }
            }
        });
        self.settle();
        Ok(())
    }

    /// What is saved with the app: the screen without the windows the shell
    /// opened (`/w`); the others keep their places and numbers in order.
    pub fn persisted(&self) -> Windows {
        let mut kept = Windows {
            pending: None,
            ..self.clone()
        };
        for i in (1..=self.extra.len()).rev() {
            if self.extra[i - 1].shell {
                let _ = kept.close(i);
            }
        }
        kept
    }

    /// Close every extra window; the next screen starts with the columns setting again.
    pub fn close_all(&mut self) {
        *self = Windows::default();
    }

    /// Rebuild from what was stored (the library, or a layout file). A tree
    /// that does not fit the windows, or an old grid, becomes a grid, so the
    /// result always passes `check`.
    pub fn from_saved(extra: Vec<Window>, layout: SavedLayout) -> Windows {
        if extra.is_empty() {
            return Windows::default();
        }
        let columns = clamp_columns(layout.columns.unwrap_or(DEFAULT_COLUMNS));
        let n = extra.len() + 1;
        let mut windows = Windows {
            extra,
            columns,
            tree: grid(n, columns, layout.widths, layout.heights),
            pending: None,
        };
        if let Some(tree) = layout.tree {
            let mut from_tree = Windows {
                tree,
                ..windows.clone()
            };
            from_tree.tree.tidy();
            if from_tree.check().is_ok() {
                windows = from_tree;
            }
        }
        windows.settle();
        windows
    }

    /// Windows tiled as `tree` (one drawn in the Layouts card); `make(n)` makes
    /// window n for each pane after the first. A tree that breaks the rules is refused.
    pub fn from_tree(tree: Node, make: impl FnMut(usize) -> Window) -> Result<Windows, String> {
        let n = tree.panes().len();
        if n > MAX_WINDOWS {
            return Err(format!("A screen holds at most {MAX_WINDOWS} windows."));
        }
        let mut windows = Windows {
            extra: (1..n).map(make).collect(),
            tree,
            ..Windows::default()
        };
        windows.tree.tidy();
        windows.check()?;
        Ok(windows)
    }

    /// The layout as stored in `apps.layout`; `None` when there is only the app.
    pub fn layout_json(&self) -> Option<String> {
        (!self.is_empty()).then(|| self.layout_event().to_string())
    }

    /// The layout the host page needs to place the windows.
    pub fn layout_event(&self) -> Value {
        json!({ "columns": self.columns, "tree": self.tree, "pending": self.pending })
    }

    /// The tiling in words, for the model: `down[60% right[50% 0, 50% 1], 40% 2]`.
    pub fn describe(&self) -> String {
        self.tree.describe()
    }
}

/// The tree of an old grid: rows of `columns` windows with `widths` per
/// window and `heights` per row; sizes that do not fit become equal shares.
fn grid(n: usize, columns: usize, widths: Option<Vec<u32>>, heights: Option<Vec<u32>>) -> Node {
    let columns = columns.max(1);
    let widths = widths.filter(|w| w.len() == n && w.chunks(columns).all(adds_to_100));
    let rows: Vec<Node> = (0..n)
        .step_by(columns)
        .map(|start| {
            let end = (start + columns).min(n);
            let panes: Vec<Node> = (start..end).map(Node::Pane).collect();
            match panes.len() {
                1 => Node::Pane(start),
                k => {
                    let sizes = widths
                        .as_ref()
                        .map(|w| w[start..end].to_vec())
                        .unwrap_or_else(|| normalize_split(&vec![1.0; k]).unwrap_or_default());
                    Node::split(Axis::Right, sizes, panes)
                }
            }
        })
        .collect();
    let row_count = rows.len();
    let heights = heights
        .filter(|h| h.len() == row_count && adds_to_100(h))
        .unwrap_or_else(|| normalize_split(&vec![1.0; row_count]).unwrap_or_default());
    match row_count {
        1 => rows.into_iter().next().unwrap_or_default(),
        _ => Node::split(Axis::Down, heights, rows),
    }
}

/// Read `apps.layout`: `{"columns", "tree"}`, the older `{"columns",
/// "widths", "heights"}`, or the plain list of widths that version 9
/// databases migrated from a second window (one row).
pub fn parse_layout(text: &str) -> SavedLayout {
    let sizes = |v: &Value| -> Option<Vec<u32>> {
        v.as_array()?
            .iter()
            .map(|n| n.as_u64().map(|n| n as u32))
            .collect()
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(o)) => SavedLayout {
            columns: o.get("columns").and_then(Value::as_u64).map(|c| c as usize),
            tree: o
                .get("tree")
                .and_then(|t| serde_json::from_value(t.clone()).ok()),
            widths: o.get("widths").and_then(sizes),
            heights: o.get("heights").and_then(sizes),
        },
        Ok(v @ Value::Array(_)) => SavedLayout {
            columns: Some(MAX_COLUMNS),
            widths: sizes(&v),
            ..SavedLayout::default()
        },
        _ => SavedLayout::default(),
    }
}

// MARK: split_ui

/// The optional `window` argument (0 is the app itself, 1, 2, … the extra
/// windows): `default` when it is left out.
pub fn window_arg(input: &Value, default: usize) -> Result<usize, String> {
    match &input["window"] {
        Value::Null => Ok(default),
        v => v
            .as_u64()
            .map(|n| n as usize)
            .filter(|n| *n < MAX_WINDOWS)
            .ok_or_else(|| {
                "`window` must be a window number: 0 for the app itself, 1, 2, … for the others."
                    .into()
            }),
    }
}

/// `beside` + `side`: where a window goes, or `None` when neither is given.
pub fn place_arg(input: &Value) -> Result<Option<Place>, String> {
    let beside = &input["beside"];
    let side = &input["side"];
    if beside.is_null() && side.is_null() {
        return Ok(None);
    }
    let beside = beside
        .as_u64()
        .map(|n| n as usize)
        .ok_or("`beside` must be a window number (0 is the app) and goes with `side`.")?;
    let side = side
        .as_str()
        .and_then(Side::parse)
        .ok_or_else(|| format!("`side` must be {} and goes with `beside`.", Side::WORDS))?;
    Ok(Some(Place { beside, side }))
}

/// `share`: percent of the space, or `None`.
pub fn share_arg(input: &Value) -> Result<Option<f64>, String> {
    match &input["share"] {
        Value::Null => Ok(None),
        v => v
            .as_f64()
            .filter(|n| (5.0..=95.0).contains(n))
            .map(Some)
            .ok_or_else(|| "`share` must be a percentage from 5 to 95.".into()),
    }
}

/// What a `split_ui` call changed, for the host to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitChange {
    /// Window n was opened, or replaced with new HTML.
    Opened(usize),
    /// Window n was closed; the ones after it moved up one number.
    Closed(usize),
    /// Every extra window was closed.
    ClosedAll,
    /// Windows were moved or resized.
    Arranged,
}

/// `split_ui`: open, replace, move, resize or close the extra windows, all or
/// nothing. `columns` is the grid width a screen with no extra windows starts
/// with. Returns what changed and the result the model gets.
pub fn split_ui(
    screen: &mut Windows,
    input: &Value,
    columns: usize,
) -> Result<(SplitChange, String), String> {
    if !input["widths"].is_null() || !input["heights"].is_null() {
        return Err("`widths` and `heights` are not used any more: place a window with `beside` + `side`, and size it with `share`.".into());
    }
    let place = place_arg(input)?;
    let share = share_arg(input)?;
    let has_window = input.get("window").is_some_and(|w| !w.is_null());
    if input["close"].as_bool() == Some(true) {
        if has_window {
            let index = window_arg(input, 1)?;
            screen.close(index)?;
            return Ok((
                SplitChange::Closed(index),
                format!("Window {index} is closed. {}", screen_note(screen)),
            ));
        }
        screen.close_all();
        return Ok((
            SplitChange::ClosedAll,
            "Every extra window is closed; only the app is on screen.".into(),
        ));
    }
    let mut next = screen.clone();
    if let Some(html) = input["html"].as_str().filter(|h| !h.trim().is_empty()) {
        let index = window_arg(input, 1)?;
        let title =
            crate::library::clean_title(input["title"].as_str().unwrap_or_default(), html, "");
        let window = Window {
            title,
            html: html.to_string(),
            shell: false,
        };
        next.set(index, window, place, columns)?;
        if let Some(share) = share {
            next.set_share(index, share)?;
        }
        *screen = next;
        return Ok((
            SplitChange::Opened(index),
            format!("Window {index} is open. {}", screen_note(screen)),
        ));
    }
    if !has_window || (place.is_none() && share.is_none()) {
        return Err("Give `html` to open a window, `window` with `beside` + `side` to move it or with `share` to size it, or `close: true`.".into());
    }
    let index = window_arg(input, 1)?;
    if let Some(p) = place {
        next.move_to(index, p)?;
    }
    if let Some(share) = share {
        next.set_share(index, share)?;
    }
    *screen = next;
    Ok((SplitChange::Arranged, screen_note(screen)))
}

/// `read_window`: the title and HTML document window `window` shows, so the
/// model can change, connect or merge a window it did not write in this
/// conversation. `app` is window 0's (title, html), when the host knows it.
pub fn read_window(
    screen: &Windows,
    input: &Value,
    app: Option<(&str, &str)>,
) -> Result<String, String> {
    if input["window"].is_null() {
        return Err("Give `window`: 0 for the app itself, 1, 2, … for the others.".into());
    }
    let index = window_arg(input, 0)?;
    let (title, html) = match index {
        0 => app.ok_or("Window 0's page is not available here.")?,
        k => screen
            .extra
            .get(k - 1)
            .map(|w| (w.title.as_str(), w.html.as_str()))
            .ok_or_else(|| format!("There is no window {k}. {}", screen_note(screen)))?,
    };
    Ok(format!(
        "Window {index} (\"{title}\") shows this HTML document:\n\n{html}"
    ))
}

/// What the model is told after the windows changed.
pub fn screen_note(screen: &Windows) -> String {
    if screen.is_empty() {
        return "Only window 0 (the app) is on screen.".into();
    }
    format!(
        "{} windows (0 is the app), tiled as {}.{}",
        screen.count(),
        screen.describe(),
        room_note(screen)
    )
}

/// Room the user made for the next window, in words for the model.
pub fn room_note(screen: &Windows) -> String {
    screen.pending.map_or(String::new(), |p| {
        format!(
            " The user made room {} window {} for the next window: a new window opened without `beside` goes there.",
            p.side.words(),
            p.beside
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(name: &str) -> Window {
        Window {
            title: name.into(),
            html: format!("<p>{name}</p>"),
            shell: false,
        }
    }

    fn at(beside: usize, side: Side) -> Option<Place> {
        Some(Place { beside, side })
    }

    #[test]
    fn normalizes_to_whole_percent() {
        assert_eq!(normalize(&[60.0, 40.0]).unwrap(), vec![60, 40]);
        assert_eq!(normalize(&[1.0, 3.0]).unwrap(), vec![25, 75]);
        assert_eq!(normalize(&[1.0, 1.0, 1.0]).unwrap(), vec![34, 33, 33]);
        // Nothing is squeezed below the minimum.
        assert_eq!(normalize(&[99.0, 1.0]).unwrap(), vec![95, 5]);
        assert_eq!(normalize(&[1.0; 7]).unwrap().iter().sum::<u32>(), 100);
        assert!(normalize(&[]).is_err());
        assert!(normalize(&[1.0, 0.0]).is_err());
        assert!(normalize(&[1.0, f64::NAN]).is_err());
        assert!(normalize(&[1.0; MAX_COLUMNS + 1]).is_err());
        assert_eq!(
            normalize(&[1.0; MAX_COLUMNS]).unwrap(),
            vec![5; MAX_COLUMNS]
        );
        // A split of more than 20 still fits.
        assert_eq!(
            normalize_split(&[1.0; MAX_WINDOWS]).unwrap(),
            vec![1; MAX_WINDOWS]
        );
    }

    #[test]
    fn fills_a_grid_of_four_by_default() {
        let mut s = Windows::default();
        assert_eq!((s.count(), s.columns, s.describe()), (1, 4, "0".into()));
        assert!(s.set(0, w("x"), None, 4).is_err());
        assert!(s.set(2, w("x"), None, 4).is_err()); // not the next number
        assert!(s.set(1, w("a"), None, 4).unwrap());
        assert_eq!(s.describe(), "right[50% 0, 50% 1]");
        s.set(2, w("b"), None, 4).unwrap();
        s.set(3, w("c"), None, 4).unwrap();
        assert_eq!(s.describe(), "right[25% 0, 25% 1, 25% 2, 25% 3]");
        // The fifth window starts a second row and has all of it.
        s.set(4, w("d"), None, 4).unwrap();
        assert_eq!(
            s.describe(),
            "down[50% right[25% 0, 25% 1, 25% 2, 25% 3], 50% 4]"
        );
        s.set(5, w("e"), None, 4).unwrap();
        assert_eq!(
            s.describe(),
            "down[50% right[25% 0, 25% 1, 25% 2, 25% 3], 50% right[50% 4, 50% 5]]"
        );
    }

    #[test]
    fn the_columns_setting_applies_to_a_new_screen_only() {
        let mut s = Windows::default();
        s.set(1, w("a"), None, 2).unwrap();
        s.set(2, w("b"), None, 99).unwrap(); // already stamped with 2
        assert_eq!(
            (s.columns, s.describe()),
            (2, "down[50% right[50% 0, 50% 1], 50% 2]".into())
        );
        let mut one = Windows::default();
        one.set(1, w("a"), None, 1).unwrap();
        assert_eq!(one.describe(), "down[50% 0, 50% 1]");
        let mut wide = Windows::default();
        wide.set(1, w("a"), None, 500).unwrap();
        assert_eq!(wide.columns, MAX_COLUMNS);
    }

    #[test]
    fn splits_a_column_into_rows() {
        // 0 | 1, then 2 below 0: the left column holds two rows, 1 stays tall.
        let mut s = Windows::default();
        s.set(1, w("a"), None, 4).unwrap();
        s.set(2, w("b"), at(0, Side::Below), 4).unwrap();
        assert_eq!(s.describe(), "right[50% down[50% 0, 50% 2], 50% 1]");
        // Left and above put the newcomer first; it takes half of its neighbour.
        s.set(3, w("c"), at(2, Side::Left), 4).unwrap();
        assert_eq!(
            s.describe(),
            "right[50% down[50% 0, 50% right[50% 3, 50% 2]], 50% 1]"
        );
        s.set(4, w("d"), at(1, Side::Above), 4).unwrap();
        assert_eq!(
            s.describe(),
            "right[50% down[50% 0, 50% right[50% 3, 50% 2]], 50% down[50% 4, 50% 1]]"
        );
        // A sibling in a split that already runs that way shares the neighbour's room.
        s.set(5, w("e"), at(1, Side::Below), 4).unwrap();
        assert_eq!(
            s.describe(),
            "right[50% down[50% 0, 50% right[50% 3, 50% 2]], 50% down[50% 4, 25% 1, 25% 5]]"
        );
        // Room made in advance is used by the next window placed nowhere in particular.
        let mut r = s.clone();
        assert!(r
            .make_room(Place {
                beside: 9,
                side: Side::Left
            })
            .is_err());
        r.make_room(Place {
            beside: 0,
            side: Side::Right,
        })
        .unwrap();
        r.set(6, w("f"), None, 4).unwrap();
        assert_eq!(r.tree.path_of(6), Some(vec![0, 0, 1]));
        assert_eq!(r.pending, None);
        // Once placed by hand, new windows split the largest pane.
        s.set(6, w("f"), None, 4).unwrap();
        assert_eq!(s.check(), Ok(()));
        assert!(s
            .set(7, w("g"), at(9, Side::Right), 4)
            .unwrap_err()
            .contains("0 to 6"));
    }

    #[test]
    fn closes_moves_swaps_and_resizes() {
        let mut s = Windows::default();
        s.set(1, w("a"), None, 4).unwrap();
        s.set(2, w("b"), at(0, Side::Below), 4).unwrap();
        s.set(3, w("c"), at(1, Side::Below), 4).unwrap();
        assert_eq!(
            s.describe(),
            "right[50% down[50% 0, 50% 2], 50% down[50% 1, 50% 3]]"
        );
        // Closing gives the room back and renumbers the later windows (and kept room).
        s.make_room(Place {
            beside: 3,
            side: Side::Left,
        })
        .unwrap();
        s.close(2).unwrap();
        assert_eq!(
            s.pending,
            Some(Place {
                beside: 2,
                side: Side::Left
            })
        );
        s.pending = None;
        assert_eq!(s.describe(), "right[50% 0, 50% down[50% 1, 50% 2]]");
        assert_eq!(
            s.extra.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(),
            ["a", "c"]
        );
        // Moving takes the window out and puts it beside another.
        s.move_to(
            2,
            Place {
                beside: 0,
                side: Side::Above,
            },
        )
        .unwrap();
        assert_eq!(s.describe(), "right[50% down[50% 2, 50% 0], 50% 1]");
        assert!(s
            .move_to(
                1,
                Place {
                    beside: 1,
                    side: Side::Left
                }
            )
            .is_err());
        s.swap(0, 1).unwrap();
        assert_eq!(s.describe(), "right[50% down[50% 2, 50% 1], 50% 0]");
        // Resizing one split, or giving one window a share.
        s.resize(&[], &[70.0, 30.0]).unwrap();
        s.resize(&[0], &[1.0, 3.0]).unwrap();
        assert_eq!(s.describe(), "right[70% down[25% 2, 75% 1], 30% 0]");
        assert!(s.resize(&[0], &[1.0]).is_err());
        assert!(s.resize(&[1], &[1.0, 1.0]).is_err()); // a pane, not a split
        s.set_share(0, 40.0).unwrap();
        assert_eq!(s.describe(), "right[60% down[25% 2, 75% 1], 40% 0]");
        // Replacing a window keeps its place unless a new place is given.
        assert!(!s.set(1, w("a2"), None, 4).unwrap());
        assert_eq!(s.describe(), "right[60% down[25% 2, 75% 1], 40% 0]");
        assert!(!s.set(1, w("a3"), at(0, Side::Right), 4).unwrap());
        assert_eq!(s.describe(), "right[60% 2, 20% 0, 20% 1]");
        for _ in 0..2 {
            s.close(1).unwrap();
        }
        assert_eq!(s, Windows::default());
        assert!(s.close(1).is_err());
        assert!(s.close(0).is_err());
    }

    #[test]
    fn dragging_a_window_keeps_every_app() {
        let mut s = Windows::default();
        s.set(1, w("a"), None, 4).unwrap();
        let apps = s.extra.clone();
        let mut place =
            |n, beside, side| s.move_to(n, Place { beside, side }).map(|_| s.describe());
        // The app's window moves like any other, and the room goes where it lands.
        assert_eq!(place(0, 1, Side::Below).unwrap(), "down[50% 1, 50% 0]");
        assert_eq!(place(1, 0, Side::Right).unwrap(), "right[50% 0, 50% 1]");
        s.set(2, w("b"), at(1, Side::Below), 4).unwrap();
        assert_eq!(s.describe(), "right[50% 0, 50% down[50% 1, 50% 2]]");
        s.swap(0, 2).unwrap();
        assert_eq!(s.describe(), "right[50% 2, 50% down[50% 1, 50% 0]]");
        assert_eq!(s.extra[..1], apps[..]);
        assert_eq!(s.extra[1].title, "b");
    }

    #[test]
    fn shell_windows_are_not_persisted() {
        let mut s = Windows::default();
        s.set(1, w("a"), None, 4).unwrap();
        assert_eq!(s.persisted(), s);
        s.set(
            2,
            Window {
                shell: true,
                ..w("shell")
            },
            at(1, Side::Below),
            4,
        )
        .unwrap();
        s.set(3, w("b"), None, 4).unwrap();
        let kept = s.persisted();
        assert_eq!(
            kept.extra
                .iter()
                .map(|x| x.title.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(kept.check(), Ok(()));
        let mut only = Windows::default();
        only.set(
            1,
            Window {
                shell: true,
                ..w("s")
            },
            None,
            4,
        )
        .unwrap();
        assert_eq!(only.persisted(), Windows::default());
    }

    #[test]
    fn stores_and_rebuilds_the_layout() {
        let mut s = Windows::default();
        s.set(1, w("a"), None, 3).unwrap();
        s.set(2, w("b"), at(0, Side::Below), 3).unwrap();
        s.resize(&[], &[3.0, 1.0]).unwrap();
        let saved = parse_layout(&s.layout_json().unwrap());
        assert_eq!(Windows::from_saved(s.extra.clone(), saved), s);
        assert_eq!(Windows::default().layout_json(), None);

        // A version 9 migration left a plain list: one row.
        let old = Windows::from_saved(vec![w("a")], parse_layout("[65,35]"));
        assert_eq!(
            (old.columns, old.describe()),
            (MAX_COLUMNS, "right[65% 0, 35% 1]".into())
        );
        // The grid layouts saved before the tree keep their arrangement.
        let grid = parse_layout(r#"{"columns":2,"widths":[60,40,100],"heights":[70,30]}"#);
        let g = Windows::from_saved(vec![w("a"), w("b")], grid);
        assert_eq!(g.describe(), "down[70% right[60% 0, 40% 1], 30% 2]");
        let no_heights = parse_layout(r#"{"columns":2,"widths":[50,50,100]}"#);
        assert_eq!(
            Windows::from_saved(vec![w("a"), w("b")], no_heights).describe(),
            "down[50% right[50% 0, 50% 1], 50% 2]"
        );
        // A tree that does not fit the windows falls back to the grid.
        let wrong = parse_layout(
            r#"{"columns":4,"tree":{"split":"right","sizes":[50,50],"children":[0,7]}}"#,
        );
        assert_eq!(
            Windows::from_saved(vec![w("a")], wrong).describe(),
            "right[50% 0, 50% 1]"
        );
        // Same-direction nesting from outside is flattened, keeping each pane's room.
        let nested = parse_layout(
            r#"{"tree":{"split":"right","sizes":[50,50],"children":[0,{"split":"right","sizes":[50,50],"children":[1,2]}]}}"#,
        );
        assert_eq!(
            Windows::from_saved(vec![w("a"), w("b")], nested).describe(),
            "right[50% 0, 25% 1, 25% 2]"
        );
        assert_eq!(
            Windows::from_saved(vec![], SavedLayout::default()),
            Windows::default()
        );
        assert_eq!(parse_layout("nonsense"), SavedLayout::default());
    }

    #[test]
    fn every_change_keeps_the_rules() {
        // A small deterministic generator: no extra dependency for one test.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let sides = [Side::Right, Side::Left, Side::Below, Side::Above];
        for round in 0..300 {
            let mut s = Windows::default();
            let columns = 1 + round % 5;
            for _ in 0..40 {
                let window = Window {
                    shell: next(3) == 0,
                    ..w("x")
                };
                let place = (next(2) == 0).then(|| Place {
                    beside: next(s.count()),
                    side: sides[next(4)],
                });
                let _ = match next(8) {
                    0..=2 => s.set(s.count(), window, place, columns),
                    3 if !s.is_empty() => s.close(1 + next(s.extra.len())).map(|_| false),
                    4 => s
                        .move_to(
                            next(s.count()),
                            Place {
                                beside: next(s.count()),
                                side: sides[next(4)],
                            },
                        )
                        .map(|_| false),
                    5 => s.swap(next(s.count()), next(s.count())).map(|_| false),
                    6 => s
                        .set_share(next(s.count()), 1.0 + next(98) as f64)
                        .map(|_| false),
                    _ => {
                        let mut path = Vec::new();
                        let mut node = &s.tree;
                        while let Node::Split(sp) = node {
                            if next(2) == 0 {
                                break;
                            }
                            let i = next(sp.children.len());
                            if matches!(sp.children[i], Node::Pane(_)) {
                                break;
                            }
                            path.push(i);
                            node = &sp.children[i];
                        }
                        let parts = match node {
                            Node::Split(sp) => sp.children.len(),
                            Node::Pane(_) => 2,
                        };
                        let weights: Vec<f64> = (0..parts).map(|_| 1.0 + next(50) as f64).collect();
                        s.resize(&path, &weights).map(|_| false)
                    }
                };
                assert_eq!(s.check(), Ok(()), "{:?}", s.tree);
                assert_eq!(s.persisted().check(), Ok(()));
                let back = Windows::from_saved(
                    s.extra.clone(),
                    parse_layout(&s.layout_json().unwrap_or_default()),
                );
                assert_eq!(back.tree, s.tree);
            }
        }
    }

    #[test]
    fn split_ui_opens_moves_and_closes() {
        let mut s = Windows::default();
        let (c, note) = split_ui(&mut s, &json!({"html": "<p>a</p>", "title": "A"}), 4).unwrap();
        assert_eq!(c, SplitChange::Opened(1));
        assert!(note.starts_with("Window 1 is open. 2 windows"), "{note}");
        let (c, _) = split_ui(
            &mut s,
            &json!({"html": "<p>b</p>", "window": 2, "beside": 0, "side": "below", "share": 30}),
            4,
        )
        .unwrap();
        assert_eq!(c, SplitChange::Opened(2));
        assert_eq!(s.count(), 3);
        // all or nothing: a bad share leaves the screen as it was
        let before = s.clone();
        assert!(split_ui(
            &mut s,
            &json!({"window": 1, "beside": 2, "side": "left", "share": 1}),
            4
        )
        .is_err());
        assert_eq!(s, before);
        let (c, _) = split_ui(
            &mut s,
            &json!({"window": 1, "beside": 2, "side": "left"}),
            4,
        )
        .unwrap();
        assert_eq!(c, SplitChange::Arranged);
        assert!(s.check().is_ok());
        let (c, _) = split_ui(&mut s, &json!({"close": true, "window": 1}), 4).unwrap();
        assert_eq!(c, SplitChange::Closed(1));
        assert_eq!(s.extra[0].html, "<p>b</p>");
        assert_eq!(
            split_ui(&mut s, &json!({"close": true}), 4).unwrap().0,
            SplitChange::ClosedAll
        );
        assert!(s.is_empty());
        assert!(split_ui(&mut s, &json!({"window": 1}), 4).is_err());
        assert!(split_ui(&mut s, &json!({"widths": [50, 50]}), 4).is_err());
    }

    #[test]
    fn read_window_returns_the_page() {
        let mut s = Windows::default();
        split_ui(&mut s, &json!({"html": "<p>a</p>", "title": "A"}), 4).unwrap();
        let app = Some(("Main", "<p>main</p>"));
        let one = read_window(&s, &json!({"window": 1}), app).unwrap();
        assert!(one.contains("\"A\"") && one.ends_with("<p>a</p>"));
        assert!(read_window(&s, &json!({"window": 0}), app)
            .unwrap()
            .ends_with("<p>main</p>"));
        assert!(read_window(&s, &json!({"window": 0}), None).is_err());
        assert!(read_window(&s, &json!({"window": 2}), app).is_err());
        assert!(read_window(&s, &json!({}), app).is_err());
    }

    #[test]
    fn window_arguments() {
        assert_eq!(window_arg(&json!({"window": 0}), 1).unwrap(), 0);
        assert_eq!(window_arg(&json!({"window": 7}), 1).unwrap(), 7);
        assert_eq!(window_arg(&json!({}), 1).unwrap(), 1);
        assert!(window_arg(&json!({"window": -1}), 0).is_err());
        assert!(window_arg(&json!({"window": 1.5}), 0).is_err());
        assert!(window_arg(&json!({"window": "0"}), 0).is_err());
        assert!(window_arg(&json!({"window": 100}), 0).is_err());
        assert_eq!(place_arg(&json!({})).unwrap(), None);
        assert_eq!(
            place_arg(&json!({"beside": 1, "side": "Below"})).unwrap(),
            Some(Place {
                beside: 1,
                side: Side::Below
            })
        );
        assert!(place_arg(&json!({"beside": 1})).is_err());
        assert!(place_arg(&json!({"side": "left"})).is_err());
        assert!(place_arg(&json!({"beside": 1, "side": "north"}))
            .unwrap_err()
            .contains("right, left, below or above"));
        assert_eq!(share_arg(&json!({"share": 30})).unwrap(), Some(30.0));
        assert!(share_arg(&json!({"share": 2})).is_err());
    }
}
