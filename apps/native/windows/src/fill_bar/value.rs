//! The Fill bar's value math, apart from drawing so it tests on any OS:
//! 0–200 %, 100 % by default, dragged values snap to 100 within ±6 and
//! otherwise land on steps of 5.

/// The loudest a volume goes, in percent.
pub const MAX: u16 = 200;
/// Where a volume starts and where a double-click puts it back.
pub const DEFAULT: u16 = 100;
/// One arrow key press, and the step a drag lands on.
pub const STEP: u16 = 5;
/// A drag this close to `DEFAULT` lands on it.
const SNAP: f32 = 6.0;

/// The fill's opacity at rest, under the pointer, and while dragged or
/// keyboard-focused.
pub const REST_ALPHA: f32 = 0.42;
pub const HOVER_ALPHA: f32 = 0.50;
pub const ACTIVE_ALPHA: f32 = 0.56;

/// The value under a pointer at `px` on a bar from `left`, `width` wide:
/// the whole bar is the track, with no separate thumb.
pub fn at(px: f32, left: f32, width: f32) -> u16 {
    let fraction = if width > 0.0 {
        ((px - left) / width).clamp(0.0, 1.0)
    } else {
        0.0
    };
    snap(fraction * f32::from(MAX))
}

/// A dragged value: `DEFAULT` within ±`SNAP` of it, else the nearest step.
pub fn snap(v: f32) -> u16 {
    let v = v.clamp(0.0, f32::from(MAX));
    if (v - f32::from(DEFAULT)).abs() <= SNAP {
        return DEFAULT;
    }
    let step = f32::from(STEP);
    ((v / step).round() * step).min(f32::from(MAX)) as u16
}

/// A key on a focused bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// Left or Down.
    Down,
    /// Right or Up.
    Up,
    Home,
    End,
}

/// The value after `key`, clamped to 0–200.
pub fn key(value: u16, key: Key) -> u16 {
    match key {
        Key::Down => value.min(MAX).saturating_sub(STEP),
        Key::Up => value.saturating_add(STEP).min(MAX),
        Key::Home => 0,
        Key::End => MAX,
    }
}

/// How far from the bar's left edge the fill reaches.
pub fn fill_w(value: u16, width: f32) -> f32 {
    width.max(0.0) * f32::from(value.min(MAX)) / f32::from(MAX)
}

/// The fill's opacity: active wins over hover.
pub fn alpha(hover: bool, active: bool) -> f32 {
    if active {
        ACTIVE_ALPHA
    } else if hover {
        HOVER_ALPHA
    } else {
        REST_ALPHA
    }
}

/// What a bar reads out: "N%".
pub fn percent(value: u16) -> String {
    format!("{}%", value.min(MAX))
}

/// A bar's accessible name: "<label> volume" ("Input volume", "Judy volume").
pub fn accessible_name(label: &str) -> String {
    format!("{label} volume")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_maps_the_whole_bar_to_0_through_200() {
        assert_eq!(at(10.0, 10.0, 200.0), 0);
        assert_eq!(at(210.0, 10.0, 200.0), 200);
        assert_eq!(at(-50.0, 10.0, 200.0), 0);
        assert_eq!(at(500.0, 10.0, 200.0), 200);
        assert_eq!(at(60.0, 10.0, 200.0), 50);
        assert_eq!(at(5.0, 0.0, 0.0), 0);
    }

    #[test]
    fn drags_snap_to_100_within_6_and_otherwise_to_steps_of_5() {
        assert_eq!(snap(94.0), 100);
        assert_eq!(snap(106.0), 100);
        assert_eq!(snap(93.9), 95);
        assert_eq!(snap(107.0), 105);
        assert_eq!(snap(12.4), 10);
        assert_eq!(snap(12.6), 15);
        assert_eq!(snap(-3.0), 0);
        assert_eq!(snap(199.0), 200);
        assert_eq!(snap(400.0), 200);
    }

    #[test]
    fn keys_step_by_5_and_clamp() {
        assert_eq!(key(100, Key::Up), 105);
        assert_eq!(key(100, Key::Down), 95);
        assert_eq!(key(3, Key::Down), 0);
        assert_eq!(key(198, Key::Up), 200);
        assert_eq!(key(200, Key::Up), 200);
        assert_eq!(key(0, Key::Down), 0);
        assert_eq!(key(73, Key::Home), 0);
        assert_eq!(key(73, Key::End), 200);
    }

    #[test]
    fn fill_reveals_value_over_200_of_the_width() {
        assert_eq!(fill_w(100, 240.0), 120.0);
        assert_eq!(fill_w(200, 240.0), 240.0);
        assert_eq!(fill_w(0, 240.0), 0.0);
        assert_eq!(fill_w(250, 240.0), 240.0);
    }

    #[test]
    fn opacity_follows_state() {
        assert_eq!(alpha(false, false), 0.42);
        assert_eq!(alpha(true, false), 0.50);
        assert_eq!(alpha(true, true), 0.56);
        assert_eq!(alpha(false, true), 0.56);
    }

    #[test]
    fn readouts() {
        assert_eq!(percent(85), "85%");
        assert_eq!(accessible_name("Judy"), "Judy volume");
    }
}
