//! Small, playful icon motion, as Discord's: an icon-only control's glyph
//! (never its box) answers the pointer with a short decelerating move kept
//! while hovered (the gear turns, a plus becomes an x, Reply leans back)
//! or a swing that settles by itself (the phone rings, the headphones
//! rock). Leaving returns it within 150 ms,
//! and toggling Mute or Deafen squashes the glyph once. Nothing loops idle,
//! and Windows' "Animation effects" setting off keeps every glyph at rest.
//!
//! Hover is observed where the glyph is drawn: `draw` (or `pose`) notes when
//! a control's hover changes and returns its pose now. A surface whose
//! glyphs are still moving is redrawn on `TIMER_ICON_MOTION`.
use crate::icons::{self, Icon};
use crate::motion::{HOVER, ease, ease_hover};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub const TIMER_ICON_MOTION: usize = 62;
/// How long leaving takes to return a glyph to rest.
const LEAVE: f64 = 0.15;
/// The Mute and Deafen squash: 0.88 back to 1.
const SQUASH: f64 = 0.2;
/// A refusal's sideways shake (dictation that heard no words), ±4 twice,
/// as the web's `caper-limit-nudge`.
const SHAKE: f64 = 0.26;

/// The panel a glyph is drawn on, so its motion redraws only that panel.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Surface {
    Sidebar,
    Header,
    Toolbar,
    Composer,
    Thread,
    ThreadBox,
    /// The message menu.
    Overlay,
    Pins,
}

impl Surface {
    pub const ALL: [Self; 8] = [
        Self::Sidebar,
        Self::Header,
        Self::Toolbar,
        Self::Composer,
        Self::Thread,
        Self::ThreadBox,
        Self::Overlay,
        Self::Pins,
    ];

    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// What an icon does when the pointer arrives, by what it means.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// Settings: turns 40°.
    Gear,
    /// Lifts 1.
    Mic,
    /// Rocks ±5° once.
    Headphones,
    /// A split control's device options: down 1.
    Chevron,
    /// Grows 6% and leans 5° back.
    Emoji,
    /// Turns 90°.
    Plus,
    /// Grows 5%.
    Gif,
    /// Back 1.25.
    Reply,
    /// Lifts 1.
    Thread,
    /// Leans 10° back.
    Pin,
    /// Grows 4%.
    Users,
    /// Ahead 1.25 and up 1.25.
    Send,
    /// Turns 90°.
    Close,
    /// Calls: two ±8° swings from the top, as Discord's bell.
    Phone,
    /// Grows 5%.
    More,
}

/// A glyph's displacement from rest: degrees clockwise, DIPs right and
/// down, and growth (0 is its size).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pose {
    pub turn: f32,
    pub dx: f32,
    pub dy: f32,
    pub grow: f32,
}

impl Pose {
    const fn new(turn: f32, dx: f32, dy: f32, grow: f32) -> Self {
        Self { turn, dx, dy, grow }
    }

    fn mix(self, to: Self, t: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Self {
            turn: m(self.turn, to.turn),
            dx: m(self.dx, to.dx),
            dy: m(self.dy, to.dy),
            grow: m(self.grow, to.grow),
        }
    }
}

impl Kind {
    /// The pose held while hovered, or the swing (degrees, swings) that
    /// settles back to rest.
    fn target(self) -> Result<Pose, (f32, f32)> {
        Ok(match self {
            Self::Gear => Pose::new(40.0, 0.0, 0.0, 0.0),
            Self::Mic | Self::Thread => Pose::new(0.0, 0.0, -1.0, 0.0),
            Self::Chevron => Pose::new(0.0, 0.0, 1.0, 0.0),
            Self::Emoji => Pose::new(-5.0, 0.0, 0.0, 0.06),
            Self::Plus | Self::Close => Pose::new(90.0, 0.0, 0.0, 0.0),
            Self::Gif => Pose::new(0.0, 0.0, 0.0, 0.05),
            Self::Reply => Pose::new(0.0, -1.25, 0.0, 0.0),
            Self::Pin => Pose::new(-10.0, 0.0, 0.0, 0.0),
            Self::Users => Pose::new(0.0, 0.0, 0.0, 0.04),
            Self::Send => Pose::new(0.0, 1.25, -1.25, 0.0),
            Self::More => Pose::new(0.0, 0.0, 0.0, 0.05),
            Self::Phone => return Err((8.0, 2.0)),
            Self::Headphones => return Err((5.0, 1.0)),
        })
    }

