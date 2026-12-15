//! Shared spring-physics and malleable Bezier deformation engine for the
//! interactive Squishy Caper loading screen (used by Windows Direct2D and
//! Linux GTK4, mirroring web, Apple, and Android).
//!
//! Fast-load safety rules:
//! - Frames 0..220ms keep the mascot calm at rest so fast loads never jump.
//! - Idle hopping ramps smoothly over 220ms..570ms.
//! - "psst — squish me" fades in only after 2.0s (and hides once poked).
//! - Waiting quips begin at 2.6s while keeping the primary loading label intact.
//! - Fixed-step spring integration with clamped `dt` prevents blow-ups after
//!   stalled frames and behaves identically at 60Hz and 120Hz+.

use std::f32::consts::PI;

pub const FAST_LOAD_CALM_SEC: f32 = 0.22;
pub const IDLE_RAMP_DURATION_SEC: f32 = 0.35;
pub const HINT_DELAY_SEC: f32 = 2.0;
/// Final window of a dizzy spin where spirals slow down and blend smoothly back into normal eyes and smile.
pub const DIZZY_RECOVER_SEC: f32 = 0.55;
/// Window over which dizzy spiral spin decelerates smoothly before recovery finishes.
pub const DIZZY_SLOWDOWN_SEC: f32 = 0.85;
/// After this long without a touch, hover or reaction, a resting mascot winds
/// its idle play down and holds still until touched, so empty screens stop
/// redrawing. Loading indicators keep playing ([`SquishyCaper::loading`]).
pub const IDLE_REST_SEC: f32 = 8.0;
pub const QUIP_DELAY_SEC: f32 = 2.6;

pub const WAITING_QUIPS: [&str; 5] = [
    "waking up the capers…",
    "polishing the brine jar…",
    "tuning the voice pipes…",
    "rounding up your channels…",
    "still going — squish away",
];

