//! Unified liquid navigation glow across the space rail, channels, and direct
//! messages (`caper_client::space_glow`, matching web's `SpaceGlow.tsx`):
//! one continuous SDF contour connecting the active space tile to its active
//! channel via a balanced seam conduit, and smoothly pouring off the rail into
//! an avatar-coloured liquid pill when viewing a DM.
//!
//! Two non-measuring `gtk::Picture` overlays sit behind `rail` (`host`) and
//! behind `sidebar` (`sidebar_host`), each rendering only its tight vertical
//! band on the CPU as a premultiplied texture. Frames come every display frame
//! while moving or glinting, and about 15 a second for the drift at rest while
//! the window is active; reduced motion and power saver keep the last frame
//! until something changes.

use caper_client::space_glow::{self, Follow, NavFrame, Rgb, Spring};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often the glow wants frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pace {
    Still,
    Slow,
    Fast,
}

/// Row bounding rectangle `(x, y, w, h)` in unified stage points (`x >= rail_w`).
pub type RowRect = (f32, f32, f32, f32);

/// Target geometry and colours for one frame of the unified navigation glow.
pub struct NavTarget<'a> {
    /// Selected space index and tile centre y (in host points), `None` in a DM.
    pub space: Option<(usize, f32)>,
    /// Active channel or DM row key and rect in unified stage points (`x >= rail_w`).
    pub row: Option<(&'a str, RowRect)>,
    /// True while viewing a DM (the rail lobe drains into the DM pill).
    pub in_direct: bool,
    /// Target two-hue glow palette (active space icon or active DM avatar).
    pub colors: [Rgb; 2],
    /// All space tile centres and colours for passing-tile colour blends.
    pub space_tiles: &'a [f32],
    pub space_colors: &'a [[Rgb; 2]],
    /// All DM row centres and colours for passing-avatar colour blends.
    pub dm_rows: &'a [f32],
    pub dm_colors: &'a [[Rgb; 2]],
}

/// The unified glow's motion and clocks, independent of GTK.
struct Motion {
    space_y: Option<Spring>,
    space_x: Follow,
    space_pres: Follow,
    row_y: Option<Spring>,
    row_x: Follow,
    row_hw: Follow,
    row_hh: Follow,
    row_pres: Follow,
    col_a: [Follow; 3],
    col_b: [Follow; 3],
    space: Option<usize>,
    row_key: Option<String>,
    in_direct: bool,
    prev_space_y: Option<f32>,
    prev_row_y: Option<f32>,
    /// When the selection last moved, for the rim's glint.
    selected_at: Option<Instant>,
    /// Per-hop seed drawn at each selection change (drives glint & spring jitter).
    seed: f32,
    /// The previous step's frame time while moving, in µs.
    last: Option<i64>,
    /// The drift and breathing clock in seconds. It runs only on fast frames,
    /// so a resting glow that redraws (a scroll, a resize) keeps its phase.
    clock: f32,
    clock_at: Option<Instant>,
    moving: bool,
}

impl Default for Motion {
    fn default() -> Self {
        let [a, b] = space_glow::DEFAULT_COLORS;
        Self {
            space_y: None,
            space_x: Follow::at(32.0),
            space_pres: Follow::at(0.0),
            row_y: None,
            row_x: Follow::at(170.0),
            row_hw: Follow::at(98.0),
            row_hh: Follow::at(16.0),
            row_pres: Follow::at(0.0),
            col_a: [Follow::at(a[0]), Follow::at(a[1]), Follow::at(a[2])],
            col_b: [Follow::at(b[0]), Follow::at(b[1]), Follow::at(b[2])],
            space: None,
            row_key: None,
            in_direct: false,
            prev_space_y: None,
            prev_row_y: None,
            selected_at: None,
            seed: 0.4,
            last: None,
            clock: 0.0,
            clock_at: None,
            moving: false,
        }
    }
}

impl Motion {
    fn shift_row(&mut self, delta: f32) {
        if delta.abs() > 0.01
            && let Some(spring) = &mut self.row_y
        {
            spring.shift(delta);
            if let Some(prev) = &mut self.prev_row_y {
                *prev += delta;
            }
        }
    }

    /// Follows `target` (`animate` false jumps immediately). `now` is the frame
    /// clock time in µs. Returns true when anything changed or is moving.
    fn follow(&mut self, target: &NavTarget<'_>, rail_w: f32, animate: bool, now: i64) -> bool {
        let has_any = target.space.is_some() || target.row.is_some();
        if !has_any {
            let had = self.space_y.is_some() || self.row_y.is_some();
            self.space_y = None;
            self.row_y = None;
            self.space_pres.snap(0.0);
            self.row_pres.snap(0.0);
            self.space = None;
            self.row_key = None;
            self.in_direct = false;
            self.prev_space_y = None;
            self.prev_row_y = None;
            self.selected_at = None;
            self.last = None;
            self.moving = false;
            return had;
        }

        let first = self.space_y.is_none() && self.row_y.is_none();
        let cur_space = target.space.map(|(i, _)| i);
        let cur_row = target.row.map(|(k, _)| k);
        let selection_changed = cur_space != self.space
            || cur_row != self.row_key.as_deref()
            || target.in_direct != self.in_direct;

        let instant = Instant::now();
        if selection_changed {
            if !first && animate {
                self.selected_at = Some(instant);
                self.seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.4, |d| d.subsec_nanos() as f32 / 1e9);
            }
            if self.in_direct
                && !target.in_direct
                && self.space_pres.value < 0.08
                && animate
                && let Some(ry) = self.row_y
            {
                self.space_y = Some(Spring::at(ry.y));
                self.space_x
                    .snap(self.row_x.value - self.row_hw.value + 12.0);
            }
            self.space = cur_space;
            self.row_key = cur_row.map(str::to_owned);
            self.in_direct = target.in_direct;
        }

