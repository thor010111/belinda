//! Touchpad swipe physics, after Umbriel's `SwipeTracker` and `GesturePhysics` (MIT).
//!
//! Distances are in swipe units. [`UNITS_PER_VIEWPORT`] units of finger travel scroll the strip by one viewport.

use std::collections::VecDeque;

pub const UNITS_PER_VIEWPORT: f64 = 1200.0;
pub const UNITS_PER_WORKSPACE: f64 = 300.0;
/// Travel before a swipe commits to an axis.
pub const AXIS_LOCK: f64 = 16.0;
/// How far, in steps, content can be pulled past its end.
pub const OVERSCROLL_LIMIT: f64 = 0.05;

const HISTORY_SECS: f64 = 0.150;
const COAST_MAX: f64 = 3.0 * UNITS_PER_VIEWPORT;
const COAST_MID_SPEED: f64 = 20700.0;
const COAST_WIDTH_SLOW: f64 = 14000.0;
const COAST_WIDTH_FAST: f64 = 9500.0;
const COAST_FLOOR: f64 = 0.5 * UNITS_PER_VIEWPORT;
const COAST_FLOOR_SPEED: f64 = 1500.0;
const OVERSCROLL_STIFFNESS: f64 = 0.5;

/// Accumulates finger travel and estimates the speed of its last moments.
#[derive(Clone, Debug, Default)]
pub struct SwipeTracker {
    history: VecDeque<(f64, f64)>,
    pos: f64,
}

impl SwipeTracker {
    pub fn push(&mut self, delta: f64, now: f64) {
        if self.history.back().is_some_and(|(t, _)| now < *t) {
            return;
        }
        self.history.push_back((now, delta));
        self.pos += delta;
        while self.history.front().is_some_and(|(t, _)| now - t > HISTORY_SECS) {
            self.history.pop_front();
        }
    }

    pub fn pos(&self) -> f64 {
        self.pos
    }

    /// Units per second.
    pub fn velocity(&self) -> f64 {
        let (Some(first), Some(last)) = (self.history.front(), self.history.back()) else { return 0.0 };
        let elapsed = last.0 - first.0;
        if elapsed <= 0.0 {
            return 0.0;
        }
        // The oldest delta happened before the window starts.
        self.history.iter().skip(1).map(|(_, d)| d).sum::<f64>() / elapsed
    }

    /// Where the movement would coast to a stop.
    pub fn projected(&self) -> f64 {
        let velocity = self.velocity();
        let speed = velocity.abs();
        if speed <= 0.0 {
            return self.pos;
        }
        let width = if speed < COAST_MID_SPEED { COAST_WIDTH_SLOW } else { COAST_WIDTH_FAST };
        let base = 1.0 / (1.0 + (COAST_MID_SPEED / COAST_WIDTH_SLOW).exp());
        let curve = 1.0 / (1.0 + (-(speed - COAST_MID_SPEED) / width).exp());
        let floor = COAST_FLOOR * (1.0 - (-speed / COAST_FLOOR_SPEED).exp());
        self.pos + (floor + COAST_MAX * (curve - base) / (1.0 - base)).copysign(velocity)
    }
}

/// Unchanged inside [low, high]; past either end it approaches `limit` without reaching it.
pub fn rubber_band(position: f64, low: f64, high: f64, limit: f64) -> f64 {
    let clamped = position.clamp(low, high);
    let excess = (position - clamped).abs();
    clamped + (limit * (1.0 - 1.0 / (1.0 + OVERSCROLL_STIFFNESS * excess / limit))).copysign(position - clamped)
}

/// How much of the finger's speed still reaches the content at `position`.
pub fn rubber_band_slope(position: f64, low: f64, high: f64, limit: f64) -> f64 {
    let excess = (position - position.clamp(low, high)).abs();
    if excess == 0.0 {
        return 1.0;
    }
    let d = 1.0 + OVERSCROLL_STIFFNESS * excess / limit;
    OVERSCROLL_STIFFNESS / (d * d)
}