pub const POKE_CALLOUTS: [&str; 8] = [
    "boing!",
    "squish!",
    "bloop!",
    "plop!",
    "wheee!",
    "bonk!",
    "giggle!",
    "extra briny!",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cubic {
    pub c1: Point,
    pub c2: Point,
    pub to: Point,
}

/// Authentic Caper silhouette from `apps/web/public/caper-face.svg`,
/// normalized around (989.5, 170.5) / 70 into roughly [-1, 1].
pub const BODY_START: Point = Point {
    x: -0.1499,
    y: -0.7697,
};

pub const BODY_SEGMENTS: [Cubic; 9] = [
    Cubic {
        c1: Point {
            x: -0.2009,
            y: -0.7586,
        },
        c2: Point {
            x: -0.3038,
            y: -0.7198,
        },
        to: Point {
            x: -0.3785,
            y: -0.6835,
        },
    },
    Cubic {
        c1: Point {
            x: -0.4429,
            y: -0.6529,
        },
        c2: Point {
            x: -0.4629,
            y: -0.5729,
        },
        to: Point {
            x: -0.5300,
            y: -0.5657,
        },
    },
    Cubic {
        c1: Point {
            x: -0.5943,
            y: -0.5586,
        },
        c2: Point {
            x: -0.6186,
            y: -0.5800,
        },
        to: Point {
            x: -0.6957,
            y: -0.5057,
        },
    },
    Cubic {
        c1: Point {
            x: -0.9529,
            y: -0.2800,
        },
        c2: Point {
            x: -1.0100,
            y: 0.0486,
        },
        to: Point {
            x: -0.8514,
            y: 0.3271,
        },
    },
    Cubic {
        c1: Point {
            x: -0.7314,
            y: 0.6329,
        },
        c2: Point {
            x: -0.3957,
            y: 0.8014,
        },
        to: Point {
            x: 0.0200,
            y: 0.7900,
        },
    },
    Cubic {
        c1: Point {
            x: 0.3171,
            y: 0.8014,
        },
        c2: Point {
            x: 0.5709,
            y: 0.6866,
        },
        to: Point {
            x: 0.7647,
            y: 0.4931,
        },
    },
    Cubic {
        c1: Point {
            x: 0.9256,
            y: 0.3325,
        },
        c2: Point {
            x: 0.9923,
            y: 0.1859,
        },
        to: Point {
            x: 0.9927,
            y: -0.0077,
        },
    },
    Cubic {
        c1: Point {
            x: 0.9934,
            y: -0.3826,
        },
        c2: Point {
            x: 0.7260,
            y: -0.6918,
        },
        to: Point {
            x: 0.3327,
            y: -0.7707,
        },
    },
    Cubic {
        c1: Point {
            x: 0.1988,
            y: -0.7976,
        },
        c2: Point {
            x: -0.0243,
            y: -0.7972,
        },
        to: BODY_START,
    },
];

pub const LEFT_EYE: Point = Point {
    x: -0.286,
    y: 0.071,
};
pub const RIGHT_EYE: Point = Point {
    x: 0.448,
    y: -0.143,
};
pub const MOUTH: Point = Point { x: 0.095, y: 0.150 };
pub const LEFT_CHEEK: Point = Point {
    x: -0.450,
    y: 0.250,
};
pub const RIGHT_CHEEK: Point = Point { x: 0.560, y: 0.050 };

pub const SHINE_START: Point = Point { x: 0.803, y: 0.226 };
pub const SHINE_CUBIC: Cubic = Cubic {
    c1: Point { x: 0.759, y: 0.311 },
    c2: Point { x: 0.674, y: 0.403 },
    to: Point { x: 0.582, y: 0.467 },
};

pub const TOP_SHINE_START: Point = Point {
    x: -0.340,
    y: -0.560,
};
pub const TOP_SHINE_CUBIC: Cubic = Cubic {
    c1: Point {
        x: -0.120,
        y: -0.660,
    },
    c2: Point {
        x: 0.180,
        y: -0.640,
    },
    to: Point {
        x: 0.380,
        y: -0.520,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Squished,
    Stretched,
    Happy,
    Blep,
    Dizzy,
    Worried,
    Love,
    Starry,
    Smug,
    Shy,
    Giggle,
    Surprised,
    Sleepy,
    Yay,
    Wink,
    Cool,
}

const RELEASE_MOOD_CYCLE: [Mood; 16] = [
    Mood::Happy,
    Mood::Giggle,
    Mood::Surprised,
    Mood::Shy,
    Mood::Blep,
    Mood::Love,
    Mood::Smug,
    Mood::Starry,
    Mood::Happy,
    Mood::Shy,
    Mood::Giggle,
    Mood::Sleepy,
    Mood::Starry,
    Mood::Blep,
    Mood::Love,
    Mood::Smug,
];

/// Faces for a real pull that wasn't hard enough to fling.
const PULL_MOOD_CYCLE: [Mood; 10] = [
    Mood::Yay,
    Mood::Wink,
    Mood::Cool,
    Mood::Giggle,
    Mood::Starry,
    Mood::Yay,
    Mood::Surprised,
    Mood::Wink,
    Mood::Love,
    Mood::Cool,
];

/// Release thresholds in caper radii, matching web: a pull must travel past
/// `PULL_TRAVEL`, and only a big stretch or a long drag flings.
const STRETCHED_FACE_STRETCH: f32 = 0.6;
const PULL_TRAVEL: f32 = 0.4;
const FLING_STRETCH: f32 = 0.95;
const FLING_TRAVEL: f32 = 1.6;

const FLING_CALLOUTS: [&str; 4] = ["wheee!", "spinny!", "woozy!", "weee!"];
const RAPID_DIZZY_CALLOUTS: [&str; 3] = ["whoaaa!", "too fast!", "so dizzy!"];

fn pick_word(words: &[&'static str], pokes: u32) -> &'static str {
    words[(pokes.saturating_sub(1) as usize) % words.len()]
}

fn callout_for_mood(mood: Mood, pokes: u32) -> &'static str {
    match mood {
        Mood::Happy => pick_word(&["boing!", "squish!", "bloop!", "plop!"], pokes),
        Mood::Giggle => pick_word(&["hehehe!", "giggle!", "tickles!"], pokes),
        Mood::Surprised => pick_word(&["oh!", "boop!", "bonk!", "huh?!"], pokes),
        Mood::Shy => pick_word(&["eep!", "heehee", "stahp~"], pokes),
        Mood::Blep => pick_word(&["blep!", "mlem!", "extra briny!"], pokes),
        Mood::Love => pick_word(&["aww ♥", "luv u!", "sweet!"], pokes),
        Mood::Smug => pick_word(&["heh.", "smooth.", "nice."], pokes),
        Mood::Starry => pick_word(&["sparkly!", "ooh!", "shiny!"], pokes),
        Mood::Sleepy => pick_word(&["yawn…", "cozy…", "zzz"], pokes),
        Mood::Yay => pick_word(&["yay!", "sproing!", "again!"], pokes),
        Mood::Wink => pick_word(&["wink!", "gotcha~", "hehe ;)"], pokes),
        Mood::Cool => pick_word(&["cool.", "chill.", "no sweat."], pokes),
        Mood::Dizzy => pick_word(&FLING_CALLOUTS, pokes),
        _ => pick_word(&POKE_CALLOUTS, pokes),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    Bubble,
    Star,
    Heart,
}

#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub kind: ParticleKind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub size: f32,
    pub age: f32,
    pub max_age: f32,
    pub rotation: f32,
    pub spin: f32,
}

#[derive(Clone, Debug)]
pub struct Callout {
    pub text: &'static str,
    pub x: f32,
    pub y: f32,
    pub age: f32,
    pub max_age: f32,
}

/// How hard a squish was, 0 to 1: how far it was stretched (full at 1.2
/// caper radii) or how long it was held (full at 2 s), whichever is more.
/// A quick tap is 0. Mirrors web's `squishPower`.
pub fn squish_power(stretch: f32, hold_sec: f32) -> f32 {
    let power = (stretch / 1.2).max((hold_sec - 0.25) / 1.75);
    if power.is_finite() {
        power.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Clone, Debug)]
pub struct SquishyCaper {
    pub elapsed: f32,
    pub reduced_motion: bool,
    pub error: bool,
    /// False for loading indicators, whose idle play never rests.
    rests: bool,
    /// `elapsed` at the last touch, hover or reaction.
    active_at: f32,

    pub pressed: bool,
    pub hovering: bool,
    drag_target_x: f32,
    drag_target_y: f32,
    drag_start_x: f32,
    drag_start_y: f32,
    drag_travel: f32,
    /// `elapsed` when the current press began.
    pressed_at: f32,
    /// How hard the last released squish was, 0 (a tap) to 1; see [`squish_power`].
    pub last_power: f32,
    hover_x: f32,
    hover_y: f32,

    pub pull_x: f32,
    pub pull_y: f32,
    pull_vx: f32,
    pull_vy: f32,
    pub squish: f32,
    squish_v: f32,
    pub spin: f32,
    spin_v: f32,

    hop_phase: f32,
    pub hop_y: f32,
    pub idle_squish: f32,
    pub look_x: f32,
    pub look_y: f32,
    blink_timer: f32,
    pub blink_progress: f32,

    pub pokes: u32,
    rapid_pokes: u32,
    last_poke_elapsed: f32,
    pub mood: Mood,
    mood_timer: f32,
    /// Monotonically integrated dizzy eye spiral angle (radians) so spin decelerates smoothly without reversing.
    pub dizzy_spin: f32,
    ambient_sparkle_timer: f32,
    next_id: u32,
    pub particles: Vec<Particle>,
    pub callout: Option<Callout>,
}

impl Default for SquishyCaper {
    fn default() -> Self {
        Self::new(false)
    }
}

impl SquishyCaper {
    /// True when nothing moves, so native hosts can skip per-frame redraws:
    /// with reduced motion once a reaction ends, and otherwise once a resting
    /// mascot's idle play has wound down ([`IDLE_REST_SEC`]).
    pub fn is_idle_at_rest(&self) -> bool {
        !self.pressed
            && self.mood == Mood::Idle
            && self.particles.is_empty()
            && self.callout.is_none()
            && self.squish.abs() < 0.002
            && self.squish_v.abs() < 0.002
            && (self.reduced_motion || self.wound_down())
    }

    fn wound_down(&self) -> bool {
        !self.hovering
            && self.rest_ramp() == 0.0
            && self.blink_progress == 0.0
            && [
                self.hop_y,
                self.idle_squish,
                self.look_x,
                self.look_y,
                self.spin,
                self.spin_v,
                self.pull_x,
                self.pull_y,
                self.pull_vx,
                self.pull_vy,
            ]
            .iter()
            .all(|value| value.abs() < 0.002)
    }

    /// 1 while the idle play runs; winds to 0 once a resting mascot has gone
    /// [`IDLE_REST_SEC`] without interaction.
    fn rest_ramp(&self) -> f32 {
        if !self.rests {
            return 1.0;
        }
        1.0 - smoothstep((self.elapsed - self.active_at - IDLE_REST_SEC) / IDLE_RAMP_DURATION_SEC)
    }

    /// A loading indicator: its idle play never rests, so a slow load never
    /// looks stuck.
    pub fn loading(reduced_motion: bool) -> Self {
        Self {
            rests: false,
            ..Self::new(reduced_motion)
        }
    }

    pub fn new(reduced_motion: bool) -> Self {
        Self {
            elapsed: 0.0,
            reduced_motion,
            error: false,
            rests: true,
            active_at: 0.0,
            pressed: false,
            hovering: false,
            drag_target_x: 0.0,
            drag_target_y: 0.0,
            drag_start_x: 0.0,
            drag_start_y: 0.0,
            drag_travel: 0.0,
            pressed_at: 0.0,
            last_power: 0.0,
            hover_x: 0.0,
            hover_y: 0.0,
            pull_x: 0.0,
            pull_y: 0.0,
            pull_vx: 0.0,
            pull_vy: 0.0,
            squish: 0.0,
            squish_v: 0.0,
            spin: 0.0,
            spin_v: 0.0,
            hop_phase: 0.0,
            hop_y: 0.0,
            idle_squish: 0.0,
            look_x: 0.0,
            look_y: 0.0,
            blink_timer: 2.2,
            blink_progress: 0.0,
            pokes: 0,
            rapid_pokes: 0,
            last_poke_elapsed: -10.0,
            mood: Mood::Idle,
            mood_timer: 0.0,
            dizzy_spin: 0.0,
            ambient_sparkle_timer: 0.72,
            next_id: 1,
            particles: Vec::new(),
            callout: None,
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.pull_x = 0.0;
            self.pull_y = 0.0;
            self.pull_vx = 0.0;
            self.pull_vy = 0.0;
            self.squish = 0.0;
            self.squish_v = 0.0;
            self.spin = 0.0;
            self.spin_v = 0.0;
            self.hop_y = 0.0;
            self.idle_squish = 0.0;
            self.particles.clear();
        }
    }

    pub fn set_error(&mut self, error: bool) {
        if self.error != error {
            self.error = error;
            self.mood = if error { Mood::Worried } else { Mood::Idle };
            self.mood_timer = 0.0;
        }
    }

    pub fn idle_ramp(&self) -> f32 {
        if self.error || self.reduced_motion {
            return 0.0;
        }
        smoothstep((self.elapsed - FAST_LOAD_CALM_SEC) / IDLE_RAMP_DURATION_SEC)
    }

    pub fn hint_opacity(&self) -> f32 {
        if self.error || self.pokes > 0 || self.pressed {
            return 0.0;
        }
        smoothstep((self.elapsed - HINT_DELAY_SEC) / 0.45)
    }

    pub fn sub_caption(&self) -> Option<String> {
        if self.error {
            return None;
        }
        if self.pokes > 0 {
            return Some(match self.mood {
                Mood::Dizzy => "whoaaa—dizzy!!".to_owned(),
                Mood::Blep => "blep.".to_owned(),
                Mood::Love => "aww, thanks!".to_owned(),
                Mood::Starry => "oooh, shiny!".to_owned(),
                Mood::Smug => "too smooth.".to_owned(),
                Mood::Shy => "heehee, stop it~".to_owned(),
                Mood::Giggle => "hey, that tickles!".to_owned(),
                Mood::Surprised => "whoa, boop!".to_owned(),
                Mood::Sleepy => "five more minutes…".to_owned(),
                Mood::Yay => "again, again!".to_owned(),
                Mood::Wink => "you're fun ;)".to_owned(),
                Mood::Cool => "stretched, not stirred.".to_owned(),
                _ if self.pokes >= 10 => format!("{} squishes! new record?", self.pokes),
                _ if self.pokes >= 6 => "okay okay, still loading!".to_owned(),
                _ if self.pokes >= 3 => "hey, that tickles!".to_owned(),
                _ if self.pokes == 2 => "squishy, right?".to_owned(),
                _ => "boing!".to_owned(),
            });
        }
        if self.elapsed < QUIP_DELAY_SEC {
            return None;
        }
        let idx = ((self.elapsed - QUIP_DELAY_SEC) / 3.4) as usize % WAITING_QUIPS.len();
        Some(WAITING_QUIPS[idx].to_owned())
    }

    pub fn press(&mut self, nx: f32, ny: f32) {
        self.pressed = true;
        self.drag_start_x = nx.clamp(-1.5, 1.5);
        self.drag_start_y = ny.clamp(-1.5, 1.5);
        self.drag_target_x = (nx * 0.25).clamp(-0.35, 0.35);
        self.drag_target_y = (ny * 0.25).clamp(-0.35, 0.35);
        self.drag_travel = 0.0;
        self.pressed_at = self.elapsed;

        if self.reduced_motion {
            self.pokes = self.pokes.saturating_add(1);
            let cycle = [
                Mood::Happy,
                Mood::Giggle,
                Mood::Blep,
                Mood::Love,
                Mood::Starry,
                Mood::Shy,
                Mood::Smug,
                Mood::Surprised,
                Mood::Sleepy,
                Mood::Yay,
                Mood::Wink,
                Mood::Cool,
            ];
            self.mood = cycle[(self.pokes as usize - 1) % cycle.len()];
            self.mood_timer = 1.6;
            let text = callout_for_mood(self.mood, self.pokes);
            self.callout = Some(Callout {
                text,
                x: 0.0,
                y: -0.95,
                age: 0.0,
                max_age: 0.95,
            });
            return;
        }

        self.squish_v += 4.2;
        self.mood = Mood::Squished;
        self.mood_timer = 0.0;
    }

    pub fn move_pointer(&mut self, nx: f32, ny: f32) {
        self.hovering = true;
        self.hover_x = nx.clamp(-2.5, 2.5);
        self.hover_y = ny.clamp(-2.5, 2.5);

        if !self.pressed || self.reduced_motion {
            return;
        }

        let dx = nx - self.drag_start_x;
        let dy = ny - self.drag_start_y;
        let next_x = rubber_band(dx * 0.95, 1.15);
        let next_y = rubber_band(dy * 0.95, 1.15);
        self.drag_travel = self.drag_travel.max(dx.hypot(dy));
        self.drag_target_x = next_x;
        self.drag_target_y = next_y;

        self.mood = if next_x.hypot(next_y) > STRETCHED_FACE_STRETCH {
            Mood::Stretched
        } else {
            Mood::Squished
        };
    }

    pub fn leave_pointer(&mut self) {
        self.hovering = false;
    }

    pub fn release(&mut self) -> bool {
        if !self.pressed {
            return false;
        }
        self.pressed = false;
        let stretch = self.pull_x.hypot(self.pull_y);
        self.last_power = squish_power(
            stretch.max(self.drag_travel * 0.8),
            self.elapsed - self.pressed_at,
        );
        if self.reduced_motion {
            return false;
        }

        let flung = stretch > FLING_STRETCH || self.drag_travel > FLING_TRAVEL;
        let pulled = self.drag_travel > PULL_TRAVEL;

        let since_last = self.elapsed - self.last_poke_elapsed;
        self.rapid_pokes = if since_last < 0.85 {
            self.rapid_pokes.saturating_add(1)
        } else {
            1
        };
        self.last_poke_elapsed = self.elapsed;
        self.pokes = self.pokes.saturating_add(1);

        self.squish_v -= if flung { 9.5 } else { 7.4 };
        self.pull_vx -= self.pull_x * 5.2;
        self.pull_vy -= self.pull_y * 5.2;

        let rapid_burst = !flung && self.rapid_pokes >= 9;
        if flung || rapid_burst {
            self.rapid_pokes = 0;
            let dir = if self.pull_x >= 0.0 { 1.0 } else { -1.0 };
            self.spin_v += dir * if flung { 14.5 } else { 12.0 };
            self.mood = Mood::Dizzy;
            self.mood_timer = 2.1;
            self.spawn_particles(8, Some(ParticleKind::Star));
            let text = if flung {
                pick_word(&FLING_CALLOUTS, self.pokes)
            } else {
                pick_word(&RAPID_DIZZY_CALLOUTS, self.pokes)
            };
            self.callout = Some(Callout {
                text,
                x: (self.pull_x * 0.4).clamp(-0.5, 0.5),
                y: -0.95,
                age: 0.0,
                max_age: 0.95,
            });
        } else {
            let dir = if self.pokes.is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            let cycle: &[Mood] = if pulled {
                &PULL_MOOD_CYCLE
            } else {
                &RELEASE_MOOD_CYCLE
            };
            let mood = cycle[(self.pokes as usize - 1) % cycle.len()];
            let spin_boost = match mood {
                _ if pulled => 5.2,
                Mood::Blep | Mood::Starry => 4.5,
                Mood::Sleepy => 1.8,
                _ => 3.2,
            };
            self.spin_v += dir * spin_boost;
            self.mood = mood;
            self.mood_timer = match mood {
                _ if pulled => 1.9,
                Mood::Blep | Mood::Love | Mood::Starry => 1.9,
                _ => 1.6,
            };
            let bias = match mood {
                Mood::Love | Mood::Shy => Some(ParticleKind::Heart),
                Mood::Starry | Mood::Yay | Mood::Wink => Some(ParticleKind::Star),
                _ => None,
            };
            let count = if matches!(mood, Mood::Love | Mood::Starry | Mood::Yay) {
                6
            } else {
                4
            };
            self.spawn_particles(count, bias);
            self.callout = Some(Callout {
                text: callout_for_mood(mood, self.pokes),
                x: dir * 0.18,
                y: -0.92,
                age: 0.0,
                max_age: 0.95,
            });
        }

        self.drag_target_x = 0.0;
        self.drag_target_y = 0.0;
        flung
    }

    pub fn poke(&mut self, fling: bool) {
        self.press(
            if fling { 0.8 } else { 0.0 },
            if fling { -0.3 } else { 0.1 },
        );
        if !self.reduced_motion {
            if fling {
                self.pull_x = 1.0;
                self.pull_y = -0.42;
                self.drag_travel = 1.8;
            } else {
                self.squish = 0.36;
                self.pull_x = if self.pokes.is_multiple_of(2) {
                    0.16
                } else {
                    -0.16
                };
                self.pull_y = 0.12;
            }
        }
        self.release();
    }

    pub fn step(&mut self, raw_dt: f32) {
        let dt = if raw_dt.is_finite() {
            raw_dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return;
        }
        self.elapsed += dt;

        if !self.pressed && self.mood == Mood::Dizzy {
            let slowdown = if self.mood_timer < DIZZY_SLOWDOWN_SEC {
                smoothstep(1.0 - self.mood_timer / DIZZY_SLOWDOWN_SEC)
            } else {
                0.0
            };
            let speed_factor = 0.12 + 0.88 * (1.0 - slowdown);
            self.dizzy_spin = (self.dizzy_spin + dt * 5.6 * speed_factor) % (2.0 * PI);
        }
        if !self.pressed && self.mood_timer > 0.0 {
            self.mood_timer = (self.mood_timer - dt).max(0.0);
            if self.mood_timer == 0.0 {
                self.mood = if self.error {
                    Mood::Worried
                } else {
                    Mood::Idle
                };
            }
        }

        if let Some(callout) = &mut self.callout {
            callout.age += dt;
            if callout.age >= callout.max_age {
                self.callout = None;
            }
        }

        if self.pressed || self.hovering || self.mood_timer > 0.0 || self.callout.is_some() {
            self.active_at = self.elapsed;
        }

        if self.reduced_motion {
            self.hop_y = 0.0;
            self.idle_squish = 0.0;
            self.blink_progress = 0.0;
            self.look_x = 0.0;
            self.look_y = 0.0;
            return;
        }

        let mut remaining = dt;
        let max_step = 1.0 / 60.0;
        while remaining > 1e-5 {
            let h = remaining.min(max_step);
            self.step_sub(h);
            remaining -= h;
        }
    }

    fn step_sub(&mut self, dt: f32) {
        let rest = self.rest_ramp();
        let ramp = self.idle_ramp() * rest;

        let (pull_k, pull_c) = if self.pressed {
            (340.0, 24.0)
        } else {
            (250.0, 11.2)
        };
        let (tx, ty) = if self.pressed {
            (self.drag_target_x, self.drag_target_y)
        } else {
            (0.0, 0.0)
        };
        self.pull_vx += ((tx - self.pull_x) * pull_k - self.pull_vx * pull_c) * dt;
        self.pull_vy += ((ty - self.pull_y) * pull_k - self.pull_vy * pull_c) * dt;
        self.pull_x = (self.pull_x + self.pull_vx * dt).clamp(-1.45, 1.45);
        self.pull_y = (self.pull_y + self.pull_vy * dt).clamp(-1.45, 1.45);

        let squish_target = if self.pressed {
            (0.44 - self.drag_target_x.hypot(self.drag_target_y) * 0.25).max(0.14)
        } else {
            0.0
        };
        let (squish_k, squish_c) = if self.pressed {
            (310.0, 22.0)
        } else {
            (285.0, 11.6)
        };
        self.squish_v += ((squish_target - self.squish) * squish_k - self.squish_v * squish_c) * dt;
        self.squish = (self.squish + self.squish_v * dt).clamp(-0.65, 0.72);

        let sneaky = (!self.pressed && !self.hovering && !self.error)
            .then(|| Self::sneaky_peek_gaze(self.elapsed));
        let spin_target = if self.pressed {
            (self.pull_x * 0.28).clamp(-0.35, 0.35)
        } else if self.hovering && !self.error {
            (self.hover_x * 0.045).clamp(-0.06, 0.06)
        } else {
            sneaky.map_or(0.0, |(_, _, lean)| lean) * ramp
        };
        let (spin_k, spin_c) = if self.pressed {
            (180.0, 18.0)
        } else {
            (125.0, 8.4)
        };
        self.spin_v += ((spin_target - self.spin) * spin_k - self.spin_v * spin_c) * dt;
        self.spin = (self.spin + self.spin_v * dt).clamp(-PI * 3.0, PI * 3.0);

        if !self.pressed && !self.error && ramp > 0.0 {
            self.hop_phase += dt * 4.35;
            let raw = self.hop_phase.sin();
            let bounce = raw.max(0.0);
            let land = (-raw).max(0.0);
            let target_hop = -bounce * bounce * 0.24 * ramp;
            let target_squish = (land * 0.14 - bounce * 0.09) * ramp;
            let blend = (dt * 12.0).min(1.0);
            self.hop_y += (target_hop - self.hop_y) * blend;
            self.idle_squish += (target_squish - self.idle_squish) * blend;

            self.ambient_sparkle_timer -= dt;
            if self.ambient_sparkle_timer <= 0.0 {
                self.ambient_sparkle_timer =
                    1.05 + (self.next_id.wrapping_mul(23) % 5) as f32 * 0.14;
                if self.particles.len() < 4 {
                    self.spawn_ambient_sparkle();
                }
            }
        } else {
            let blend = (dt * 14.0).min(1.0);
            self.hop_y += (0.0 - self.hop_y) * blend;
            self.idle_squish += (0.0 - self.idle_squish) * blend;
        }

        let (target_lx, target_ly) = if self.pressed {
            (
                (self.pull_x * 0.95).clamp(-1.2, 1.2),
                (self.pull_y * 0.95).clamp(-1.0, 1.0),
            )
        } else if self.hovering {
            (
                (self.hover_x * 0.72).clamp(-1.25, 1.25),
                (self.hover_y * 0.65).clamp(-1.0, 1.0),
            )
        } else if let Some((lx, ly, _)) = sneaky
            && ramp > 0.0
        {
            (lx * ramp, ly * ramp)
        } else {
            (0.0, 0.0)
        };
        let gaze_blend = (dt * 14.0).min(1.0);
        self.look_x += (target_lx - self.look_x) * gaze_blend;
        self.look_y += (target_ly - self.look_y) * gaze_blend;

        // Resting eyes stay open: a blink in progress finishes, the next waits.
        if rest > 0.0 || self.blink_timer < 0.14 {
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_timer = 2.6 + (((self.elapsed * 13.0) as u32 % 7) as f32) * 0.28;
            }
        }
        self.blink_progress = if self.blink_timer < 0.14 {
            ((self.blink_timer / 0.14) * PI).sin()
        } else {
            0.0
        };

        let drag_decay = 0.25f32.powf(dt);
        self.particles.retain_mut(|p| {
            p.age += dt;
            if p.age >= p.max_age {
                return false;
            }
            p.vy += 1.65 * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vx *= drag_decay;
            p.rotation += p.spin * dt;
            true
        });
    }

    /// Smooth 0..1 recovery blend during the tail of a dizzy mood so spiral eyes,
    /// wavy mouth, and blush ease back into the normal idle face instead of snapping.
    pub fn dizzy_recovery(&self) -> f32 {
        if self.mood != Mood::Dizzy || self.error || self.mood_timer >= DIZZY_RECOVER_SEC {
            return 0.0;
        }
        smoothstep(1.0 - self.mood_timer / DIZZY_RECOVER_SEC)
    }

    pub fn blush_opacity(&self) -> f32 {
        if self.error {
            return 0.0;
        }
        if matches!(self.mood, Mood::Shy | Mood::Love) {
            return 0.78;
        }
        let idle_blush = if self.hovering {
            0.44
        } else {
            0.28 * self.idle_ramp()
        };
        if self.mood == Mood::Dizzy {
            let recover = self.dizzy_recovery();
            return 0.62 + (idle_blush - 0.62) * recover;
        }
        if self.show_blush() {
            return 0.62;
        }
        idle_blush
    }

    /// Sneaky "crossing the street" left/right eye look when idle.
    pub fn sneaky_peek_gaze(elapsed: f32) -> (f32, f32, f32) {
        if elapsed <= FAST_LOAD_CALM_SEC {
            return (0.0, 0.0, 0.0);
        }
        let t = (elapsed - FAST_LOAD_CALM_SEC) % 3.5;
        if t < 0.14 {
            (0.0, -0.04, 0.0)
        } else if t < 0.68 {
            (-1.18, -0.08, -0.038)
        } else if t < 1.24 {
            (1.18, -0.08, 0.038)
        } else if t < 1.60 {
            (-0.92, -0.05, -0.028)
        } else if t < 2.02 {
            (0.0, 0.04, 0.0)
        } else {
            let rest = t - 2.02;
            ((rest * 2.1).sin() * 0.34, (rest * 1.6).cos() * 0.14, 0.0)
        }
    }

    fn spawn_ambient_sparkle(&mut self) {
        let kinds = [
            ParticleKind::Star,
            ParticleKind::Bubble,
            ParticleKind::Heart,
            ParticleKind::Bubble,
        ];
        self.next_id = self.next_id.wrapping_add(1);
        let side = if self.next_id.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let angle = -PI / 2.0 + side * (0.45 + (self.next_id.wrapping_mul(17) % 5) as f32 * 0.12);
        self.particles.push(Particle {
            kind: kinds[(self.next_id as usize) % kinds.len()],
            x: side * (0.62 + (self.next_id.wrapping_mul(13) % 4) as f32 * 0.08),
            y: -0.35 + (self.next_id.wrapping_mul(11) % 4) as f32 * 0.12,
            vx: angle.cos() * 0.62,
            vy: angle.sin() * 0.78 - 0.25,
            size: 0.072 + (self.next_id.wrapping_mul(7) % 3) as f32 * 0.014,
            age: 0.0,
            max_age: 0.85,
            rotation: angle,
            spin: side * 2.4,
        });
        if self.particles.len() > 16 {
            let extra = self.particles.len() - 16;
            self.particles.drain(0..extra);
        }
    }

    fn spawn_particles(&mut self, count: usize, bias: Option<ParticleKind>) {
        let kinds: &[ParticleKind] = match bias {
            Some(ParticleKind::Heart) => &[
                ParticleKind::Heart,
                ParticleKind::Heart,
                ParticleKind::Bubble,
                ParticleKind::Star,
            ],
            Some(ParticleKind::Star) => &[
                ParticleKind::Star,
                ParticleKind::Bubble,
                ParticleKind::Star,
                ParticleKind::Bubble,
                ParticleKind::Heart,
            ],
            _ => &[
                ParticleKind::Bubble,
                ParticleKind::Bubble,
                ParticleKind::Star,
                ParticleKind::Heart,
            ],
        };
        let denom = count.saturating_sub(1).max(1) as f32;
        for i in 0..count {
            self.next_id = self.next_id.wrapping_add(1);
            let jitter = ((self.next_id.wrapping_mul(37) % 10) as f32 - 5.0) * 0.04;
            let angle = -PI * 0.88 + (PI * 0.76 * i as f32) / denom + jitter;
            let speed = 1.45 + ((self.next_id.wrapping_mul(53) % 10) as f32) * 0.12;
            self.particles.push(Particle {
                kind: kinds[(self.next_id as usize + i) % kinds.len()],
                x: self.pull_x * 0.35 + angle.cos() * 0.55,
                y: self.pull_y * 0.35 + angle.sin() * 0.45,
                vx: angle.cos() * speed,
                vy: angle.sin() * speed - 0.55,
                size: 0.085 + ((self.next_id.wrapping_mul(19) % 5) as f32) * 0.018,
                age: 0.0,
                max_age: 0.65 + ((self.next_id.wrapping_mul(29) % 5) as f32) * 0.08,
                rotation: angle,
                spin: if i.is_multiple_of(2) { 3.8 } else { -3.8 },
            });
        }
        if self.particles.len() > 16 {
            let excess = self.particles.len() - 16;
            self.particles.drain(0..excess);
        }
    }

    pub fn deform(&self, p: Point, face_parallax: f32) -> Point {
        let total_squish = (self.squish + self.idle_squish).clamp(-0.58, 0.65);
        let sy = (1.0 - total_squish * 0.4).clamp(0.58, 1.45);
        let mut sx = 1.0 / sy.sqrt();
        if total_squish > 0.0 && p.y > 0.0 {
            sx += p.y * total_squish * 0.18;
        }

        let mut x = p.x * sx;
        let mut y = p.y * sy;

        let pull_mag = self.pull_x.hypot(self.pull_y);
        if pull_mag > 0.001 {
            let ux = self.pull_x / pull_mag;
            let uy = self.pull_y / pull_mag;
            let along = p.x * ux + p.y * uy;
            let perp = -p.x * uy + p.y * ux;

            let pull_weight = 0.42 + 0.58 * along.clamp(-0.45, 1.0);
            let cinch = 1.0 - 0.14 * pull_mag.min(1.15);
            let stretch_along = along + pull_mag * 0.56 * pull_weight;
            let cinched_perp = perp * cinch;

            let pulled_x = stretch_along * ux - cinched_perp * uy;
            let pulled_y = stretch_along * uy + cinched_perp * ux;

            let blend = (pull_mag * 1.4).min(1.0);
            x += (pulled_x - p.x) * blend;
            y += (pulled_y - p.y) * blend;
        }

        if face_parallax > 0.0 {
            x += self.pull_x * face_parallax;
            y += self.pull_y * face_parallax;
        }

        if self.spin.abs() > 0.0005 {
            let (s, c) = self.spin.sin_cos();
            let rx = x * c - y * s;
            let ry = x * s + y * c;
            x = rx;
            y = ry;
        }

        let settle_y = if total_squish > 0.0 {
            total_squish * 0.14
        } else {
            0.0
        };
        y += self.hop_y + settle_y;
        Point { x, y }
    }

    pub fn total_squish(&self) -> f32 {
        self.squish + self.idle_squish
    }

    pub fn show_blush(&self) -> bool {
        matches!(
            self.mood,
            Mood::Squished
                | Mood::Happy
                | Mood::Blep
                | Mood::Dizzy
                | Mood::Love
                | Mood::Starry
                | Mood::Shy
                | Mood::Giggle
                | Mood::Yay
                | Mood::Wink
        )
    }
}

fn smoothstep(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

fn rubber_band(value: f32, limit: f32) -> f32 {
    let sign = if value < 0.0 { -1.0 } else { 1.0 };
    sign * limit * (value.abs() / limit).tanh()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SquishySound {
    Squish,
    Boing,
    Blep,
    Dizzy,
}

impl SquishySound {
    pub fn for_release(mood: Mood) -> Self {
        match mood {
            Mood::Dizzy => Self::Dizzy,
            Mood::Blep => Self::Blep,
            _ => Self::Boing,
        }
    }
}

/// Synthesizes a short, soft, click-free 24 kHz mono 16-bit PCM WAV buffer
/// for Squishy Caper interactions. Never auto-plays; callers invoke only on
/// explicit user press/release/poke gestures.
pub fn synthesize_wav(sound: SquishySound, poke_index: u32) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 24_000;
    const PITCHES: [f64; 5] = [1.0, 1.06, 1.12, 1.19, 0.94];
    let pitch = PITCHES[(poke_index as usize) % PITCHES.len()];
    let duration = match sound {
        SquishySound::Squish => 0.075,
        SquishySound::Boing => 0.145,
        SquishySound::Blep => 0.135,
        SquishySound::Dizzy => 0.21,
    };
    let count = (f64::from(SAMPLE_RATE) * duration) as usize;
    let data_size = (count * 2) as u32;
    let chunk_size = 36 + data_size;

    let mut wav = Vec::with_capacity(44 + data_size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&chunk_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());

    let sr = f64::from(SAMPLE_RATE);
    let tau = std::f64::consts::TAU;
    let mut phase = 0.0_f64;
    let mut phase2 = 0.0_f64;

    for i in 0..count {
        let t = (i as f64) / sr;
        let sample = match sound {
            SquishySound::Squish => {
                let u = (t / 0.068).min(1.0);
                let freq = (275.0 * (148.0_f64 / 275.0).powf(u)) * pitch;
                phase += tau * freq / sr;
                let env = (t / 0.008).min(1.0) * (-t * 48.0).exp();
                phase.sin() * env * 0.11
            }
            SquishySound::Boing => {
                let u = (t / 0.09).min(1.0);
                let base_freq = if u < 1.0 {
                    210.0 * (415.0_f64 / 210.0).powf(u)
                } else {
                    415.0 * (340.0_f64 / 415.0).powf(((t - 0.09) / 0.055).min(1.0))
                } * pitch;
                let wobble = (tau * 24.0 * t).sin() * 16.0 * pitch * (-t * 16.0).exp();
                phase += tau * (base_freq + wobble) / sr;
                let env = (t / 0.01).min(1.0) * (-t * 26.0).exp();
                phase.sin() * env * 0.12
            }
            SquishySound::Blep => {
                let s1 = if t < 0.055 {
                    let freq = 345.0 * pitch * (1.0 + 0.12 * (t / 0.055));
                    phase += tau * freq / sr;
                    phase.sin() * (t / 0.007).min(1.0) * (-t * 42.0).exp() * 0.10
                } else {
                    0.0
                };
                let s2 = if t >= 0.048 {
                    let t2 = t - 0.048;
                    let freq = 520.0 * pitch * (1.0 + 0.12 * (t2 / 0.06).min(1.0));
                    phase2 += tau * freq / sr;
                    phase2.sin() * (t2 / 0.007).min(1.0) * (-t2 * 30.0).exp() * 0.115
                } else {
                    0.0
                };
                s1 + s2
            }
            SquishySound::Dizzy => {
                let u = (t / 0.16).min(1.0);
                let base_freq = (260.0 * (585.0_f64 / 260.0).powf(u)) * pitch;
                let wobble = (tau * 30.0 * t).sin() * 28.0 * pitch * (-t * 11.0).exp();
                phase += tau * (base_freq + wobble) / sr;
                phase2 += tau * (base_freq * 2.0) / sr;
                let env = (t / 0.012).min(1.0) * (-t * 18.0).exp();
                (phase.sin() * 0.115 + phase2.sin() * 0.025) * env
            }
        };
        let pcm = (sample.clamp(-1.0, 1.0) * f64::from(i16::MAX)) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_loads_stay_calm_with_no_hint_or_quip() {
        let mut c = SquishyCaper::new(false);
        for _ in 0..10 {
            c.step(0.016);
        }
        assert!(c.elapsed < FAST_LOAD_CALM_SEC);
        assert_eq!(c.idle_ramp(), 0.0);
        assert_eq!(c.hop_y, 0.0);
        assert_eq!(c.hint_opacity(), 0.0);
        assert!(c.sub_caption().is_none());
    }

    #[test]
    fn drag_and_fling_stretch_body_and_settle_cleanly() {
        let mut c = SquishyCaper::new(false);
        c.press(0.2, 0.1);
        c.move_pointer(1.3, -0.7);
        for _ in 0..20 {
            c.step(0.016);
        }
        assert_eq!(c.mood, Mood::Stretched);
        assert!(c.deform(Point { x: 1.0, y: 0.0 }, 0.0).x > 1.1);

        let flung = c.release();
        assert!(flung);
        assert_eq!(c.mood, Mood::Dizzy);
        assert!(!c.particles.is_empty());

        for _ in 0..240 {
            c.step(0.016);
        }
        assert!(c.pull_x.abs() < 0.02);
        assert!(c.pull_y.abs() < 0.02);
        assert_eq!(c.mood, Mood::Idle);
    }

    /// Seconds of 60 Hz frames until the caper rests, giving up at `limit`.
    fn seconds_until_rest(c: &mut SquishyCaper, limit: f32) -> Option<f32> {
        let start = c.elapsed;
        while c.elapsed - start < limit {
            if c.is_idle_at_rest() {
                return Some(c.elapsed - start);
            }
            c.step(1.0 / 60.0);
        }
        None
    }

    #[test]
    fn idle_play_rests_after_quiet_seconds_until_touched_but_loaders_keep_playing() {
        let mut c = SquishyCaper::new(false);
        let rested = seconds_until_rest(&mut c, 20.0).expect("an idle caper rests");
        assert!(
            (IDLE_REST_SEC..IDLE_REST_SEC + 2.0).contains(&rested),
            "{rested}"
        );

        // Hovering wakes it before any frame, so hosts start drawing again;
        // it rests again only after the pointer has been gone a while.
        c.move_pointer(0.5, -0.2);
        assert!(!c.is_idle_at_rest());
        c.step(1.0 / 60.0);
        c.leave_pointer();
        assert!(seconds_until_rest(&mut c, 20.0).unwrap() >= IDLE_REST_SEC);

        // So does a squish, counting from when its reaction ends.
        c.poke(false);
        assert!(!c.is_idle_at_rest());
        assert!(seconds_until_rest(&mut c, 30.0).unwrap() > IDLE_REST_SEC);

        let mut loader = SquishyCaper::loading(false);
        assert_eq!(seconds_until_rest(&mut loader, 30.0), None);
        let mut lowest = 0.0f32;
        for _ in 0..60 {
            loader.step(1.0 / 60.0);
            lowest = lowest.min(loader.hop_y);
        }
        assert!(lowest < -0.1, "the loader still hops: {lowest}");
    }

    #[test]
    fn stalled_frames_and_reduced_motion_are_safe() {
        let mut c = SquishyCaper::new(false);
        c.poke(true);
        c.step(10.0);
        c.step(f32::NAN);
        c.step(f32::INFINITY);
        assert!(c.pull_x.is_finite() && c.squish.is_finite() && c.spin.is_finite());

        let mut reduced = SquishyCaper::new(true);
        for _ in 0..60 {
            reduced.step(0.016);
        }
        assert_eq!(reduced.hop_y, 0.0);
        reduced.poke(true);
        assert_eq!(reduced.pokes, 1);
        assert_eq!(reduced.mood, Mood::Happy);
        assert!(reduced.particles.is_empty());
    }

    #[test]
    fn synthesizes_valid_subtle_wav_buffers() {
        for sound in [
            SquishySound::Squish,
            SquishySound::Boing,
            SquishySound::Blep,
            SquishySound::Dizzy,
        ] {
            let wav = synthesize_wav(sound, 2);
            assert!(wav.len() > 44);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            let peak = wav[44..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c).unsigned_abs())
                .max()
                .unwrap_or(0);
            assert!(
                (500..=6000).contains(&peak),
                "expected subtle peak amplitude, got {peak}"
            );
        }
    }

    #[test]
    fn batcher_flushes_on_idle_cap_and_take() {
        let mut batcher = SquishBatcher::default();
        assert_eq!(batcher.tick(5.0), None);
        assert_eq!(batcher.take(), None);

        assert_eq!(batcher.record(1, 0), None);
        assert_eq!(batcher.record(1, 1), None);
        assert_eq!(batcher.tick(1.5), None);
        assert_eq!(batcher.tick(0.6), Some((2, 1)));
        assert_eq!(batcher.take(), None);

        assert_eq!(batcher.record(199, 0), None);
        assert_eq!(batcher.record(1, 0), Some((200, 0)));
        assert_eq!(batcher.take(), None);

        assert_eq!(batcher.record(3, 1), None);
        assert_eq!(batcher.take(), Some((3, 1)));
    }

    #[test]
    fn sneaky_peek_looks_left_right_and_blushes_softly_when_idle() {
        assert_eq!(SquishyCaper::sneaky_peek_gaze(0.1).0, 0.0);
        assert!(SquishyCaper::sneaky_peek_gaze(0.55).0 < -0.9);
        assert!(SquishyCaper::sneaky_peek_gaze(1.10).0 > 0.9);
        assert!(SquishyCaper::sneaky_peek_gaze(1.65).0 < -0.7);

        let mut c = SquishyCaper::new(false);
        for _ in 0..90 {
            c.step(0.016);
        }
        assert!(c.blush_opacity() > 0.2);
        assert!(!c.particles.is_empty());
    }

    #[test]
    fn medium_pulls_cycle_new_faces_instead_of_always_flinging() {
        let mut c = SquishyCaper::new(false);
        let mut seen = Vec::new();
        for _ in 0..5 {
            c.step(0.05);
            c.elapsed += 1.0; // spaced out, so no rapid-poke burst
            c.press(0.0, 0.0);
            // About 0.9 radii: a fling before, an ordinary finger drag on a small mobile caper.
            c.move_pointer(0.75, -0.5);
            for _ in 0..20 {
                c.step(0.016);
            }
            assert!(!c.release());
            seen.push(c.mood);
        }
        assert_eq!(
            seen,
            [
                Mood::Yay,
                Mood::Wink,
                Mood::Cool,
                Mood::Giggle,
                Mood::Starry
            ]
        );
    }

    #[test]
    fn rapid_pokes_cycle_diverse_emotions_instead_of_repeating_dizzy() {
        let mut c = SquishyCaper::new(false);
        let mut seen = Vec::new();
        let mut dizzy_count = 0;
        for _ in 0..14 {
            c.step(0.1);
            c.poke(false);
            if c.mood == Mood::Dizzy {
                dizzy_count += 1;
            }
            if !seen.contains(&c.mood) {
                seen.push(c.mood);
            }
        }
        assert_eq!(
            dizzy_count, 1,
            "expected only one dizzy burst in 14 rapid pokes"
        );
        assert!(
            seen.len() >= 8,
            "expected at least 8 distinct moods across 14 rapid pokes, got {:?}",
            seen
        );
    }

    #[test]
    fn dizzy_recovery_blends_smoothly_and_decelerates_spin() {
        let mut c = SquishyCaper::new(false);
        c.poke(true);
        assert_eq!(c.mood, Mood::Dizzy);
        assert_eq!(c.dizzy_recovery(), 0.0);

        let mut early_spin_step = 0.0_f32;
        let mut prev_spin = c.dizzy_spin;
        for i in 0..60 {
            c.step(0.016);
            if i == 5 {
                early_spin_step = (c.dizzy_spin - prev_spin).rem_euclid(2.0 * PI);
            }
            prev_spin = c.dizzy_spin;
        }
        assert_eq!(c.dizzy_recovery(), 0.0);

        let mut last_recover = 0.0_f32;
        let mut late_spin_step = early_spin_step;
        while c.mood == Mood::Dizzy {
            let before = c.dizzy_spin;
            c.step(0.016);
            if c.mood == Mood::Dizzy {
                let r = c.dizzy_recovery();
                assert!(r >= last_recover);
                if r > 0.7 {
                    late_spin_step = (c.dizzy_spin - before).rem_euclid(2.0 * PI);
                }
                last_recover = r;
            }
        }
        assert!(last_recover > 0.9);
        assert!(late_spin_step < early_spin_step);
        assert_eq!(c.mood, Mood::Idle);
    }
}

/// Batches loader caper squishes and dizzy flings until a 2-second idle window
/// elapses, the 200-event batch cap is reached, or the loader unmounts.
#[derive(Debug, Default)]
pub struct SquishBatcher {
    pending_squishes: u32,
    pending_flings: u32,
    idle_secs: f32,
}

impl SquishBatcher {
    const IDLE_FLUSH_SECS: f32 = 2.0;
    const MAX_BATCH: u32 = 200;

    pub fn record(&mut self, squishes: u32, flings: u32) -> Option<(u32, u32)> {
        if squishes == 0 && flings == 0 {
            return None;
        }
        self.pending_squishes = self.pending_squishes.saturating_add(squishes);
        self.pending_flings = self.pending_flings.saturating_add(flings);
        self.idle_secs = 0.0;
        if self.pending_squishes >= Self::MAX_BATCH || self.pending_flings >= Self::MAX_BATCH {
            return self.take();
        }
        None
    }

    pub fn tick(&mut self, dt: f32) -> Option<(u32, u32)> {
        if self.pending_squishes == 0 && self.pending_flings == 0 {
            return None;
        }
        let step = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.idle_secs += step;
        if self.idle_secs >= Self::IDLE_FLUSH_SECS {
            return self.take();
        }
        None
    }

    pub fn take(&mut self) -> Option<(u32, u32)> {
        let squishes = self.pending_squishes;
        let flings = self.pending_flings;
        self.pending_squishes = 0;
        self.pending_flings = 0;
        self.idle_secs = 0.0;
        (squishes > 0 || flings > 0).then_some((squishes, flings))
    }
}
