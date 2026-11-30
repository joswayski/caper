//! Moving a space's rail tile by dragging it, as web's `SpaceRail`: a press
//! that moves more than `LIFT` lifts the tile, it follows the pointer, the
//! tiles between its place and the slot it is over step aside, and release
//! drops it there. Pure positions and order; `space_order` wires it to input,
//! drawing and the server.
use std::time::Instant;

/// How far (DIPs) a press moves vertically before its tile lifts.
pub const LIFT: f32 = 5.0;

/// The slot tile `index`, moved `delta` from its place, would drop into:
/// the nearest of `count` slots `pitch` apart.
pub fn target(index: usize, delta: f32, count: usize, pitch: f32) -> usize {
    if count == 0 {
        return 0;
    }
    let slot = (index as f32 + delta / pitch).round();
    slot.clamp(0.0, (count - 1) as f32) as usize
}

/// `delta` kept between the first and last slots.
pub fn clamp_delta(index: usize, delta: f32, count: usize, pitch: f32) -> f32 {
    let below = count.saturating_sub(1).saturating_sub(index) as f32 * pitch;
    delta.clamp(-(index as f32) * pitch, below)
}

/// How far tile `i` steps aside while tile `index` is over slot `target`.
pub fn shift(i: usize, index: usize, target: usize, pitch: f32) -> f32 {
    if index < i && i <= target {
        -pitch
    } else if target <= i && i < index {
        pitch
    } else {
        0.0
    }
}

/// Moves `items[from]` to `to`, the others keeping their order.
pub fn moved<T>(items: &mut [T], from: usize, to: usize) {
    if from < to && to < items.len() {
        items[from..=to].rotate_left(1);
    } else if to < from && from < items.len() {
        items[to..=from].rotate_right(1);
    }
}

/// Where index `i` is after `moved(_, from, to)`.
pub fn follow(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}

/// One tile's step aside: from an offset to another, starting `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    from: f32,
    to: f32,
    at: Option<Instant>,
}

impl Step {
    const REST: Self = Self {
        from: 0.0,
        to: 0.0,
        at: None,
    };

    fn progress(&self, now: Instant, seconds: f64) -> f64 {
        match self.at {
            Some(at) if seconds > 0.0 => (now.duration_since(at).as_secs_f64() / seconds).min(1.0),
            _ => 1.0,
        }
    }

    fn offset(&self, now: Instant, seconds: f64, ease: fn(f64) -> f64) -> f32 {
        let t = ease(self.progress(now, seconds)) as f32;
        self.from + (self.to - self.from) * t
    }
}

/// A press on an orderable tile, lifted once it moved past `LIFT`.
#[derive(Debug)]
pub struct Drag {
    /// The pressed tile's index and its space's id when pressed.
    pub index: usize,
    pub id: String,
    /// The press's y (client DIPs).
    start: f32,
    pub lifted: bool,
    /// How far the lifted tile is from its place, and the slot it is over.
    pub delta: f32,
    pub target: usize,
    steps: Vec<Step>,
}

impl Drag {
    pub fn new(index: usize, id: String, y: f32, count: usize) -> Self {
        Self {
            index,
            id,
            start: y,
            lifted: false,
            delta: 0.0,
            target: index,
            steps: vec![Step::REST; count],
        }
    }

    /// The pointer is at `y`: the tile lifts once it is past `LIFT`, then
    /// follows it, and the tiles it passes start stepping aside. True when
    /// the rail changed.
    pub fn moved(
        &mut self,
        y: f32,
        pitch: f32,
        now: Instant,
        seconds: f64,
        ease: fn(f64) -> f64,
    ) -> bool {
        let count = self.steps.len();
        if !self.lifted {
            if (y - self.start).abs() <= LIFT {
                return false;
            }
            self.lifted = true;
        }
        self.delta = clamp_delta(self.index, y - self.start, count, pitch);
        let target = target(self.index, self.delta, count, pitch);
        if target != self.target {
            self.target = target;
            for i in 0..count {
                let to = shift(i, self.index, target, pitch);
                if i != self.index && self.steps[i].to != to {
                    let from = self.steps[i].offset(now, seconds, ease);
                    self.steps[i] = Step {
                        from,
                        to,
                        at: Some(now),
                    };
                }
            }
        }
        true
    }

    /// Tile `i`'s offset from its place now (`seconds` 0: no animation).
    pub fn offset(&self, i: usize, now: Instant, seconds: f64, ease: fn(f64) -> f64) -> f32 {
        if !self.lifted {
            0.0
        } else if i == self.index {
            self.delta
        } else {
            self.steps
                .get(i)
                .map_or(0.0, |s| s.offset(now, seconds, ease))
        }
    }

    /// How many tiles the rail had when pressed.
    pub fn count(&self) -> usize {
        self.steps.len()
    }