        let row_rect = target
            .row
            .map(|(_, (x, y, w, h))| (x + w * 0.5, y + h * 0.5, w * 0.5, h * 0.5));
        let target_sp_pres = if !target.in_direct && target.space.is_some() {
            1.0
        } else {
            0.0
        };
        let target_sp_x = if target_sp_pres > 0.5 {
            rail_w * 0.5
        } else if let Some((cx, _, hw, _)) = row_rect {
            cx - hw + 14.0
        } else {
            rail_w * 0.5
        };
        let target_sp_y = if let Some((_, sy)) = target.space {
            sy
        } else if let Some((_, cy, _, _)) = row_rect {
            cy
        } else {
            26.0
        };

        let target_row_pres = if row_rect.is_some() { 1.0 } else { 0.0 };
        let (target_row_x, target_row_y, target_row_hw, target_row_hh) =
            if let Some((cx, cy, hw, hh)) = row_rect {
                (cx, cy, hw, hh)
            } else {
                // Hold the current row y if no row is active so the pill never
                // flies across the sidebar toward the space tile.
                (
                    rail_w + 8.0,
                    self.row_y.map_or(target_sp_y, |s| s.y),
                    10.0,
                    14.0,
                )
            };

        // 1:1 scroll lock when the active space or row moves without a selection change.
        if !first && !selection_changed && animate {
            if let (Some(prev_sy), Some((_, new_sy)), Some(sp)) =
                (self.prev_space_y, target.space, &mut self.space_y)
                && new_sy != prev_sy
            {
                if !self.moving && (sp.y - prev_sy).abs() < 0.5 {
                    *sp = Spring::at(new_sy);
                } else {
                    sp.shift(new_sy - prev_sy);
                }
            }
            if let (Some(prev_ry), Some((_, new_ry, _, _)), Some(rw)) =
                (self.prev_row_y, row_rect, &mut self.row_y)
                && new_ry != prev_ry
            {
                if !self.moving && (rw.y - prev_ry).abs() < 0.5 {
                    *rw = Spring::at(new_ry);
                } else {
                    rw.shift(new_ry - prev_ry);
                }
            }
        }
        self.prev_space_y = target.space.map(|(_, sy)| sy);
        self.prev_row_y = row_rect.map(|(_, cy, _, _)| cy);

        if first || !animate {
            let changed = first
                || selection_changed
                || self.space_y.is_none_or(|s| (s.y - target_sp_y).abs() > 0.1)
                || self.row_y.is_none_or(|s| (s.y - target_row_y).abs() > 0.1)
                || (self.space_pres.value - target_sp_pres).abs() > 0.01
                || (self.row_pres.value - target_row_pres).abs() > 0.01;
            self.space_y = Some(Spring::at(target_sp_y));
            self.space_x.snap(target_sp_x);
            self.space_pres.snap(target_sp_pres);
            self.row_y = Some(Spring::at(target_row_y));
            self.row_x.snap(target_row_x);
            self.row_hw.snap(target_row_hw);
            self.row_hh.snap(target_row_hh);
            self.row_pres.snap(target_row_pres);
            for i in 0..3 {
                self.col_a[i].snap(target.colors[0][i]);
                self.col_b[i].snap(target.colors[1][i]);
            }
            self.last = None;
            self.moving = false;
            return changed;
        }

        let dt = self.last.map_or(1.0 / 120.0, |last| {
            ((now - last).max(0) as f32 / 1e6).max(if selection_changed {
                1.0 / 120.0
            } else {
                0.0
            })
        });
        self.last = Some(now);

        // Seed once: below the 0.05 seed only, or a 120 Hz frame never grows past the bar.
        if target_row_pres > 0.5
            && self.row_pres.value < 0.05
            && !target.in_direct
            && let Some((_, cy, _, hh)) = row_rect
        {
            self.row_y = Some(Spring::at(cy));
            self.row_x.snap(rail_w + 12.0);
            self.row_hw.snap(14.0);
            self.row_hh.snap(hh * 0.85);
            self.row_pres.snap(0.05);
        }

        let sp_spring = self.space_y.get_or_insert(Spring::at(target_sp_y));
        let row_spring = self.row_y.get_or_insert(Spring::at(target_row_y));

        let mut moving = false;
        moving |= sp_spring.step_seeded(target_sp_y, dt, self.seed);
        moving |= self.space_x.step(target_sp_x, dt, 16.0, 0.74);
        moving |= self.space_pres.step(target_sp_pres, dt, 13.0, 0.78);
        moving |= row_spring.step_seeded(target_row_y, dt, self.seed + 0.37);
        moving |= self.row_x.step(target_row_x, dt, 18.0, 0.78);
        moving |= self.row_hw.step(target_row_hw, dt, 18.0, 0.78);
        moving |= self.row_hh.step(target_row_hh, dt, 18.0, 0.78);
        moving |= self.row_pres.step(target_row_pres, dt, 15.0, 0.80);

