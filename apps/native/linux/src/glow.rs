//! The selected space's liquid glow behind the rail's tiles
//! (`caper_client::space_glow`, as web's `SpaceGlow.tsx`): a plate in the
//! sidebar's colour around the selected tile, melting into the sidebar and
//! rimmed in the icon's colours. Switching spaces moves it on the shared
//! spring and glints faintly along the rim on arrival.
//!
//! The rail sits in an overlay above one picture, placed on the band of the
//! rail around the plate and rendered on the CPU as a premultiplied texture.
//! The picture never measures, so it can't hold the rail open. A second
//! picture, over the sidebar beside the rail (see [`RailGlow::spill_into`]),
//! carries the rail edge's line a little past it as a soft halo.
//! Frames come every display frame while the plate moves or the rim glints,
//! then about 15 a second for the slow drift, and stop while the window is in
//! the background. With animations off the plate jumps, its clock stands
//! still and it renders once per change.

use caper_client::space_glow::{self, Rgb, Spring};
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// About 15 fps between the faster frames.
const DRIFT: Duration = Duration::from_millis(66);

/// How often the glow wants frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pace {
    Still,
    Fast,
    Slow,
}

/// The plate's motion and clocks, independent of GTK.
struct Motion {
    spring: Option<Spring>,
    space: Option<usize>,
    /// When the selection last moved, for the rim's glint.
    selected_at: Option<Instant>,
    /// The arrival glint's seed, drawn at each selection change.
    seed: f32,
    /// The previous step's frame time while the plate moves, in µs.
    last: Option<i64>,
    epoch: Instant,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            spring: None,
            space: None,
            selected_at: None,
            seed: 0.0,
            last: None,
            epoch: Instant::now(),
        }
    }
}

impl Motion {
    /// Follows the selected space `target` (its index and tile centre y,
    /// `None` outside a space). `animate` false jumps the plate. `now` is
    /// the frame's time in µs, from GTK's frame clock: stepping by when frames
    /// show rather than when this runs keeps the motion even. True when it
    /// needs rendering.
    fn follow(&mut self, target: Option<(usize, f32)>, animate: bool, now: i64) -> bool {
        let Some((space, y)) = target else {
            self.space = None;
            self.selected_at = None;
            self.last = None;
            return self.spring.take().is_some();
        };
        let changed = self.space != Some(space);
        if changed {
            // The first selection appears in place; later ones travel and glint.
            self.selected_at = (self.space.is_some() && animate).then(Instant::now);
            // Random enough: the clock's nanoseconds at the click.
            self.seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.subsec_nanos() as f32 / 1e9);
            self.space = Some(space);
        }
        let spring = self.spring.get_or_insert(Spring::at(y));
        if !animate {
            let moved = *spring != Spring::at(y);
            *spring = Spring::at(y);
            self.last = None;
            return changed || moved;
        }
        if *spring == Spring::at(y) {
            self.last = None;
            return changed;
        }
        let dt = self.last.map_or(1.0 / 120.0, |last| {
            ((now - last).max(0) as f32 / 1e6).max(if changed { 1.0 / 120.0 } else { 0.0 })
        });
        self.last = Some(now);
        if !spring.step(y, dt) {
            self.last = None;
        }
        true
    }

    fn since_select(&self) -> f32 {
        self.selected_at
            .map_or(99.0, |at| at.elapsed().as_secs_f32())
    }

    fn pace(&self, animate: bool) -> Pace {
        match self.spring {
            None => Pace::Still,
            Some(_) if !animate => Pace::Still,
            Some(s) if s.velocity != 0.0 || self.last.is_some() || self.since_select() < 1.2 => {
                Pace::Fast
            }
            Some(_) => Pace::Slow,
        }
    }

    /// The clock: frozen with animations off, wrapped to keep precision.
    fn time(&self, motion: bool) -> f32 {
        if motion {
            self.epoch.elapsed().as_secs_f32() % 3600.0
        } else {
            2.0
        }
    }
}

#[derive(Default)]
struct State {
    /// The space tiles top to bottom, their glow colours, and the selected one.
    tiles: Vec<gtk::Button>,
    colors: Vec<[Rgb; 2]>,
    selected: Option<usize>,
    selected_id: Option<String>,
    sidebar: Rgb,
    motion: Motion,
    tick: Option<gtk::TickCallbackId>,
    timer: Option<glib::SourceId>,
    /// Frames still to render after a change, so the one after the layout
    /// it caused (new tiles, zoom) is drawn too.
    settle: u8,
}

