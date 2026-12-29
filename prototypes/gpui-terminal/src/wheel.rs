//! Port of `createWheelHandler` in `src/lib/terminalSessions.ts`: the same speed curve.

use crate::commands::MAC;
use gpui::ScrollDelta;
use std::time::{Duration, Instant};

const GESTURE_GAP: Duration = Duration::from_millis(200);
/// Mouse-tracking TUIs scroll ~3 lines per wheel report.
const LINES_PER_REPORT: f32 = 3.;
const FAST: f32 = 3.;
/// What WebKit turns one line of a plain mouse wheel into.
const PIXELS_PER_LINE: f32 = 40.;

struct Curve {
    pixel_gain: f32,
    knee: f32,
    max: f32,
}

const NORMAL: Curve = Curve {
    pixel_gain: if MAC { 2.5 } else { 1. },
    knee: 4.,
    max: 16.,
};
const TUI: Curve = Curve {
    pixel_gain: if MAC { 1.8 } else { 1. / LINES_PER_REPORT },
    knee: 1.,
    max: 4.,
};

/// Linear up to `knee`, then logarithmic up to `max`, so fast spins stay controllable.
fn compress(amount: f32, knee: f32, max: f32) -> f32 {
    if amount <= knee {
        return amount;
    }
    max.min(knee * (1. + (amount / knee).ln()))
}

#[derive(Default)]
pub struct Wheel {
    last: Option<Instant>,
    direction: f32,
    tracking: bool,
    remainder: f32,
}

impl Wheel {
    /// Lines to scroll, or wheel reports to send when the program tracks the mouse.
    /// Positive is towards older output.
    pub fn steps(
        &mut self,
        delta: ScrollDelta,
        row_height: f32,
        rows: u16,
        tracking: bool,
        fast: bool,
    ) -> i32 {
        let curve = if tracking { TUI } else { NORMAL };
        let pixels = |y: f32| y * curve.pixel_gain / row_height;
        let units = match delta {
            ScrollDelta::Pixels(delta) => pixels(f32::from(delta.y)),
            ScrollDelta::Lines(delta) if MAC => pixels(delta.y * PIXELS_PER_LINE),
            ScrollDelta::Lines(delta) if tracking => delta.y / LINES_PER_REPORT,
            ScrollDelta::Lines(delta) => delta.y,
        };
        if units == 0. {
            return 0;
        }
        let (now, direction) = (Instant::now(), units.signum());
        let fresh = self
            .last
            .is_none_or(|last| now.duration_since(last) > GESTURE_GAP)
            || direction != self.direction;
        if fresh || tracking != self.tracking {
            self.remainder = 0.;
        }
        self.last = Some(now);
        self.direction = direction;
        self.tracking = tracking;

        let rows = f32::from(rows.max(1));
        let (max, boost) = match (tracking, fast) {
            (true, false) => (curve.max, 1.),
            (false, false) => (curve.max.min(rows), 1.),
            (_, true) => ((curve.max.min(rows) * FAST).min(rows), FAST),
        };
        self.remainder += direction * compress(units.abs() * boost, curve.knee, max);
        let steps = self.remainder.trunc();
        if steps == 0. && fresh {
            // The first notch answers at once, however small.
            self.remainder = 0.;
            return direction as i32;
        }
        if steps.abs() > max {
            self.remainder = 0.;
            return (direction * max) as i32;
        }
        self.remainder -= steps;
        steps as i32
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use gpui::{point, px};

    fn pixels(y: f32) -> ScrollDelta {
        ScrollDelta::Pixels(point(px(0.), px(y)))
    }

    #[test]
    fn slow_notches_answer_and_then_accumulate() {
        let mut wheel = Wheel::default();
        let mut step = |y| wheel.steps(pixels(y), 20., 40, false, false);
        assert_eq!(step(2.), 1, "fresh gesture");
        assert_eq!([step(2.), step(2.), step(2.), step(2.)], [0, 0, 0, 1]);
        assert_eq!(step(-2.), -1, "reversal");
        assert_eq!(step(0.), 0);
    }

    #[test]
    fn fast_spins_are_compressed() {
        let once = |y, tracking, fast| Wheel::default().steps(pixels(y), 20., 40, tracking, fast);
        assert_eq!(once(32., false, false), 4, "linear up to the knee");
        assert_eq!(once(5000., false, false), 16);
        assert_eq!(once(1e9, false, true), 40, "never more than a screen");
        assert_eq!(once(5000., true, false), 4);
        assert_eq!(once(-5000., true, false), -4);
    }
}