        let cols = if target.in_direct
            && self.space_pres.value < 0.08
            && row_spring.velocity.abs() > 10.0
            && !target.dm_rows.is_empty()
        {
            space_glow::colors_at(target.dm_rows, target.dm_colors, row_spring.y)
        } else if !target.in_direct
            && sp_spring.velocity.abs() > 10.0
            && !target.space_tiles.is_empty()
        {
            space_glow::colors_at(target.space_tiles, target.space_colors, sp_spring.y)
        } else {
            target.colors
        };
        for ((a, c0), (b, c1)) in self
            .col_a
            .iter_mut()
            .zip(cols[0])
            .zip(self.col_b.iter_mut().zip(cols[1]))
        {
            moving |= a.step(c0, dt, 11.0, 0.90);
            moving |= b.step(c1, dt, 11.0, 0.90);
        }

        self.moving = moving;
        if !self.moving {
            self.last = None;
        }
        selection_changed || self.moving
    }

    fn since_select(&self) -> f32 {
        self.selected_at
            .map_or(99.0, |at| at.elapsed().as_secs_f32())
    }

    /// How often the glow wants frames, advancing the clock during hops and
    /// selection glints; at rest the last frame stays (matching web, Apple,
    /// and Windows), and a scroll, resize, focus or theme change draws again.
    fn pace(&mut self, animate: bool, _drift: bool) -> Pace {
        let visible = animate && (self.space_y.is_some() || self.row_y.is_some());
        if !visible {
            self.clock_at = None;
            return Pace::Still;
        }
        if self.moving || self.last.is_some() || self.since_select() < 1.2 {
            let now = Instant::now();
            if let Some(at) = self.clock_at {
                // At most a tenth of a second, so a stalled frame doesn't jump.
                self.clock = (self.clock + (now - at).as_secs_f32().min(0.1)) % 3600.0;
            }
            self.clock_at = Some(now);
            Pace::Fast
        } else {
            self.clock_at = None;
            Pace::Still
        }
    }

    /// The clock: frozen with animations off.
    fn time(&self, motion: bool) -> f32 {
        if motion { self.clock } else { 2.0 }
    }

    fn colors(&self) -> [Rgb; 2] {
        [
            [
                self.col_a[0].value,
                self.col_a[1].value,
                self.col_a[2].value,
            ],
            [
                self.col_b[0].value,
                self.col_b[1].value,
                self.col_b[2].value,
            ],
        ]
    }
}

/// Snapshot of navigation items passed from `App::sync_rail_glow`.
pub struct NavState {
    pub tiles: Vec<gtk::Button>,
    pub colors: Vec<[Rgb; 2]>,
    pub selected: Option<(usize, String)>,
    pub active_row: Option<(String, gtk::ListBoxRow)>,
    pub in_direct: bool,
    pub active_dm_colors: Option<[Rgb; 2]>,
    pub dm_rows: Vec<gtk::ListBoxRow>,
    pub dm_colors: Vec<[Rgb; 2]>,
}

#[derive(PartialEq, Eq)]
struct DrawnKey {
    scale: i32,
    rail_w: i32,
    rail_h: i32,
    sidebar_w: i32,
    sidebar_h: i32,
    floats: [u32; 40],
    tiles: Vec<u32>,
}

impl DrawnKey {
    fn from_frame(
        scale: i32,
        rail_w: i32,
        rail_h: i32,
        sidebar_w: i32,
        sidebar_h: i32,
        frame: &NavFrame<'_>,
    ) -> Self {
        Self {
            scale,
            rail_w,
            rail_h,
            sidebar_w,
            sidebar_h,
            floats: [
                frame.rail_width.to_bits(),
                frame.total_width.to_bits(),
                frame.stage_height.to_bits(),
                frame.header_height.to_bits(),
                frame.rail_top.to_bits(),
                frame.rail_bottom.to_bits(),
                frame.tile_half.to_bits(),
                frame.tile_radius.to_bits(),
                frame.space_x.to_bits(),
                frame.space_y.to_bits(),
                frame.space_upper.to_bits(),
                frame.space_lower.to_bits(),
                frame.space_round.to_bits(),
                frame.space_lean.to_bits(),
                frame.space_presence.to_bits(),
                frame.row_x.to_bits(),
                frame.row_y.to_bits(),
                frame.row_half_w.to_bits(),
                frame.row_half_h.to_bits(),
                frame.row_radius.to_bits(),
                frame.row_upper.to_bits(),
                frame.row_lower.to_bits(),
                frame.row_round.to_bits(),
                frame.row_lean.to_bits(),
                frame.row_presence.to_bits(),
                frame.since_select.to_bits(),
                frame.seed.to_bits(),
                frame.time.to_bits(),
                frame.colors[0][0].to_bits(),
                frame.colors[0][1].to_bits(),
                frame.colors[0][2].to_bits(),
                frame.colors[1][0].to_bits(),
                frame.colors[1][1].to_bits(),
                frame.colors[1][2].to_bits(),
                frame.sidebar[0].to_bits(),
                frame.sidebar[1].to_bits(),
                frame.sidebar[2].to_bits(),
                frame.pill_fill[0].to_bits(),
                frame.pill_fill[1].to_bits(),
                frame.pill_fill[2].to_bits(),
            ],
            tiles: frame.tiles.iter().map(|y| y.to_bits()).collect(),
        }
    }
}