    fn seconds(self) -> f64 {
        match self {
            Self::Phone => 0.32,
            Self::Headphones => 0.26,
            Self::Gear => 0.22,
            _ => HOVER,
        }
    }

    /// Where it turns about, down the glyph: a phone swings from its top.
    pub fn pivot_y(self) -> f32 {
        match self {
            Self::Phone => 0.12,
            _ => 0.5,
        }
    }
}

struct Anim {
    hovered: bool,
    /// When hover last changed, and the pose then.
    at: Option<Instant>,
    from: Pose,
    on: bool,
    squash: Option<Instant>,
}

impl Anim {
    fn now(&self, kind: Kind, now: Instant) -> Pose {
        let Some(at) = self.at else {
            return Pose::default();
        };
        let t = now.saturating_duration_since(at).as_secs_f64();
        if !self.hovered {
            return self.from.mix(Pose::default(), ease_hover(t / LEAVE) as f32);
        }
        let p = (t / kind.seconds()).min(1.0);
        match kind.target() {
            Ok(to) => self.from.mix(to, ease_hover(p) as f32),
            Err((degrees, swings)) => {
                let swing = degrees
                    * (std::f64::consts::TAU * f64::from(swings) * p).sin() as f32
                    * (1.0 - p as f32);
                let settled = self.from.mix(Pose::default(), ease_hover(p) as f32);
                Pose {
                    turn: settled.turn + swing,
                    ..settled
                }
            }
        }
    }

    fn moving(&self, kind: Kind, now: Instant) -> bool {
        let since = |at: Option<Instant>| {
            at.map_or(f64::INFINITY, |at| {
                now.saturating_duration_since(at).as_secs_f64()
            })
        };
        let length = if self.hovered { kind.seconds() } else { LEAVE };
        since(self.at) < length || since(self.squash) < SQUASH
    }
}

type Key = (Surface, Kind, u32);

thread_local! {
    static ANIMS: RefCell<HashMap<Key, Anim>> = RefCell::new(HashMap::new());
    static FADES: RefCell<HashMap<(Surface, u32), (f32, f32, Instant)>> =
        RefCell::new(HashMap::new());
    static SHAKES: RefCell<HashMap<(Surface, Kind), Instant>> = RefCell::new(HashMap::new());
    /// Surfaces (`Surface::bit`) with a glyph or fade still moving.
    static BUSY: Cell<u32> = const { Cell::new(0) };
}

fn busy(surface: Surface) {
    BUSY.with(|b| b.set(b.get() | surface.bit()));
}

/// The surfaces to redraw for the next step, forgetting them until they
/// draw again.
pub fn take_busy() -> Vec<Surface> {
    let bits = BUSY.with(|b| b.replace(0));
    Surface::ALL
        .into_iter()
        .filter(|s| bits & s.bit() != 0)
        .collect()
}

pub fn any_busy() -> bool {
    BUSY.with(Cell::get) != 0
}

/// Shakes `(surface, kind)`'s glyphs sideways once, from their next draw.
pub fn shake(surface: Surface, kind: Kind) {
    if crate::files::motion() {
        SHAKES.with(|s| s.borrow_mut().insert((surface, kind), Instant::now()));
    }
}

/// The glyph `(surface, kind, index)`'s pose now, given whether it is
/// hovered and (for Mute and Deafen) whether it is on: a change of `on`
/// squashes it once.
pub fn pose(key: Key, hovered: bool, on: bool) -> Pose {
    let (surface, kind, _) = key;
    if !crate::files::motion() {
        ANIMS.with(|m| m.borrow_mut().remove(&key));
        return Pose::default();
    }
    let now = Instant::now();
    ANIMS.with(|m| {
        let mut m = m.borrow_mut();
        let a = m.entry(key).or_insert(Anim {
            hovered: false,
            at: None,
            from: Pose::default(),
            on,
            squash: None,
        });
        if a.hovered != hovered {
            a.from = a.now(kind, now);
            a.hovered = hovered;
            a.at = Some(now);
        }
        if a.on != on {
            a.on = on;
            a.squash = Some(now);
        }
        let mut p = a.now(kind, now);
        if let Some(at) = a.squash {
            let t = now.saturating_duration_since(at).as_secs_f64() / SQUASH;
            p.grow = (1.0 + p.grow) * (0.92 + 0.08 * ease(t) as f32) - 1.0;
        }
        if a.moving(kind, now) {
            busy(surface);
        } else if !hovered && !on && m.len() > 128 {
            m.remove(&key);
        }
        if let Some(at) = SHAKES.with(|s| s.borrow().get(&(surface, kind)).copied()) {
            let t = now.saturating_duration_since(at).as_secs_f64() / SHAKE;
            if t < 1.0 {
                p.dx += 4.0 * (std::f64::consts::TAU * 2.0 * t).sin() as f32;
                busy(surface);
            } else {
                SHAKES.with(|s| s.borrow_mut().remove(&(surface, kind)));
            }
        }
        p
    })
}