    /// Whether a tile is still stepping aside.
    pub fn animating(&self, now: Instant, seconds: f64) -> bool {
        self.lifted && self.steps.iter().any(|s| s.progress(now, seconds) < 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const PITCH: f32 = 47.0;

    fn linear(t: f64) -> f64 {
        t
    }

    #[test]
    fn target_is_the_nearest_slot_within_the_rail() {
        assert_eq!(target(0, 0.0, 4, PITCH), 0);
        assert_eq!(target(0, 23.0, 4, PITCH), 0);
        assert_eq!(target(0, 24.0, 4, PITCH), 1);
        assert_eq!(target(2, -PITCH * 2.0, 4, PITCH), 0);
        assert_eq!(target(1, 1000.0, 4, PITCH), 3);
        assert_eq!(target(1, -1000.0, 4, PITCH), 0);
        assert_eq!(target(0, 10.0, 0, PITCH), 0);
    }

    #[test]
    fn delta_stays_between_the_first_and_last_slots() {
        assert_eq!(clamp_delta(1, -500.0, 4, PITCH), -PITCH);
        assert_eq!(clamp_delta(1, 500.0, 4, PITCH), PITCH * 2.0);
        assert_eq!(clamp_delta(0, 5.0, 1, PITCH), 0.0);
    }

    #[test]
    fn tiles_between_place_and_target_step_into_the_gap() {
        // Tile 1 dragged down over slot 3: tiles 2 and 3 move up.
        let shifts: Vec<f32> = (0..5).map(|i| shift(i, 1, 3, PITCH)).collect();
        assert_eq!(shifts, [0.0, 0.0, -PITCH, -PITCH, 0.0]);
        // Tile 3 dragged up over slot 1: tiles 1 and 2 move down.
        let shifts: Vec<f32> = (0..5).map(|i| shift(i, 3, 1, PITCH)).collect();
        assert_eq!(shifts, [0.0, PITCH, PITCH, 0.0, 0.0]);
    }

    #[test]
    fn moved_and_follow_agree() {
        for (from, to) in [(0, 3), (3, 0), (1, 2), (2, 2), (4, 1)] {
            let mut items: Vec<usize> = (0..5).collect();
            moved(&mut items, from, to);
            for i in 0..5 {
                assert_eq!(items[follow(i, from, to)], i, "{from}->{to}, item {i}");
            }
        }
        let mut ids = vec!["a", "b", "c", "d"];
        moved(&mut ids, 0, 2);
        assert_eq!(ids, ["b", "c", "a", "d"]);
        moved(&mut ids, 3, 0);
        assert_eq!(ids, ["d", "b", "c", "a"]);
        // Out of range leaves the list alone.
        moved(&mut ids, 1, 9);
        assert_eq!(ids, ["d", "b", "c", "a"]);
    }

    #[test]
    fn a_press_lifts_only_past_the_threshold() {
        let now = Instant::now();
        let mut d = Drag::new(1, "b".into(), 100.0, 4);
        assert!(!d.moved(104.0, PITCH, now, 0.0, linear));
        assert!(!d.lifted);
        assert_eq!(d.offset(1, now, 0.0, linear), 0.0);
        assert!(d.moved(106.0, PITCH, now, 0.0, linear));
        assert!(d.lifted);
        assert_eq!(d.offset(1, now, 0.0, linear), 6.0);
        assert_eq!(d.target, 1);
    }

    #[test]
    fn passed_tiles_ease_aside_and_settle() {
        let now = Instant::now();
        let mut d = Drag::new(0, "a".into(), 0.0, 3);
        d.moved(PITCH, PITCH, now, 0.2, linear);
        assert_eq!(d.target, 1);
        assert_eq!(d.offset(1, now, 0.2, linear), 0.0);
        assert!(d.animating(now, 0.2));
        let half = now + Duration::from_millis(100);
        assert!((d.offset(1, half, 0.2, linear) + PITCH / 2.0).abs() < 0.01);
        let done = now + Duration::from_millis(250);
        assert_eq!(d.offset(1, done, 0.2, linear), -PITCH);
        assert!(!d.animating(done, 0.2));
        assert_eq!(d.offset(2, done, 0.2, linear), 0.0);
        // Back over its own slot, tile 1 returns from where it is.
        d.moved(0.0, PITCH, half, 0.2, linear);
        assert_eq!(d.target, 0);
        assert!((d.offset(1, half, 0.2, linear) + PITCH / 2.0).abs() < 0.01);
        assert_eq!(
            d.offset(1, done + Duration::from_millis(100), 0.2, linear),
            0.0
        );
    }

    #[test]
    fn without_animation_tiles_jump() {
        let now = Instant::now();
        let mut d = Drag::new(2, "c".into(), 200.0, 3);
        d.moved(200.0 - PITCH * 2.0, PITCH, now, 0.0, linear);
        assert_eq!(d.target, 0);
        assert_eq!(d.offset(0, now, 0.0, linear), PITCH);
        assert_eq!(d.offset(1, now, 0.0, linear), PITCH);
        assert!(!d.animating(now, 0.0));
    }
}