#[derive(Default)]
struct State {
    tiles: Vec<gtk::Button>,
    colors: Vec<[Rgb; 2]>,
    selected: Option<usize>,
    selected_id: Option<String>,
    active_row: Option<gtk::ListBoxRow>,
    active_row_key: Option<String>,
    in_direct: bool,
    active_dm_colors: Option<[Rgb; 2]>,
    dm_rows: Vec<gtk::ListBoxRow>,
    dm_colors: Vec<[Rgb; 2]>,
    sidebar: Rgb,
    motion: Motion,
    tick: Option<gtk::TickCallbackId>,
    slow_timer: Option<glib::SourceId>,
    last_channels_scroll: f32,
    last_directs_scroll: f32,
    /// Frames still to render after a change, so the one after the layout
    /// it caused (new tiles, rows, zoom) is drawn too.
    settle: u8,
    /// Consecutive unready (`None`) frames, capped so a hidden/zero-sized
    /// target can never spin GTK's frame clock forever.
    empty_frames: u8,
    /// The desktop's power saver, followed once the glow watches its window.
    power: Option<gio::PowerProfileMonitor>,
    /// What the pictures show now, so a frame with the same inputs (a
    /// rebuilt sidebar, a still glow kicked again) isn't rasterised again.
    drawn: Option<DrawnKey>,
}

pub struct RailGlow {
    /// The rail over its glow layer; shows and hides in place of the rail.
    pub host: gtk::Overlay,
    /// The sidebar over its glow layer; shows and hides in place of the sidebar.
    pub sidebar_host: gtk::Overlay,
    rail: gtk::Box,
    sidebar: gtk::Box,
    space_row: gtk::Box,
    channels_scroll: gtk::ScrolledWindow,
    directs_scroll: gtk::ScrolledWindow,
    picture: gtk::Picture,
    sidebar_picture: gtk::Picture,
    /// Where the rail picture sits: its top and height in host points.
    band: Rc<Cell<(i32, i32)>>,
    /// Where the sidebar picture sits: its top and height in sidebar_host points.
    sidebar_band: Rc<Cell<(i32, i32)>>,
    state: RefCell<State>,
    /// The window's focus and the animation setting are followed once.
    watching: Cell<bool>,
}

impl RailGlow {
    pub fn new(
        rail: &gtk::Box,
        sidebar: &gtk::Box,
        space_row: &gtk::Box,
        channels_scroll: &gtk::ScrolledWindow,
        directs_scroll: &gtk::ScrolledWindow,
        sidebar_lists: &gtk::Paned,
    ) -> Rc<Self> {
        let host = gtk::Overlay::new();
        host.add_css_class("rail-host");
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_target(false);
        picture.set_visible(false);
        host.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
        host.add_overlay(&picture);
        host.add_overlay(rail);
        host.set_measure_overlay(rail, true);
        let band: Rc<Cell<(i32, i32)>> = Rc::default();
        let (placed, at) = (picture.downgrade(), band.clone());
        host.connect_get_child_position(move |host, child| {
            let picture = placed.upgrade()?;
            (child == picture.upcast_ref::<gtk::Widget>()).then(|| {
                let (top, height) = at.get();
                gdk::Rectangle::new(0, top, host.width(), height)
            })
        });

        let sidebar_host = gtk::Overlay::new();
        sidebar_host.add_css_class("sidebar-host");
        let sidebar_picture = gtk::Picture::new();
        sidebar_picture.set_can_shrink(true);
        sidebar_picture.set_content_fit(gtk::ContentFit::Fill);
        sidebar_picture.set_can_target(false);
        sidebar_picture.set_visible(false);
        sidebar_host.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
        sidebar_host.add_overlay(&sidebar_picture);
        sidebar_host.add_overlay(sidebar);
        sidebar_host.set_measure_overlay(sidebar, true);
        let sidebar_band: Rc<Cell<(i32, i32)>> = Rc::default();
        let (sb_placed, sb_at) = (sidebar_picture.downgrade(), sidebar_band.clone());
        sidebar_host.connect_get_child_position(move |host, child| {
            let picture = sb_placed.upgrade()?;
            (child == picture.upcast_ref::<gtk::Widget>()).then(|| {
                let (top, height) = sb_at.get();
                gdk::Rectangle::new(0, top, host.width(), height)
            })
        });

        let glow = Rc::new(Self {
            host,
            sidebar_host,
            rail: rail.clone(),
            sidebar: sidebar.clone(),
            space_row: space_row.clone(),
            channels_scroll: channels_scroll.clone(),
            directs_scroll: directs_scroll.clone(),
            picture,
            sidebar_picture,
            band,
            sidebar_band,
            state: RefCell::default(),
            watching: Cell::new(false),
        });

        let weak = Rc::downgrade(&glow);
        glow.host.connect_map(move |_| {
            if let Some(glow) = weak.upgrade() {
                glow.watch();
                glow.kick();
            }
        });

        // 1:1 scroll lock: shifting the row spring by `-delta` avoids lag when scrolling.
        let weak = Rc::downgrade(&glow);
        channels_scroll
            .vadjustment()
            .connect_value_changed(move |adj| {
                if let Some(glow) = weak.upgrade() {
                    let y = adj.value() as f32;
                    {
                        let mut state = glow.state.borrow_mut();
                        let delta = y - state.last_channels_scroll;
                        state.last_channels_scroll = y;
                        if !state.in_direct {
                            state.motion.shift_row(-delta);
                        }
                    }
                    glow.kick_with_settle(1);
                }
            });

        let weak = Rc::downgrade(&glow);
        directs_scroll
            .vadjustment()
            .connect_value_changed(move |adj| {
                if let Some(glow) = weak.upgrade() {
                    let y = adj.value() as f32;
                    {
                        let mut state = glow.state.borrow_mut();
                        let delta = y - state.last_directs_scroll;
                        state.last_directs_scroll = y;
                        if state.in_direct {
                            state.motion.shift_row(-delta);
                        }
                    }
                    glow.kick_with_settle(1);
                }
            });

        let weak = Rc::downgrade(&glow);
        sidebar_lists.connect_position_notify(move |_| {
            if let Some(glow) = weak.upgrade() {
                glow.kick_with_settle(1);
            }
        });

        glow
    }

