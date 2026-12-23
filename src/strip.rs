//! The scrolling strip: columns laid side by side on an endless row that slides under the viewport.
//!
//! The rules here (slot rounding, reveal by the shortest distance, centering policies, wide-column panning, snap points)
//! follow Umbriel's `ScrollingLayout` (MIT, https://github.com/noctalia-dev/umbriel).
//!
//! All positions are in strip space: x = 0 is the left edge of the first column of a strip that fills the viewport, and
//! `scroll` is the strip position shown at the viewport's left edge.

use crate::geometry::{Insets, Rect, WindowId};

pub const MIN_FRACTION: f64 = 0.1;
/// The widest a column may be set: four viewports.
pub const MAX_FRACTION: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterFocused {
    #[default]
    Never,
    Always,
    OnOverflow,
}

/// Everything about the screen and the configuration that the strip needs to turn fractions into points.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// Viewport size: the usable area less struts and the outer gap.
    pub w: f64,
    pub h: f64,
    pub gap: f64,
    /// What a column maximized to edges covers beyond the viewport on each side.
    pub pad: Insets,
    pub center_underfull: bool,
    pub center_focused: CenterFocused,
    pub default_fraction: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: WindowId,
    /// Share of the column height, relative to the other rows.
    pub weight: f64,
    /// Smallest size the application was seen to accept.
    pub min_w: f64,
    pub min_h: f64,
    /// Width of the column this row was consumed from, restored when it is expelled again.
    pub remembered: Option<f64>,
}

