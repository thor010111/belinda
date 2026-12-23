//! Screen geometry. Coordinates follow the Accessibility API: origin at the top left of the primary display, y down.

pub type WindowId = u32;
pub type DisplayId = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn intersection_area(&self, o: &Rect) -> f64 {
        let w = self.right().min(o.right()) - self.x.max(o.x);
        let h = self.bottom().min(o.bottom()) - self.y.max(o.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
    /// Whole points, rounding origin and size separately so a moving window never changes size by a point.
    pub fn rounded(&self) -> Rect {
        Rect::new(self.x.round(), self.y.round(), self.w.round(), self.h.round())
    }
    pub fn same_size(&self, o: &Rect, tolerance: f64) -> bool {
        (self.w - o.w).abs() <= tolerance && (self.h - o.h).abs() <= tolerance
    }
    pub fn near(&self, o: &Rect, tolerance: f64) -> bool {
        (self.x - o.x).abs() <= tolerance && (self.y - o.y).abs() <= tolerance && self.same_size(o, tolerance)
    }
}

/// Space kept free on each side of a region.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}