    /// Updates the rail's space tiles and the sidebar's active channel/DM row.
    pub fn set_nav(self: &Rc<Self>, nav: NavState) {
        {
            let mut state = self.state.borrow_mut();
            let space_id = nav.selected.as_ref().map(|(_, id)| id.as_str());
            let selected = nav.selected.as_ref().map(|(index, _)| *index);
            let row_key = nav.active_row.as_ref().map(|(k, _)| k.as_str());
            let row_widget = nav.active_row.as_ref().map(|(_, w)| w);
            if state.tiles == nav.tiles
                && state.colors == nav.colors
                && state.selected == selected
                && state.selected_id.as_deref() == space_id
                && state.active_row.as_ref() == row_widget
                && state.active_row_key.as_deref() == row_key
                && state.in_direct == nav.in_direct
                && state.active_dm_colors == nav.active_dm_colors
                && state.dm_rows == nav.dm_rows
                && state.dm_colors == nav.dm_colors
            {
                return;
            }
            // A rearranged rail moves the same space's tile: its plate glides
            // there without the new selection's glint.
            if state.selected_id.as_deref() == space_id && state.motion.space.is_some() {
                state.motion.space = selected;
            }
            state.selected_id = nav.selected.map(|(_, id)| id);
            state.tiles = nav.tiles;
            state.colors = nav.colors;
            state.selected = selected;
            state.active_row_key = nav.active_row.as_ref().map(|(k, _)| k.clone());
            state.active_row = nav.active_row.map(|(_, w)| w);
            state.in_direct = nav.in_direct;
            state.active_dm_colors = nav.active_dm_colors;
            state.dm_rows = nav.dm_rows;
            state.dm_colors = nav.dm_colors;
            state.last_channels_scroll = self.channels_scroll.vadjustment().value() as f32;
            state.last_directs_scroll = self.directs_scroll.vadjustment().value() as f32;
        }
        self.kick();
    }

    /// The theme's sidebar colour, which fills the plate.
    pub fn set_sidebar(self: &Rc<Self>, sidebar: Rgb) {
        if std::mem::replace(&mut self.state.borrow_mut().sidebar, sidebar) != sidebar {
            self.kick();
        }
    }

    /// Renders on the next frames, and keeps going as long as it moves.
    pub fn kick(self: &Rc<Self>) {
        self.kick_with_settle(2);
    }

    /// Releases glow slice textures when minimized/backgrounded.
    pub fn release_hidden(&self) {
        self.picture.set_paintable(None::<&gdk::Paintable>);
        self.picture.set_visible(false);
        self.sidebar_picture.set_paintable(None::<&gdk::Paintable>);
        self.sidebar_picture.set_visible(false);
        let mut state = self.state.borrow_mut();
        state.drawn = None;
        if let Some(timer) = state.slow_timer.take() {
            timer.remove();
        }
    }

    fn kick_with_settle(self: &Rc<Self>, settle: u8) {
        let mut state = self.state.borrow_mut();
        state.settle = state.settle.max(settle);
        state.empty_frames = 0;
        if let Some(timer) = state.slow_timer.take() {
            timer.remove();
        }
        if state.tick.is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        state.tick = Some(self.host.add_tick_callback(move |_, _| {
            let Some(glow) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            match glow.frame() {
                None => {
                    let mut state = glow.state.borrow_mut();
                    state.empty_frames = state.empty_frames.saturating_add(1);
                    if state.empty_frames >= 4 || !glow.host.is_mapped() {
                        state.tick = None;
                        return glib::ControlFlow::Break;
                    }
                    glib::ControlFlow::Continue
                }
                Some(pace) => {
                    let mut state = glow.state.borrow_mut();
                    state.empty_frames = 0;
                    state.settle = state.settle.saturating_sub(1);
                    if pace == Pace::Fast || (state.settle > 0 && glow.host.is_mapped()) {
                        return glib::ControlFlow::Continue;
                    }
                    state.tick = None;
                    if pace == Pace::Slow && glow.host.is_mapped() && state.slow_timer.is_none() {
                        let slow_weak = Rc::downgrade(&glow);
                        state.slow_timer = Some(glib::timeout_add_local_once(
                            Duration::from_millis(66),
                            move || {
                                if let Some(glow) = slow_weak.upgrade() {
                                    glow.state.borrow_mut().slow_timer = None;
                                    glow.kick_with_settle(0);
                                }
                            },
                        ));
                    }
                    glib::ControlFlow::Break
                }
            }
        }));
    }

    /// Follows the window's focus and the animation setting.
    fn watch(self: &Rc<Self>) {
        if self.watching.get() {
            return;
        }
        let Some(window) = self.host.root().and_downcast::<gtk::Window>() else {
            return;
        };
        self.watching.set(true);
        let weak = Rc::downgrade(self);
        window.connect_is_active_notify(move |_| {
            if let Some(glow) = weak.upgrade() {
                glow.kick();
            }
        });
        if let Some(settings) = gtk::Settings::default() {
            let weak = Rc::downgrade(self);
            settings.connect_gtk_enable_animations_notify(move |_| {
                if let Some(glow) = weak.upgrade() {
                    glow.kick();
                }
            });
        }
        let power = gio::PowerProfileMonitor::get_default();
        let weak = Rc::downgrade(self);
        power.connect_power_saver_enabled_notify(move |_| {
            if let Some(glow) = weak.upgrade() {
                glow.kick();
            }
        });
        self.state.borrow_mut().power = Some(power);
    }

