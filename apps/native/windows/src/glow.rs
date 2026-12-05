//! The selected space's liquid glow behind the rail's tiles
//! (`caper_client::space_glow`, as web's `SpaceGlow.tsx`): a plate in the
//! sidebar's colour around the selected tile, melting into the sidebar and
//! rimmed in the icon's colours. Switching spaces moves it on the shared
//! spring and glints faintly along the rim on arrival.
//!
//! Pacing: every display frame while the plate moves or the rim glints,
//! then about 15 fps for the slow drift, nothing while Caper is in the
//! background or minimized. With Windows' animations off the plate jumps,
//! its clock stands still and it draws only when the rail changes.
pub use caper_client::space_glow::SPILL;
use caper_client::space_glow::{self, Rgb, Spring};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

/// The slow drift's frame timer.
pub const TIMER_GLOW: usize = 57;
/// About 15 fps between the faster frames.
pub const DRIFT_MS: u32 = 66;

/// How often the glow wants frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    Still,
    Fast,
    Slow,
}

pub struct Glow {
    spring: Option<Spring>,
    space: Option<usize>,
    /// When the selection last moved, for the rim's glint.
    selected_at: Option<Instant>,
    /// The arrival glint's seed, drawn at each selection change.
    seed: f32,
    /// The previous step while the plate moves.
    last: Option<Instant>,
    epoch: Instant,
}

impl Default for Glow {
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

/// One frame's owned inputs, taken before the rail draws.
pub struct Paint {
    pub tiles: Vec<f32>,
    pub y: f32,
    pub velocity: f32,
    pub upper: f32,
    pub lower: f32,
    pub round: f32,
    pub lean: f32,
    pub since_select: f32,
    pub seed: f32,
    pub time: f32,
    pub colors: [Rgb; 2],
    pub sidebar: Rgb,
}

impl Glow {
    /// Follows the selected space `target` (its index and tile centre y,
    /// `None` outside a space). `animate` is false with animations off or
    /// Caper in the background: the plate then jumps. True when the rail
    /// needs drawing for it.
    pub fn follow(&mut self, target: Option<(usize, f32)>, animate: bool) -> bool {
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
        let now = Instant::now();
        let dt = self
            .last
            .map_or(1.0 / 120.0, |last| (now - last).as_secs_f32());
        self.last = Some(now);
        if !spring.step(y, dt) {
            self.last = None;
        }
        true
    }

    /// The selected space's tile is now at index `space` (the rail was
    /// reordered): the plate travels to it without a new selection's glint.
    pub fn reindex(&mut self, space: Option<usize>) {
        if self.space.is_some() && space.is_some() {
            self.space = space;
        }
    }

    fn since_select(&self) -> f32 {
        self.selected_at
            .map_or(99.0, |at| at.elapsed().as_secs_f32())
    }

    pub fn pace(&self, animate: bool) -> Pace {
        match self.spring {
            None => Pace::Still,
            Some(_) if !animate => Pace::Still,
            Some(s) if s.velocity != 0.0 || self.last.is_some() || self.since_select() < 1.2 => {
                Pace::Fast
            }
            Some(_) => Pace::Slow,
        }
    }

    /// The frame to draw, if a space is selected. `motion` false freezes the
    /// clock.
    pub fn paint(
        &self,
        tiles: Vec<f32>,
        colors: &[[Rgb; 2]],
        sidebar: Rgb,
        motion: bool,
    ) -> Option<Paint> {
        let spring = self.spring?;
        Some(Paint {
            colors: space_glow::colors_at(&tiles, colors, spring.y),
            tiles,
            y: spring.y,
            velocity: spring.velocity,
            upper: spring.upper,
            lower: spring.lower,
            round: spring.round,
            lean: spring.lean,
            since_select: self.since_select(),
            seed: self.seed,
            // A wrapped clock keeps its precision.
            time: if motion {
                self.epoch.elapsed().as_secs_f32() % 3600.0
            } else {
                2.0
            },
            sidebar,
        })
    }
}

/// `0xRRGGBB` as 0..1 RGB.
pub fn rgb(c: u32) -> Rgb {
    [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

/// Draws `p` into the rail (`rail_w` × `rail_h` DIPs at `scale`), before
/// its tiles: only the band around the plate, pixel for pixel.
pub fn draw(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    rail_w: f32,
    rail_h: f32,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
) -> Result<()> {
    let width = (rail_w * scale).ceil() as usize;
    blit(
        dc,
        p,
        rail_w,
        rail_h,
        tile_half,
        tile_radius,
        scale,
        width,
        space_glow::render,
    )
}

/// Draws the spill of `p` past the rail's edge into its own surface beside
/// the rail, [`SPILL`] DIPs wide, over the sidebar.
pub fn draw_spill(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    rail_w: f32,
    rail_h: f32,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
) -> Result<()> {
    let width = (SPILL * scale).ceil() as usize;
    blit(
        dc,
        p,
        rail_w,
        rail_h,
        tile_half,
        tile_radius,
        scale,
        width,
        space_glow::render_spill,
    )
}

/// Renders the band around the plate with `render`, `width` pixels wide,
/// and draws it at the surface's left edge.
#[allow(clippy::too_many_arguments)]
fn blit(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    rail_w: f32,
    rail_h: f32,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
    width: usize,
    render: fn(&space_glow::Frame, f32, usize, usize) -> Vec<u8>,
) -> Result<()> {
    let frame = space_glow::Frame {
        rail_width: rail_w,
        tile_half,
        tile_radius,
        tiles: &p.tiles,
        y: p.y,
        velocity: p.velocity,
        upper: p.upper,
        lower: p.lower,
        round: p.round,
        lean: p.lean,
        since_select: p.since_select,
        seed: p.seed,
        time: p.time,
        colors: p.colors,
        sidebar: p.sidebar,
    };
    let (band_top, band_bottom) = space_glow::band(&frame);
    let bottom = (band_bottom * scale).ceil().min((rail_h * scale).ceil());
    let top = (band_top * scale).floor().max(0.0);
    if bottom <= top {
        return Ok(());
    }
    let (top, rows) = (top as usize, (bottom - top) as usize);
    let mut pixels = render(&frame, scale, top, rows);
    // Premultiplied RGBA to Direct2D's premultiplied BGRA.
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let bitmap = crate::gfx::bitmap_on(dc, width as u32, rows as u32, &pixels)?;
    let y0 = top as f32 / scale;
    unsafe {
        dc.DrawBitmap(
            &bitmap,
            Some(&crate::gfx::rect(
                0.0,
                y0,
                width as f32 / scale,
                y0 + rows as f32 / scale,
            )),
            1.0,
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
            None,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_selection_appears_in_place_and_later_ones_travel() {
        let mut g = Glow::default();
        assert!(g.follow(Some((0, 32.0)), true));
        assert_eq!(g.pace(true), Pace::Slow);
        assert!(g.follow(Some((2, 126.0)), true));
        assert!(g.spring.unwrap().y > 32.0);
        assert_eq!(g.pace(true), Pace::Fast);
        // Animations off: it jumps and stays still.
        assert!(g.follow(Some((1, 79.0)), false));
        assert_eq!(g.spring, Some(Spring::at(79.0)));
        assert_eq!(g.pace(false), Pace::Still);
        // Leaving for a DM removes it.
        assert!(g.follow(None, true));
        assert!(g.paint(vec![], &[], [0.0; 3], true).is_none());
    }
}
