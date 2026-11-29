//! Interpolated wheel scrolling for the desktop message histories, as
//! browsers smooth a notched mouse wheel: each notch adds to the distance
//! still to go, and every displayed frame covers a share of what is left, so
//! the view glides instead of jumping a notch at a time. The share depends
//! on the time since the last frame, not on the frame rate, and no notch
//! restarts the motion, so a spinning wheel scrolls at an even speed. A
//! touchpad's or high-resolution wheel's fine deltas already arrive smoothly
//! and move at once, as does everything while the desktop's animations are
//! off. The clients step it from their frame loop: Windows' compositor
//! clock, GTK's frame clock.

use std::time::Instant;

/// The glide's time constant: about 95% of the distance is covered in three
/// of these (150 ms), quick enough to keep up with a fast wheel.
const TAU: f64 = 0.05;
/// The first frame after an idle wheel counts as one 60 Hz frame, so the
/// view moves on the frame that shows the notch.
const FIRST_FRAME: f64 = 1.0 / 60.0;
/// A stalled frame (a long layout) catches up by no more than this.
const MAX_FRAME: f64 = 0.1;

#[derive(Default)]
pub struct Wheel {
    /// The distance still to glide, positive toward newer messages.
    left: f64,
    /// When the glide last stepped.
    last: Option<Instant>,
}

impl Wheel {
    /// `notches` of the wheel (positive toward newer messages) scrolling
    /// `step` a notch: returns what moves now. Whole notches with motion on
    /// join the glide instead.
    pub fn wheel(&mut self, notches: f64, step: f64, motion: bool) -> f64 {
        let distance = notches * step;
        if !motion || notches.fract() != 0.0 {
            self.stop();
            return distance;
        }
        // Turning the wheel back drops the rest, as browsers do.
        if self.left * distance < 0.0 {
            self.stop();
        }
        self.left += distance;
        0.0
    }

    /// This frame's share of the glide, in whole `px` (one device pixel in
    /// the caller's units), so a view that snaps to device pixels loses no
    /// travel; the last step lands exactly.
    pub fn tick(&mut self, now: Instant, px: f64) -> f64 {
        if self.left == 0.0 {
            return 0.0;
        }
        let dt = self.last.map_or(FIRST_FRAME, |last| {
            now.saturating_duration_since(last)
                .as_secs_f64()
                .min(MAX_FRAME)
        });
        self.last = Some(now);
        let share = self.left * (1.0 - (-dt / TAU).exp());
        let step = (share / px).round() * px;
        // The tail still moves a pixel a frame rather than stalling.
        let step = if step == 0.0 {
            px.copysign(self.left)
        } else {
            step
        };
        let step = if (self.left - step).abs() < px / 2.0 || self.left.abs() <= px {
            self.left
        } else {
            step
        };
        self.left -= step;
        if self.left == 0.0 {
            self.last = None;
        }
        step
    }

    pub fn active(&self) -> bool {
        self.left != 0.0
    }

    /// Drops the rest of the glide: another scroll took over, or the view
    /// reached its end.
    pub fn stop(&mut self) {
        self.left = 0.0;
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The rest of a glide's steps, a frame every `frame_ms` after `t0`.
    fn glide(w: &mut Wheel, t0: Instant, frame_ms: u64, px: f64) -> Vec<f64> {
        let mut steps = Vec::new();
        let mut f = 1;
        while w.active() {
            steps.push(w.tick(t0 + Duration::from_millis(frame_ms * f), px));
            f += 1;
        }
        steps
    }

    #[test]
    fn a_notch_moves_on_its_first_frame_then_eases_out_in_whole_pixels_to_land_exactly() {
        let mut w = Wheel::default();
        let t0 = Instant::now();
        assert_eq!(w.wheel(1.0, 48.0, true), 0.0);
        // At 150%, a device pixel is 2/3 DIP.
        let px = 1.0 / 1.5;
        let first = w.tick(t0, px);
        assert!(first > 4.0 && first < 24.0, "{first}");
        let steps = glide(&mut w, t0, 16, px);
        let total = first + steps.iter().sum::<f64>();
        assert!((total - 48.0).abs() < 1e-9, "{total}");
        for s in std::iter::once(first).chain(steps.iter().copied()) {
            assert!(
                ((s / px).round() * px - s).abs() < 1e-9,
                "{s} not whole pixels"
            );
        }
        // Each frame moves no further than the one before: no restart pulse.
        let all: Vec<f64> = std::iter::once(first).chain(steps).collect();
        assert!(all.windows(2).all(|p| p[1] <= p[0] + px), "{all:?}");
        // Most of it within 150 ms, all of it within a third of a second.
        assert!(all.len() <= 21, "{} frames", all.len());
    }

    #[test]
    fn notches_add_up_reversing_drops_the_rest_and_fine_deltas_move_at_once() {
        let t0 = Instant::now();
        let mut w = Wheel::default();
        w.wheel(1.0, 48.0, true);
        let first = w.tick(t0, 1.0);
        // A second notch mid-glide carries what was left.
        w.wheel(1.0, 48.0, true);
        let rest: f64 = glide(&mut w, t0, 16, 1.0).iter().sum();
        assert_eq!(first + rest, 96.0);
        // Back up mid-glide: only the new notch moves, upward.
        w.wheel(1.0, 48.0, true);
        let down = w.tick(t0, 1.0);
        w.wheel(-1.0, 48.0, true);
        let up: f64 = glide(&mut w, t0, 16, 1.0).iter().sum();
        assert!(down > 0.0 && up == -48.0, "{down} {up}");
        // A touchpad's fine delta, or animations off, moves at once and
        // ends a glide.
        w.wheel(2.0, 48.0, true);
        assert_eq!(w.wheel(0.25, 48.0, true), 12.0);
        assert!(!w.active());
        assert_eq!(w.wheel(-2.0, 48.0, false), -96.0);
        assert!(!w.active());
    }

    #[test]
    fn the_glide_takes_the_same_time_at_any_frame_rate() {
        let t0 = Instant::now();
        let travelled = |frame_ms: u64, until_ms: u64| {
            let mut w = Wheel::default();
            w.wheel(4.0, 48.0, true);
            let mut sum = w.tick(t0, 0.01);
            let mut t = 0;
            while t + frame_ms <= until_ms {
                t += frame_ms;
                sum += w.tick(t0 + Duration::from_millis(t), 0.01);
            }
            sum
        };
        // After 48 ms at 60 Hz (3 frames) and 144 Hz-ish (8 ms, 6 frames).
        let (slow, fast) = (travelled(16, 48), travelled(8, 48));
        assert!((slow - fast).abs() < 1.0, "{slow} vs {fast}");
    }
}