    fn hide_all(&self) {
        self.picture.set_visible(false);
        self.picture.set_paintable(None::<&gdk::Paintable>);
        self.sidebar_picture.set_visible(false);
        self.sidebar_picture.set_paintable(None::<&gdk::Paintable>);
        self.sidebar.remove_css_class("nav-glow-active");
    }

    /// Steps and renders one frame; its pace, or `None` to try again next
    /// frame while widgets are still being laid out.
    fn frame(&self) -> Option<Pace> {
        if !self.host.is_mapped() {
            return Some(Pace::Still);
        }
        let motion = crate::images::motion();
        let animate =
            motion && !crate::animate::window_inactive_or_minimized(self.host.upcast_ref());
        let mut state = self.state.borrow_mut();

        let (rail_w, rail_h) = (self.rail.width(), self.rail.height());
        let (sidebar_w, sidebar_h) = (self.sidebar_host.width(), self.sidebar_host.height());
        let has_selection = state.selected.is_some() || state.active_row.is_some();
        if has_selection && (rail_w <= 0 || rail_h <= 0) {
            return None;
        }
        let rail_wf = rail_w.max(0) as f32;
        let sidebar_wf = sidebar_w.max(0) as f32;
        let stage_h = rail_h.max(sidebar_h).max(1) as f32;
        let header_h = self
            .space_row
            .compute_bounds(&self.sidebar_host)
            .map_or(46.0, |b| (b.y() + b.height()).max(0.0));

        // Space tile centres in rail host coordinates.
        let mut tiles = Vec::with_capacity(state.tiles.len());
        let mut tile_half = 20.0;
        for tile in &state.tiles {
            let Some(bounds) = tile.compute_bounds(&self.host) else {
                if state.selected.is_some() {
                    return None;
                }
                break;
            };
            if bounds.height() <= 0.0 {
                if state.selected.is_some() {
                    return None;
                }
                break;
            }
            tiles.push(bounds.y() + bounds.height() / 2.0);
            tile_half = bounds.height() / 2.0;
        }

        let space_target = if state.in_direct {
            None
        } else {
            state.selected.and_then(|i| Some((i, *tiles.get(i)?)))
        };

        // Active channel or DM row bounds in unified stage coordinates (x >= rail_w).
        let mut pane_vis = 1.0f32;
        let row_rect = if let (Some(row), Some(_)) = (&state.active_row, &state.active_row_key)
            && self.sidebar_host.is_mapped()
            && sidebar_w > 0
        {
            if let Some(bounds) = row.compute_bounds(&self.sidebar_host)
                && bounds.width() > 0.0
                && bounds.height() > 0.0
            {
                let scroller = if state.in_direct {
                    &self.directs_scroll
                } else {
                    &self.channels_scroll
                };
                if let Some(sc_bounds) = scroller.compute_bounds(&self.sidebar_host) {
                    let top_over = if state.in_direct {
                        (sc_bounds.y() - bounds.y()).max(0.0)
                    } else {
                        0.0
                    };
                    let bot_over = ((bounds.y() + bounds.height())
                        - (sc_bounds.y() + sc_bounds.height()))
                    .max(0.0);
                    let over = top_over.max(bot_over);
                    if over > 0.0 {
                        let span = (bounds.height() + 10.0).max(16.0);
                        let t = (over / span).clamp(0.0, 1.0);
                        pane_vis = 1.0 - t * t * (3.0 - 2.0 * t);
                    }
                }
                Some((
                    rail_wf + bounds.x(),
                    bounds.y(),
                    bounds.width(),
                    bounds.height(),
                ))
            } else if row.is_mapped() {
                // Newly built row has not been allocated yet: wait briefly.
                return None;
            } else {
                None
            }
        } else {
            None
        };

        // DM row centres & colours for passing-avatar blending while gliding between DMs.
        let mut dm_rows = Vec::new();
        let mut dm_colors = Vec::new();
        if state.in_direct && self.sidebar_host.is_mapped() {
            for (row, &col) in state.dm_rows.iter().zip(state.dm_colors.iter()) {
                if let Some(b) = row.compute_bounds(&self.sidebar_host)
                    && b.height() > 0.0
                {
                    dm_rows.push(b.y() + b.height() * 0.5);
                    dm_colors.push(col);
                }
            }
        }

        let target_colors = if state.in_direct {
            state.active_dm_colors.unwrap_or(space_glow::DEFAULT_COLORS)
        } else if let Some(idx) = state.selected {
            state
                .colors
                .get(idx)
                .copied()
                .unwrap_or(space_glow::DEFAULT_COLORS)
        } else {
            space_glow::DEFAULT_COLORS
        };

        let state = &mut *state;
        let row_target = state.active_row_key.as_deref().zip(row_rect);

        let now = self
            .host
            .frame_clock()
            .map_or_else(glib::monotonic_time, |clock| clock.frame_time());
        let nav_target = NavTarget {
            space: space_target,
            row: row_target,
            in_direct: state.in_direct,
            colors: target_colors,
            space_tiles: &tiles,
            space_colors: &state.colors,
            dm_rows: &dm_rows,
            dm_colors: &dm_colors,
        };
        state.motion.follow(&nav_target, rail_wf, animate, now);
        // The ambient drift rests in power saver, like reduced motion.
        let drift = !state
            .power
            .as_ref()
            .is_some_and(|power| power.is_power_saver_enabled());
        let pace = state.motion.pace(animate, drift);

        let (Some(sp), Some(row)) = (state.motion.space_y, state.motion.row_y) else {
            state.drawn = None;
            self.hide_all();
            return Some(pace);
        };
        let sp_pres = state.motion.space_pres.value;
        let row_pres = state.motion.row_pres.value * pane_vis;
        if sp_pres <= 0.005 && row_pres <= 0.005 {
            state.drawn = None;
            self.hide_all();
            return Some(pace);
        }

        let sb = state.sidebar;
        let lum = 0.299 * sb[0] + 0.587 * sb[1] + 0.114 * sb[2];
        let pill_fill = if lum > 0.55 {
            [1.0, 1.0, 1.0]
        } else {
            [
                (sb[0] + 0.032).min(1.0),
                (sb[1] + 0.035).min(1.0),
                (sb[2] + 0.050).min(1.0),
            ]
        };

        let rail_bottom = self
            .rail
            .last_child()
            .filter(|footer| footer.is_visible() && footer.height() > 0)
            .and_then(|footer| footer.compute_bounds(&self.host))
            .map_or(stage_h, |b| b.y().clamp(0.0, stage_h));

        let frame = NavFrame {
            rail_width: rail_wf,
            total_width: rail_wf + sidebar_wf,
            stage_height: stage_h,
            header_height: header_h,
            rail_top: 0.0,
            rail_bottom,
            tile_half,
            tile_radius: tile_half * 13.0 / 20.0,
            tiles: &tiles,
            space_x: state.motion.space_x.value,
            space_y: sp.y,
            space_upper: sp.upper,
            space_lower: sp.lower,
            space_round: sp.round,
            space_lean: sp.lean,
            space_presence: sp_pres,
            row_x: state.motion.row_x.value,
            row_y: row.y,
            row_half_w: state.motion.row_hw.value,
            row_half_h: state.motion.row_hh.value,
            row_radius: 10.0,
            row_upper: row.upper,
            row_lower: row.lower,
            row_round: row.round,
            row_lean: row.lean,
            row_presence: row_pres,
            // Nothing it drives shows after the glint, so a resting glow's
            // frames stay equal (`drawn`).
            since_select: state.motion.since_select().min(space_glow::GLINT_DONE),
            seed: state.motion.seed,
            time: state.motion.time(motion),
            colors: state.motion.colors(),
            sidebar: sb,
            pill_fill,
        };

        let scale = self.host.scale_factor().max(1);
        let scale_f = scale as f32;
        let drawn = DrawnKey::from_frame(scale, rail_w, rail_h, sidebar_w, sidebar_h, &frame);
        if state.drawn.as_ref() == Some(&drawn) {
            return Some(pace);
        }
        state.drawn = Some(drawn);

        // 1) Rail slice (`0..rail_w`).
        if let Some((b_top, b_bot)) = space_glow::nav_band(&frame, 0.0, rail_wf) {
            let top = (b_top.floor() as i32).max(0);
            let bottom = (b_bot.ceil() as i32).min(rail_h);
            if bottom > top {
                let px_w = (rail_w * scale) as usize;
                let rows = ((bottom - top) * scale) as usize;
                let mut pixels = Vec::new();
                space_glow::render_nav_slice_into(
                    &frame,
                    scale_f,
                    0,
                    px_w,
                    (top * scale) as usize,
                    rows,
                    true,
                    &mut pixels,
                );
                let texture = gdk::MemoryTexture::new(
                    px_w as i32,
                    rows as i32,
                    gdk::MemoryFormat::B8g8r8a8Premultiplied,
                    &glib::Bytes::from_owned(pixels),
                    px_w * 4,
                );
                self.picture.set_paintable(Some(&texture));
                if self.band.replace((top, bottom - top)) != (top, bottom - top) {
                    self.host.queue_allocate();
                }
                self.picture.set_visible(true);
            } else {
                self.picture.set_visible(false);
            }
        } else {
            self.picture.set_visible(false);
        }

        // 2) Sidebar slice (`rail_w..rail_w + sidebar_w`).
        let mut sidebar_drawn = false;
        if sidebar_w > 0
            && sidebar_h > 0
            && let Some((b_top, b_bot)) =
                space_glow::nav_band(&frame, rail_wf, rail_wf + sidebar_wf)
        {
            let top = (b_top.floor() as i32).max(0);
            let bottom = (b_bot.ceil() as i32).min(sidebar_h);
            if bottom > top {
                let x_start = (rail_w * scale) as usize;
                let px_w = (sidebar_w * scale) as usize;
                let rows = ((bottom - top) * scale) as usize;
                let mut pixels = Vec::new();
                space_glow::render_nav_slice_into(
                    &frame,
                    scale_f,
                    x_start,
                    px_w,
                    (top * scale) as usize,
                    rows,
                    true,
                    &mut pixels,
                );
                let texture = gdk::MemoryTexture::new(
                    px_w as i32,
                    rows as i32,
                    gdk::MemoryFormat::B8g8r8a8Premultiplied,
                    &glib::Bytes::from_owned(pixels),
                    px_w * 4,
                );
                self.sidebar_picture.set_paintable(Some(&texture));
                if self.sidebar_band.replace((top, bottom - top)) != (top, bottom - top) {
                    self.sidebar_host.queue_allocate();
                }
                self.sidebar_picture.set_visible(true);
                sidebar_drawn = true;
            }
        }
        if !sidebar_drawn {
            self.sidebar_picture.set_visible(false);
        }
        if sidebar_drawn && row_pres > 0.05 {
            self.sidebar.add_css_class("nav-glow-active");
        } else {
            self.sidebar.remove_css_class("nav-glow-active");
        }

        Some(pace)
    }
}