/// Draws `icon` in `r` posed as `key`'s glyph (`pose`, never on).
pub fn draw(
    dc: &ID2D1DeviceContext,
    icon: Icon,
    r: D2D_RECT_F,
    color: u32,
    alpha: f32,
    key: Key,
    hovered: bool,
) {
    let p = pose(key, hovered, false);
    icons::draw_posed(dc, icon, r, color, alpha, p, key.1.pivot_y());
}

/// A hover fill's strength easing toward `target` over `--motion-hover`,
/// from wherever it was; at once with animations off.
pub fn fade(surface: Surface, key: u32, target: f32) -> f32 {
    if !crate::files::motion() {
        FADES.with(|f| f.borrow_mut().remove(&(surface, key)));
        return target;
    }
    let now = Instant::now();
    FADES.with(|f| {
        let mut f = f.borrow_mut();
        let (from, to, at) = f.entry((surface, key)).or_insert((target, target, now));
        let t = now.saturating_duration_since(*at).as_secs_f64() / HOVER;
        let value = |from: f32, to: f32| from + (to - from) * ease_hover(t) as f32;
        if *to != target {
            *from = value(*from, *to);
            *to = target;
            *at = now;
            busy(surface);
            return *from;
        }
        let result = value(*from, *to);
        if t < 1.0 {
            busy(surface);
        } else if target == 0.0 || f.len() > 128 {
            f.remove(&(surface, key));
        }
        result
    })
}

impl crate::App {
    /// After a frame: steps moving glyphs about once a display frame.
    pub fn arm_icon_motion(&mut self) {
        if any_busy() && !std::mem::replace(&mut self.icon_timer, true) {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_ICON_MOTION, 16, None);
            }
        }
    }

    /// Redraws the surfaces whose glyphs are still moving; each draw notes
    /// again what moves on.
    pub fn icon_motion_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ICON_MOTION);
        }
        self.icon_timer = false;
        for s in take_busy() {
            match s {
                Surface::Sidebar => self.dirty.sidebar = true,
                Surface::Header => self.dirty.header = true,
                Surface::Toolbar => self.dirty.toolbar = true,
                Surface::Composer => self.dirty.composer = true,
                Surface::Thread => self.dirty.thread = true,
                Surface::ThreadBox => self.dirty.thread_box = true,
                Surface::Overlay => self.dirty.overlay = true,
                Surface::Pins => self.dirty.pins = true,
            }
            self.need = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn anim(hovered: bool, ago: f64) -> Anim {
        Anim {
            hovered,
            at: Some(Instant::now() - Duration::from_secs_f64(ago)),
            from: Pose::default(),
            on: false,
            squash: None,
        }
    }

    #[test]
    fn held_poses_arrive_and_swings_settle() {
        let now = Instant::now();
        let gear = anim(true, 1.0);
        assert!((gear.now(Kind::Gear, now).turn - 40.0).abs() < 1e-3);
        assert!(!gear.moving(Kind::Gear, now));
        let phone = anim(true, 1.0);
        assert!(phone.now(Kind::Phone, now).turn.abs() < 1e-3);
        let early = anim(true, 0.05);
        assert!(early.now(Kind::Phone, now).turn > 0.0);
        assert!(early.moving(Kind::Phone, now));
        let left = Anim {
            from: Pose::new(40.0, 0.0, 0.0, 0.0),
            ..anim(false, 0.2)
        };
        assert_eq!(left.now(Kind::Gear, now), Pose::default());
    }
}