pub struct RailGlow {
    /// The rail over its glow layer; shows and hides in place of the rail.
    pub host: gtk::Overlay,
    rail: gtk::Box,
    picture: gtk::Picture,
    /// The spill over the sidebar, and the overlay it sits in.
    spill: gtk::Picture,
    layer: glib::WeakRef<gtk::Overlay>,
    /// Where the picture sits: its top and height in the rail's points.
    band: Rc<Cell<(i32, i32)>>,
    state: RefCell<State>,
    /// The window's focus and the animation setting are followed once.
    watching: Cell<bool>,
}

impl RailGlow {
    pub fn new(rail: &gtk::Box) -> Rc<Self> {
        let host = gtk::Overlay::new();
        host.add_css_class("rail-host");
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_target(false);
        picture.set_visible(false);
        // An empty ground; the picture, then the rail over it, which alone
        // gives the host its size.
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
        let spill = gtk::Picture::new();
        spill.set_can_shrink(true);
        spill.set_content_fit(gtk::ContentFit::Fill);
        spill.set_can_target(false);
        spill.set_visible(false);
        let hidden = spill.downgrade();
        host.connect_unmap(move |_| {
            if let Some(spill) = hidden.upgrade() {
                spill.set_visible(false);
            }
        });
        let glow = Rc::new(Self {
            host,
            rail: rail.clone(),
            picture,
            spill,
            layer: glib::WeakRef::new(),
            band,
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
        glow
    }

    /// Shows the spill in `layer`, an overlay over both the rail and the
    /// sidebar, so the sidebar beside the rail doesn't paint over it.
    pub fn spill_into(&self, layer: &gtk::Overlay) {
        layer.add_overlay(&self.spill);
        self.layer.set(Some(layer));
        let (spill, host, at) = (
            self.spill.downgrade(),
            self.host.downgrade(),
            self.band.clone(),
        );
        layer.connect_get_child_position(move |layer, child| {
            let (spill, host) = (spill.upgrade()?, host.upgrade()?);
            if child != spill.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let bounds = host.compute_bounds(layer)?;
            let (top, height) = at.get();
            Some(gdk::Rectangle::new(
                (bounds.x() + bounds.width()) as i32,
                bounds.y() as i32 + top,
                space_glow::SPILL as i32,
                height,
            ))
        });
    }

    /// The rail's space tiles, their glow colours and the selected tile
    /// (its index and space ID).
    pub fn set(
        self: &Rc<Self>,
        tiles: Vec<gtk::Button>,
        colors: Vec<[Rgb; 2]>,
        selected: Option<(usize, &str)>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let space = selected.map(|(_, id)| id);
            let selected = selected.map(|(index, _)| index);
            if state.tiles == tiles
                && state.colors == colors
                && state.selected == selected
                && state.selected_id.as_deref() == space
            {
                return;
            }
            // A rearranged rail moves the same space's tile: its plate
            // glides there without the new selection's glint.
            if state.selected_id.as_deref() == space && state.motion.space.is_some() {
                state.motion.space = selected;
            }
            state.selected_id = space.map(str::to_owned);
            state.tiles = tiles;
            state.colors = colors;
            state.selected = selected;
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

    fn kick_with_settle(self: &Rc<Self>, settle: u8) {
        let mut state = self.state.borrow_mut();
        state.settle = state.settle.max(settle);
        if let Some(timer) = state.timer.take() {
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
                None => glib::ControlFlow::Continue,
                Some(pace) => {
                    let mut state = glow.state.borrow_mut();
                    state.settle = state.settle.saturating_sub(1);
                    if pace == Pace::Fast || (state.settle > 0 && glow.host.is_mapped()) {
                        return glib::ControlFlow::Continue;
                    }
                    state.tick = None;
                    if pace == Pace::Slow {
                        let weak = Rc::downgrade(&glow);
                        state.timer = Some(glib::timeout_add_local_once(DRIFT, move || {
                            if let Some(glow) = weak.upgrade() {
                                glow.state.borrow_mut().timer = None;
                                glow.kick_with_settle(1);
                            }
                        }));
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
    }

    /// Steps and renders one frame; its pace, or `None` to try again next
    /// frame while the rail is still being laid out.
    fn frame(&self) -> Option<Pace> {
        if !self.host.is_mapped() {
            return Some(Pace::Still);
        }
        let motion = crate::images::motion();
        let animate = motion
            && self
                .host
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|window| window.is_active());
        let mut state = self.state.borrow_mut();
        // Tile centres in the rail's coordinates, as last laid out.
        let mut tiles = Vec::with_capacity(state.tiles.len());
        let mut tile_half = 20.0;
        let shown = if state.selected.is_some() {
            &state.tiles[..]
        } else {
            &[]
        };
        for tile in shown {
            let bounds = tile.compute_bounds(&self.host)?;
            if bounds.height() <= 0.0 {
                return None;
            }
            tiles.push(bounds.y() + bounds.height() / 2.0);
            tile_half = bounds.height() / 2.0;
        }
        let target = state.selected.and_then(|i| Some((i, *tiles.get(i)?)));
        let (width, height) = (self.rail.width(), self.rail.height());
        if target.is_some() && (width <= 0 || height <= 0) {
            return None;
        }
        let now = self
            .host
            .frame_clock()
            .map_or_else(glib::monotonic_time, |clock| clock.frame_time());
        state.motion.follow(target, animate, now);
        let pace = state.motion.pace(animate);
        let Some(spring) = state.motion.spring else {
            self.picture.set_visible(false);
            self.picture.set_paintable(None::<&gdk::Paintable>);
            self.spill.set_visible(false);
            self.spill.set_paintable(None::<&gdk::Paintable>);
            return Some(pace);
        };
        let frame = space_glow::Frame {
            rail_width: width as f32,
            tile_half,
            // The tiles' 12 px corners, zoomed with them.
            tile_radius: tile_half * 13.0 / 20.0,
            tiles: &tiles,
            y: spring.y,
            velocity: spring.velocity,
            upper: spring.upper,
            lower: spring.lower,
            round: spring.round,
            lean: spring.lean,
            since_select: state.motion.since_select(),
            seed: state.motion.seed,
            time: state.motion.time(motion),
            colors: space_glow::colors_at(&tiles, &state.colors, spring.y),
            sidebar: state.sidebar,
        };
        // Only the band the glow reaches, in whole points.
        let (band_top, band_bottom) = space_glow::band(&frame);
        let top = (band_top.floor() as i32).max(0);
        let bottom = (band_bottom.ceil() as i32).min(height);
        if bottom <= top {
            self.picture.set_visible(false);
            self.spill.set_visible(false);
            return Some(pace);
        }
        let scale = self.host.scale_factor().max(1);
        let rows = ((bottom - top) * scale) as usize;
        let pixels = space_glow::render(&frame, scale as f32, (top * scale) as usize, rows);
        let stride = (width * scale) as usize * 4;
        let texture = gdk::MemoryTexture::new(
            width * scale,
            rows as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from_owned(pixels),
            stride,
        );
        self.picture.set_paintable(Some(&texture));
        let layer = self.layer.upgrade();
        if self.band.replace((top, bottom - top)) != (top, bottom - top) {
            self.host.queue_allocate();
            if let Some(layer) = &layer {
                layer.queue_allocate();
            }
        }
        self.picture.set_visible(true);
        if layer.is_some() {
            let spill_width = (space_glow::SPILL * scale as f32).ceil() as i32;
            let pixels =
                space_glow::render_spill(&frame, scale as f32, (top * scale) as usize, rows);
            let texture = gdk::MemoryTexture::new(
                spill_width,
                rows as i32,
                gdk::MemoryFormat::R8g8b8a8Premultiplied,
                &glib::Bytes::from_owned(pixels),
                spill_width as usize * 4,
            );
            self.spill.set_paintable(Some(&texture));
            self.spill.set_visible(true);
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

    #[test]
    fn the_first_selection_appears_in_place_and_later_ones_travel() {
        let mut m = Motion::default();
        assert!(m.follow(Some((0, 32.0)), true, 0));
        assert_eq!(m.pace(true), Pace::Slow);
        assert!(m.follow(Some((2, 126.0)), true, 16_000));
        assert_eq!(m.pace(true), Pace::Fast);
        // Animations off: it jumps and stays still.
        assert!(m.follow(Some((1, 79.0)), false, 32_000));
        assert_eq!(m.spring, Some(Spring::at(79.0)));
        assert_eq!(m.pace(false), Pace::Still);
        // Leaving for a DM removes it.
        assert!(m.follow(None, true, 48_000));
        assert_eq!(m.pace(true), Pace::Still);
    }
}