/// `#rrggbb` as 0..1 RGB, the default sidebar for anything else.
pub fn rgb(hex: &str) -> Rgb {
    let c = caper_client::themes::parse_hex(hex).unwrap_or(0x0D0E11);
    [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target<'a>(
        space: Option<(usize, f32)>,
        row: Option<(&'a str, RowRect)>,
        in_direct: bool,
    ) -> NavTarget<'a> {
        NavTarget {
            space,
            row,
            in_direct,
            colors: space_glow::DEFAULT_COLORS,
            space_tiles: &[26.0, 74.0, 122.0],
            space_colors: &[
                space_glow::DEFAULT_COLORS,
                space_glow::DEFAULT_COLORS,
                space_glow::DEFAULT_COLORS,
            ],
            dm_rows: &[],
            dm_colors: &[],
        }
    }

    #[test]
    fn first_selection_appears_in_place_and_transitions_animate() {
        let mut m = Motion::default();
        let t0 = target(
            Some((0, 26.0)),
            Some(("ch:1", (74.0, 80.0, 196.0, 32.0))),
            false,
        );
        assert!(m.follow(&t0, 64.0, true, 0));
        assert_eq!(m.pace(true, true), Pace::Still);
        assert_eq!(m.pace(true, false), Pace::Still, "no drift in power saver");
        assert_eq!(m.space_pres.value, 1.0);
        assert_eq!(m.row_pres.value, 1.0);

        // Switching spaces starts moving without retracting the channel pill.
        let t1 = target(
            Some((2, 122.0)),
            Some(("ch:9", (74.0, 140.0, 196.0, 32.0))),
            false,
        );
        assert!(m.follow(&t1, 64.0, true, 16_000));
        assert_eq!(m.pace(true, true), Pace::Fast);
        assert_eq!(m.row_pres.value, 1.0);

        // Switching to a DM drains the rail lobe while keeping the row pill active.
        let t_dm = target(None, Some(("dm:alice", (74.0, 340.0, 196.0, 34.0))), true);
        assert!(m.follow(&t_dm, 64.0, true, 32_000));
        assert_eq!(m.pace(true, true), Pace::Fast);

        // Animations off: jumps cleanly and stays still.
        let t2 = target(
            Some((1, 74.0)),
            Some(("ch:2", (74.0, 100.0, 196.0, 32.0))),
            false,
        );
        assert!(m.follow(&t2, 64.0, false, 48_000));
        assert_eq!(m.space_y, Some(Spring::at(74.0)));
        assert_eq!(m.row_y, Some(Spring::at(116.0)));
        assert_eq!(m.pace(false, true), Pace::Still);

        // Scroll shift translates row spring 1:1 without velocity.
        m.shift_row(-20.0);
        assert_eq!(m.row_y, Some(Spring::at(96.0)));

        // Clearing everything hides it.
        let empty = target(None, None, false);
        assert!(m.follow(&empty, 64.0, true, 64_000));
        assert_eq!(m.pace(true, true), Pace::Still);
    }

    #[test]
    fn a_row_appearing_blooms_to_full_size_at_120_hz() {
        let mut m = Motion::default();
        // Opening: the space is selected before its channel row is measured.
        assert!(m.follow(&target(Some((0, 26.0)), None, false), 64.0, true, 0));
        assert_eq!(m.row_pres.value, 0.0);

        let rect = (74.0, 80.0, 196.0, 32.0);
        let with_row = target(Some((0, 26.0)), Some(("ch:1", rect)), false);
        for frame in 1..=240 {
            m.follow(&with_row, 64.0, true, frame * 8_333);
        }
        assert_eq!(m.row_pres.value, 1.0);
        assert_eq!(m.row_x.value, 74.0 + 98.0);
        assert_eq!(m.row_hw.value, 98.0);
    }

    #[test]
    fn switching_spaces_keeps_channel_pill_and_never_drops_toward_space_tile() {
        let mut m = Motion::default();
        let t0 = target(
            Some((0, 26.0)),
            Some(("ch:1", (74.0, 80.0, 196.0, 32.0))),
            false,
        );
        assert!(m.follow(&t0, 64.0, true, 0));
        assert_eq!(m.row_pres.value, 1.0);

        // Switching to a space near the bottom keeps the channel pill present without retracting.
        let t1 = target(
            Some((2, 480.0)),
            Some(("ch:1", (74.0, 80.0, 196.0, 32.0))),
            false,
        );
        assert!(m.follow(&t1, 64.0, true, 16_000));
        assert_eq!(m.row_pres.value, 1.0);
        assert_eq!(m.row_y.unwrap().y, 96.0);

        // Even if no row is active, the pill holds its vertical position instead of flying
        // down toward the space tile at y = 480.
        let no_row = target(Some((2, 480.0)), None, false);
        assert!(m.follow(&no_row, 64.0, true, 32_000));
        assert_eq!(m.row_y.unwrap().y, 96.0);
    }
}