impl Row {
    fn new(id: WindowId) -> Self {
        Row { id, weight: 1.0, min_w: 0.0, min_h: 0.0, remembered: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RestBeforeFill {
    offset: f64,
    centered: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub rows: Vec<Row>,
    pub fraction: f64,
    /// Set while the column is maximized: the fraction to return to.
    pub saved_fraction: Option<f64>,
    /// Maximized to edges: covers struts and gaps too.
    pub edges: bool,
    /// Most recently focused row, restored when focus comes back.
    pub active: usize,
    rest_before_fill: Option<RestBeforeFill>,
}

impl Column {
    fn single(row: Row, fraction: f64) -> Self {
        Column { rows: vec![row], fraction, saved_fraction: None, edges: false, active: 0, rest_before_fill: None }
    }
    pub fn base_fraction(&self) -> f64 {
        self.saved_fraction.unwrap_or(self.fraction)
    }
    pub fn active_id(&self) -> WindowId {
        self.rows[self.active.min(self.rows.len() - 1)].id
    }
    fn min_width(&self) -> f64 {
        self.rows.iter().fold(0.0, |m, r| r.min_w.max(m))
    }
    fn take_row(&mut self, row: usize) -> Row {
        let taken = self.rows.remove(row);
        if self.active > row || self.active >= self.rows.len() {
            self.active = self.active.saturating_sub(1);
        }
        taken
    }
    fn put_row(&mut self, at: usize, row: Row) {
        let at = at.min(self.rows.len());
        if at <= self.active && !self.rows.is_empty() {
            self.active += 1;
        }
        self.rows.insert(at, row);
    }
    fn average_weight(&self) -> f64 {
        if self.rows.is_empty() {
            1.0
        } else {
            self.rows.iter().map(|r| r.weight).sum::<f64>() / self.rows.len() as f64
        }
    }
}

/// Which neighbor stands in for the side focus came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    None,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Prev,
    Next,
}

impl Dir {
    pub fn step(self, index: usize, len: usize) -> Option<usize> {
        match self {
            Dir::Prev => index.checked_sub(1),
            Dir::Next => (index + 1 < len).then_some(index + 1),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Strip {
    pub columns: Vec<Column>,
    scroll: f64,
    /// The strip rests centered on a column, possibly past its ends.
    centered_rest: bool,
    /// The centering came from the on_overflow policy rather than from an explicit column-center.
    policy_centered: bool,
    last_focused: Option<usize>,
    side: Side,
}

impl Strip {
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }
    pub fn scroll(&self) -> f64 {
        self.scroll
    }
    pub fn locate(&self, id: WindowId) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(c, col)| col.rows.iter().position(|r| r.id == id).map(|r| (c, r)))
    }
    pub fn column_of(&self, id: WindowId) -> Option<usize> {
        self.locate(id).map(|(c, _)| c)
    }
    pub fn ids(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.columns.iter().flat_map(|c| c.rows.iter().map(|r| r.id))
    }

    // ---- Geometry -------------------------------------------------------------------------------------------------

    pub fn width(&self, index: usize, v: &View) -> f64 {
        let col = &self.columns[index];
        if col.edges {
            return v.w + v.pad.left + v.pad.right;
        }
        // Round slot boundaries rather than widths, so fractions that add up to one fill the viewport exactly. A
        // maximized column keeps its normal slot here, so toggling it does not re-round the columns after it.
        let slot = v.w + v.gap;
        let start: f64 = self.columns[..index].iter().map(|c| c.base_fraction() * slot).sum();
        let width = (start + col.fraction * slot).round() - start.round() - v.gap;
        // An application minimum widens a column up to one viewport; only the user makes columns wider than that.
        let width = width.max(col.min_width().min(width.max(v.w)));
        width.clamp(1.0, (MAX_FRACTION * slot - v.gap).max(1.0))
    }

    pub fn total_width(&self, v: &View) -> f64 {
        if self.columns.is_empty() {
            return 0.0;
        }
        (0..self.columns.len()).map(|i| self.width(i, v) + v.gap).sum::<f64>() - v.gap
    }

    /// Left edge of a column. `index` may be one past the end.
    pub fn x(&self, index: usize, v: &View) -> f64 {
        let total = self.total_width(v);
        let lead = if v.center_underfull && total < v.w { ((v.w - total) / 2.0).floor() } else { 0.0 };
        lead + (0..index.min(self.columns.len())).map(|i| self.width(i, v) + v.gap).sum::<f64>()
    }

    pub fn max_scroll(&self, v: &View) -> f64 {
        (self.total_width(v) - v.w).max(0.0)
    }

    fn centered_scroll(&self, i: usize, v: &View) -> f64 {
        (self.x(i, v) - (v.w - self.width(i, v)) / 2.0).round()
    }

    /// The single offset at which a column maximized to edges covers the screen.
    fn cover_scroll(&self, i: usize, v: &View) -> f64 {
        self.x(i, v) + v.pad.left
    }

    /// Wider than the viewport and read by panning through it.
    fn pans(&self, i: usize, v: &View) -> bool {
        !self.columns[i].edges && self.width(i, v) > v.w
    }

    fn visible_at(&self, i: usize, scroll: f64, v: &View) -> bool {
        let x = self.x(i, v);
        x >= scroll && x + self.width(i, v) <= scroll + v.w
    }

    /// Offsets where a swipe can rest on a column: flush with the viewport's left and right edge.
    pub fn snaps(&self, i: usize, v: &View) -> [f64; 2] {
        let max = self.max_scroll(v);
        if self.columns[i].edges {
            return [self.cover_scroll(i, v); 2];
        }
        let x = self.x(i, v);
        [x.clamp(0.0, max), (x + self.width(i, v) - v.w).clamp(0.0, max)]
    }

    /// The range the strip rests inside. A centered rest may lie outside [0, max], but only as far as centering the
    /// first or last column does.
    pub fn bounds(&self, v: &View) -> (f64, f64) {
        let (mut low, mut high) = (0.0, self.max_scroll(v));
        if self.centered_rest && !self.columns.is_empty() {
            low = self.centered_scroll(0, v).min(low);
            high = self.centered_scroll(self.columns.len() - 1, v).max(high);
        }
        (low, high)
    }

    /// Frames of every window, in viewport space: (0, 0) is the viewport's top left corner.
    pub fn frames(&self, v: &View) -> Vec<(WindowId, Rect)> {
        let mut out = Vec::new();
        let mut x = self.x(0, v) - self.scroll;
        for (i, col) in self.columns.iter().enumerate() {
            let w = self.width(i, v);
            let (top, height) = if col.edges { (-v.pad.top, v.h + v.pad.top + v.pad.bottom) } else { (0.0, v.h) };
            let mut y = top;
            for (row, h) in col.rows.iter().zip(row_heights(&col.rows, height, v.gap)) {
                out.push((row.id, Rect::new(x, y, w, h)));
                y += h + v.gap;
            }
            x += w + v.gap;
        }
        out
    }

    // ---- Structure ------------------------------------------------------------------------------------------------

    /// Opens a column for `id` at `index`.
    pub fn insert(&mut self, id: WindowId, index: usize, fraction: f64) {
        self.insert_column(index, Column::single(Row::new(id), fraction.clamp(MIN_FRACTION, MAX_FRACTION)));
    }

    pub fn insert_column(&mut self, index: usize, column: Column) {
        let index = index.min(self.columns.len());
        self.columns.insert(index, column);
        if let Some(last) = self.last_focused.as_mut().filter(|l| **l >= index) {
            *last += 1;
        }
    }

    pub fn insert_row(&mut self, id: WindowId, column: usize, row: usize) {
        let Some(col) = self.columns.get_mut(column) else { return };
        let mut new = Row::new(id);
        new.weight = col.average_weight();
        col.put_row(row, new);
    }

    /// Takes a whole column out, sliding the strip so that what stays on screen does not jump.
    pub fn take_column(&mut self, index: usize, v: &View) -> Column {
        // Space hidden left of the viewport closes invisibly; visible space closes in place.
        let hidden = (self.scroll - self.x(index, v)).clamp(0.0, self.width(index, v) + v.gap);
        let column = self.columns.remove(index);
        self.scroll -= hidden;
        self.last_focused = match self.last_focused {
            Some(l) if l == index => None,
            Some(l) if l > index => Some(l - 1),
            other => other,
        };
        column
    }

    /// Removes a window. Returns the index of its column when the column went with it.
    pub fn remove(&mut self, id: WindowId, v: &View) -> Option<usize> {
        let (c, r) = self.locate(id)?;
        if self.columns[c].rows.len() == 1 {
            self.take_column(c, v);
            return Some(c);
        }
        self.columns[c].take_row(r);
        None
    }

    pub fn replace(&mut self, old: WindowId, new: WindowId) -> bool {
        let Some((c, r)) = self.locate(old) else { return false };
        self.columns[c].rows[r].id = new;
        true
    }

    pub fn move_column(&mut self, from: usize, to: usize) {
        let column = self.columns.remove(from);
        self.columns.insert(to.min(self.columns.len()), column);
    }

    /// Stacks a window at the bottom of the neighboring column.
    pub fn consume(&mut self, id: WindowId, dir: Dir, v: &View) -> bool {
        let Some((c, r)) = self.locate(id) else { return false };
        let Some(mut to) = dir.step(c, self.columns.len()) else { return false };
        let fraction = self.columns[c].base_fraction();
        let mut row = if self.columns[c].rows.len() == 1 {
            let mut gone = self.take_column(c, v);
            if to > c {
                to -= 1;
            }
            gone.rows.remove(0)
        } else {
            self.columns[c].take_row(r)
        };
        row.remembered = Some(fraction);
        row.weight = self.columns[to].average_weight();
        let end = self.columns[to].rows.len();
        self.columns[to].put_row(end, row);
        true
    }

    /// Pulls the neighboring column's active window in below `id`.
    pub fn consume_from(&mut self, id: WindowId, dir: Dir, v: &View) -> bool {
        let Some((c, r)) = self.locate(id) else { return false };
        let Some(from) = dir.step(c, self.columns.len()) else { return false };
        let pulled = self.columns[from].active_id();
        let fraction = self.columns[from].base_fraction();
        let (_, pr) = self.locate(pulled).expect("active row is in the strip");
        let (mut row, to) = if self.columns[from].rows.len() == 1 {
            let row = self.take_column(from, v).rows.remove(0);
            (row, if from < c { c - 1 } else { c })
        } else {
            (self.columns[from].take_row(pr), c)
        };
        row.remembered = Some(fraction);
        row.weight = self.columns[to].average_weight();
        self.columns[to].put_row(r + 1, row);
        true
    }

    /// Moves a stacked window out into a column of its own.
    pub fn expel(&mut self, id: WindowId, dir: Dir, v: &View) -> bool {
        let Some((c, r)) = self.locate(id) else { return false };
        if self.columns[c].rows.len() < 2 {
            return false;
        }
        let mut row = self.columns[c].take_row(r);
        row.weight = 1.0;
        let fraction = row.remembered.take().unwrap_or(v.default_fraction);
        let at = if dir == Dir::Next { c + 1 } else { c };
        self.columns.insert(at, Column::single(row, fraction));
        true
    }

    pub fn move_row(&mut self, id: WindowId, dir: Dir) -> bool {
        let Some((c, r)) = self.locate(id) else { return false };
        let col = &mut self.columns[c];
        let Some(to) = dir.step(r, col.rows.len()) else { return false };
        col.rows.swap(r, to);
        col.active = to;
        true
    }

    /// Exchanges two windows; each takes the other's column width and height.
    pub fn swap(&mut self, a: WindowId, b: WindowId) -> bool {
        let (Some((ac, ar)), Some((bc, br))) = (self.locate(a), self.locate(b)) else { return false };
        if a == b {
            return false;
        }
        let (row_a, row_b) = (self.columns[ac].rows[ar].clone(), self.columns[bc].rows[br].clone());
        self.columns[ac].rows[ar] = Row { weight: row_a.weight, remembered: row_a.remembered, ..row_b.clone() };
        self.columns[bc].rows[br] = Row { weight: row_b.weight, remembered: row_b.remembered, ..row_a };
        true
    }

    // ---- Sizes ----------------------------------------------------------------------------------------------------

    /// The fraction a width step starts from: what is on screen when an application minimum holds the column wider than
    /// its stored fraction, so steps do not pile up unseen.
    pub fn steppable_fraction(&self, i: usize, v: &View) -> f64 {
        let stored = self.columns[i].fraction;
        if self.columns[i].edges {
            return stored;
        }
        let (width, slot) = (self.width(i, v), v.w + v.gap);
        if (width - (stored * slot - v.gap)).abs() <= 1.0 { stored } else { (width + v.gap) / slot }
    }

    pub fn set_fraction(&mut self, i: usize, fraction: f64) {
        let col = &mut self.columns[i];
        col.fraction = fraction.clamp(MIN_FRACTION, MAX_FRACTION);
        col.saved_fraction = None;
        col.edges = false;
        // The user asked for a new width: let the application prove its minimum again.
        col.rows.iter_mut().for_each(|r| r.min_w = 0.0);
    }

    pub fn set_width(&mut self, i: usize, width: f64, v: &View) {
        self.set_fraction(i, (width.max(1.0) + v.gap) / (v.w + v.gap));
    }

    pub fn toggle_maximize(&mut self, i: usize) {
        let col = &mut self.columns[i];
        match col.saved_fraction.take() {
            Some(saved) => col.fraction = saved,
            None => {
                col.saved_fraction = Some(col.fraction);
                col.fraction = 1.0;
            }
        }
    }

    /// Sets a stacked window's share of its column. The other rows keep their proportions.
    pub fn set_height_fraction(&mut self, id: WindowId, fraction: f64) -> bool {
        let Some((c, r)) = self.locate(id) else { return false };
        let rows = &mut self.columns[c].rows;
        if rows.len() < 2 {
            return false;
        }
        let fraction = fraction.clamp(MIN_FRACTION, 1.0 - MIN_FRACTION);
        let others: f64 = rows.iter().enumerate().filter(|(i, _)| *i != r).map(|(_, x)| x.weight).sum();
        rows[r].weight = others * fraction / (1.0 - fraction);
        rows.iter_mut().for_each(|x| x.min_h = 0.0);
        // Keep weights near one, so a new row's average share stays meaningful after many steps.
        let average = rows.iter().map(|x| x.weight).sum::<f64>() / rows.len() as f64;
        rows.iter_mut().for_each(|x| x.weight /= average);
        true
    }

    pub fn height_fraction(&self, id: WindowId) -> Option<f64> {
        let (c, r) = self.locate(id)?;
        let rows = &self.columns[c].rows;
        Some(rows[r].weight / rows.iter().map(|x| x.weight).sum::<f64>())
    }

    /// Records that the application refused to go below a size.
    pub fn learn_minimum(&mut self, id: WindowId, min_w: Option<f64>, min_h: Option<f64>) {
        if let Some((c, r)) = self.locate(id) {
            let row = &mut self.columns[c].rows[r];
            row.min_w = min_w.unwrap_or(row.min_w);
            row.min_h = min_h.unwrap_or(row.min_h);
        }
    }

    // ---- Scrolling ------------------------------------------------------------------------------------------------

    pub fn set_scroll(&mut self, scroll: f64) {
        self.scroll = scroll.round();
        self.centered_rest = false;
        self.policy_centered = false;
    }

    /// Direct manipulation: keeps fractions of a point until the input settles.
    pub fn set_interactive_scroll(&mut self, scroll: f64) {
        self.set_scroll(scroll);
        self.scroll = scroll;
    }

    pub fn clamp_scroll(&mut self, v: &View) {
        let (low, high) = self.bounds(v);
        self.scroll = self.scroll.clamp(low, high).round();
    }

    pub fn center(&mut self, i: usize, v: &View) {
        self.scroll = self.centered_scroll(i, v);
        self.centered_rest = true;
        self.policy_centered = false;
    }

    fn neighbor(&self, i: usize, side: Side) -> usize {
        match side {
            Side::Right => (i + 1).min(self.columns.len() - 1),
            _ => i.saturating_sub(1),
        }
    }

    fn should_center(&self, i: usize, side: Side, v: &View) -> bool {
        // A column wider than the viewport is read through scrolling; parking it in the middle would lose the pan.
        if self.pans(i, v) {
            return false;
        }
        match v.center_focused {
            CenterFocused::Never => false,
            CenterFocused::Always => true,
            CenterFocused::OnOverflow => {
                let n = self.neighbor(i, side);
                if side == Side::None || n == i {
                    return false;
                }
                let (first, last) = (i.min(n), i.max(n));
                self.x(last, v) + self.width(last, v) - self.x(first, v) > v.w
            }
        }
    }

    fn reveal_target(&self, i: usize, center: bool, v: &View) -> f64 {
        if self.columns[i].edges {
            return self.cover_scroll(i, v);
        }
        if center {
            return self.centered_scroll(i, v);
        }
        let max = self.max_scroll(v);
        let (leading, trailing) = (self.x(i, v), self.x(i, v) + self.width(i, v) - v.w);
        if self.pans(i, v) {
            // Keep where the user panned while the viewport lies inside the column. A focus move otherwise lands on the
            // edge it came from.
            if self.scroll >= leading && self.scroll <= trailing {
                return self.scroll;
            }
            return match self.side {
                Side::Right => trailing.clamp(0.0, max),
                Side::Left => leading.clamp(0.0, max),
                Side::None => self.scroll.clamp(leading, trailing),
            };
        }
        // Already on screen: never move the strip, including one deliberately centered past its end.
        if self.scroll <= leading && self.scroll >= trailing {
            return if self.centered_rest { self.scroll } else { self.scroll.clamp(0.0, max) };
        }
        // Otherwise the shortest distance that reveals the whole column.
        self.scroll.clamp(trailing, leading).clamp(0.0, max)
    }

    fn reveal(&mut self, i: usize, center: bool, v: &View) {
        let target = self.reveal_target(i, center, v);
        self.centered_rest = center || (self.centered_rest && target == self.scroll);
        self.policy_centered = self.centered_rest && (center || self.policy_centered);
        self.scroll = target.round();
        if self.centered_rest && !self.columns[i].edges {
            // Columns may have changed width since the strip was centered.
            self.clamp_scroll(v);
        }
    }

    fn side_from(&self, i: usize) -> Side {
        match self.last_focused {
            Some(l) if l < self.columns.len() && l > i => Side::Right,
            Some(l) if l < i => Side::Left,
            _ => Side::None,
        }
    }

    /// Focus moved to a column. `previous` overrides the side focus came from, for a column that moved with its focus.
    pub fn activate(&mut self, i: usize, previous: Option<usize>, v: &View) {
        if previous.is_some_and(|p| p != i) {
            self.last_focused = previous;
        }
        self.side = self.side_from(i);
        self.reveal(i, self.should_center(i, self.side, v), v);
        self.last_focused = Some(i);
    }

    /// The focused column or its surroundings changed width: judge its placement again.
    pub fn reevaluate(&mut self, i: usize, v: &View) {
        self.last_focused = Some(i);
        let side = match self.side {
            Side::None if i + 1 < self.columns.len() => Side::Right,
            Side::None => Side::Left,
            side => side,
        };
        if self.should_center(i, side, v) {
            self.reveal(i, true, v);
            // `always` is the user's standing choice; only on_overflow's centering is the policy's to take back.
            self.policy_centered = v.center_focused == CenterFocused::OnOverflow;
        } else if v.center_focused == CenterFocused::OnOverflow && self.policy_centered && !self.pans(i, v) {
            // The pair fits again: put it back side by side at the edge focus came from.
            let n = self.neighbor(i, side);
            let edge = if n < i { self.x(n, v) } else { self.x(n, v) + self.width(n, v) - v.w };
            self.set_scroll(edge.clamp(0.0, self.max_scroll(v)));
            if self.columns[i].edges {
                self.reveal(i, false, v);
            }
        } else {
            self.reveal(i, false, v);
        }
    }

    /// Columns came or went around the focused one. Without a centering policy the strip stays where the user left it.
    pub fn refit(&mut self, focused: Option<usize>, v: &View) {
        match focused {
            Some(i) if v.center_focused != CenterFocused::Never || self.columns[i].edges => self.reevaluate(i, v),
            _ => self.clamp_scroll(v),
        }
    }

    /// The focused column left the strip; `i` survives it and inherits focus.
    pub fn reevaluate_after_removal(&mut self, i: usize, removed: usize, v: &View) {
        self.side = if removed > i { Side::Right } else { Side::Left };
        self.reevaluate(i, v);
    }

    /// Covers the whole usable area with a column, or returns the strip to where it rested before that.
    pub fn toggle_edges(&mut self, i: usize, v: &View) {
        if !self.columns[i].edges {
            let offset = self.scroll - self.x(i, v);
            self.columns[i].rest_before_fill = Some(RestBeforeFill { offset, centered: self.centered_rest });
            self.columns[i].edges = true;
            self.reveal(i, false, v);
            return;
        }
        self.columns[i].edges = false;
        let Some(rest) = self.columns[i].rest_before_fill.take() else {
            self.reevaluate(i, v);
            return;
        };
        let (leading, trailing) = (self.x(i, v), self.x(i, v) + self.width(i, v) - v.w);
        // Keep the column whole even when the strip around it changed meanwhile.
        let (low, high) = (leading.min(trailing), leading.max(trailing));
        let scroll = (leading + rest.offset).clamp(low, high);
        self.scroll = if rest.centered { scroll } else { scroll.clamp(0.0, self.max_scroll(v)) }.round();
        self.centered_rest = rest.centered;
        self.policy_centered = false;
        self.clamp_scroll(v);
    }

    /// Where a released swipe comes to rest: the snap point nearest to `projected`, and the column to focus there.
    pub fn snap(&self, projected: f64, v: &View) -> Option<(f64, usize)> {
        let forward = projected >= self.scroll;
        let mut best: Option<(f64, f64, usize)> = None;
        for i in 0..self.columns.len() {
            for snap in self.snaps(i, v) {
                let distance = (snap - projected).abs();
                if best.is_none_or(|(d, ..)| distance < d) {
                    best = Some((distance, snap, i));
                }
            }
        }
        let (_, snap, mut i) = best?;
        // Several columns may be fully visible there; the hand expects the farthest one it swiped toward.
        while let Some(next) = (if forward { Dir::Next } else { Dir::Prev }).step(i, self.columns.len()) {
            if !self.visible_at(next, snap, v) {
                break;
            }
            i = next;
        }
        Some((snap, i))
    }
}

/// Splits a column's height by weight, in whole points. Rows held up by an application minimum take their room from the
/// others.
fn row_heights(rows: &[Row], height: f64, gap: f64) -> Vec<f64> {
    let available = (height - gap * (rows.len() as f64 - 1.0)).max(rows.len() as f64);
    let mut pinned = vec![false; rows.len()];
    loop {
        let free: f64 = available - rows.iter().zip(&pinned).filter(|(_, p)| **p).map(|(r, _)| r.min_h).sum::<f64>();
        let weight: f64 = rows.iter().zip(&pinned).filter(|(_, p)| !**p).map(|(r, _)| r.weight).sum();
        let share = |r: &Row| (free * r.weight / weight).max(1.0);
        let short: Vec<usize> = (0..rows.len()).filter(|&i| !pinned[i] && rows[i].min_h > share(&rows[i])).collect();
        if short.is_empty() {
            let mut edge = 0.0f64;
            return rows
                .iter()
                .zip(&pinned)
                .map(|(r, p)| {
                    let start = edge.round();
                    edge += if *p { r.min_h } else { share(r) };
                    (edge.round() - start).max(1.0)
                })
                .collect();
        }
        short.into_iter().for_each(|i| pinned[i] = true);
    }
}

/// The preset after (or before) `current` by size, wrapping around.
pub fn next_preset(presets: &[f64], current: f64, dir: Dir) -> f64 {
    let mut sorted = presets.to_vec();
    sorted.sort_by(f64::total_cmp);
    let found = match dir {
        Dir::Next => sorted.iter().find(|p| **p > current + 0.005).or(sorted.first()),
        Dir::Prev => sorted.iter().rev().find(|p| **p < current - 0.005).or(sorted.last()),
    };
    found.copied().unwrap_or(current)
}
