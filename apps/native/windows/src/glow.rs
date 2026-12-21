//! Unified liquid navigation glow across the space rail, channels, and direct
//! messages (`caper_client::space_glow`, matching web's `SpaceGlow.tsx`):
//! one continuous SDF contour connecting the active space tile to its active
//! channel via a balanced seam conduit, and smoothly pouring off the rail into
//! an avatar-coloured liquid pill when viewing a DM.
//!
//! Pacing: every display frame while moving or glinting, then ~15 fps ambient
//! noise drift while visible and focused; pauses completely in the background,
//! minimized, with the navigation off screen or covered by the viewer or
//! Settings, with Windows animations off, or in battery saver.
use caper_client::space_glow::{self, Follow, NavFrame, Rgb, Spring};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

/// Battery saver: 0 unknown, 1 off, 2 on (`battery_saver`).
static SAVER: AtomicU8 = AtomicU8::new(0);

/// Asks Windows to tell `hwnd` (`WM_POWERBROADCAST`) when battery saver
/// turns on or off.
pub fn watch_battery_saver(hwnd: HWND) {
    use windows::Win32::System::Power::RegisterPowerSettingNotification;
    use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
    use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
    // For the window's lifetime, which is the process's.
    let _ = unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_POWER_SAVING_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    };
}

/// The power status changed: `battery_saver` asks Windows again.
pub fn invalidate_power() {
    SAVER.store(0, Ordering::Relaxed);
}

/// Whether Windows' battery saver is on, so the drift rests.
pub fn battery_saver() -> bool {
    match SAVER.load(Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    let on = unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1;
    SAVER.store(if on { 2 } else { 1 }, Ordering::Relaxed);
    on
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    Still,
    Slow,
    Fast,
}

/// Row bounding rectangle `(x, y, w, h)` in stage DIPs (`x >= rail_w`).
pub type RowRect = (f32, f32, f32, f32);

/// Target geometry and colours for one tick of the unified navigation glow.
pub struct NavTarget {
    /// Selected space index and tile centre y (in stage DIPs), `None` in a DM.
    pub space: Option<(usize, f32)>,
    /// Active channel or DM row key and rect in stage DIPs (`x >= rail_w`).
    pub row: Option<(usize, RowRect)>,
    /// True while viewing a DM (the rail lobe drains into the DM pill).
    pub in_direct: bool,
    /// Target two-hue glow palette (active space icon or active DM avatar).
    pub colors: [Rgb; 2],
    /// All space tile centres and colours for passing-tile colour blends.
    pub space_tiles: Vec<f32>,
    pub space_colors: Vec<[Rgb; 2]>,
    /// All DM row centres and colours for passing-avatar colour blends.
    pub dm_rows: Vec<f32>,
    pub dm_colors: Vec<[Rgb; 2]>,
}

pub struct Glow {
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
    prev_space: Option<usize>,
    prev_row: Option<usize>,
    prev_direct: bool,
    prev_space_y: Option<f32>,
    prev_row_y: Option<f32>,
    selected_at: Option<Instant>,
    seed: f32,
    last: Option<Instant>,
    /// The drift and breathing clock in seconds. It runs only on fast frames
    /// and drift ticks, so a resting glow that redraws for something else (a
    /// hover, the call clock, a badge) keeps its phase and cached bitmap.
    clock: f32,
    clock_at: Option<Instant>,
    /// The drift timer fired: the next `pace` steps the clock.
    drift_due: bool,
    moving: bool,
}

impl Default for Glow {
    fn default() -> Self {
        let [a, b] = space_glow::DEFAULT_COLORS;
        Self {
            space_y: None,
            space_x: Follow::at(30.0),
            space_pres: Follow::at(0.0),
            row_y: None,
            row_x: Follow::at(170.0),
            row_hw: Follow::at(98.0),
            row_hh: Follow::at(16.0),
            row_pres: Follow::at(0.0),
            col_a: [Follow::at(a[0]), Follow::at(a[1]), Follow::at(a[2])],
            col_b: [Follow::at(b[0]), Follow::at(b[1]), Follow::at(b[2])],
            prev_space: None,
            prev_row: None,
            prev_direct: false,
            prev_space_y: None,
            prev_row_y: None,
            selected_at: None,
            seed: 0.4,
            last: None,
            clock: 0.0,
            clock_at: None,
            drift_due: false,
            moving: false,
        }
    }
}

/// One frame's owned inputs for drawing the rail and sidebar slices.
pub struct Paint {
    pub rail_w: f32,
    pub sidebar_w: f32,
    pub stage_h: f32,
    pub header_h: f32,
    pub rail_bottom: f32,
    pub tiles: Vec<f32>,
    pub space_x: f32,
    pub space_y: f32,
    pub space_upper: f32,
    pub space_lower: f32,
    pub space_round: f32,
    pub space_lean: f32,
    pub space_presence: f32,
    pub row_x: f32,
    pub row_y: f32,
    pub row_half_w: f32,
    pub row_half_h: f32,
    pub row_upper: f32,
    pub row_lower: f32,
    pub row_round: f32,
    pub row_lean: f32,
    pub row_presence: f32,
    pub since_select: f32,
    pub seed: f32,
    pub time: f32,
    pub colors: [Rgb; 2],
    pub sidebar: Rgb,
    pub pill_fill: Rgb,
}

impl Glow {
    /// Steps the unified navigation glow toward `target`.
    /// Returns `(rail_dirty, sidebar_dirty)` so callers avoid redrawing idle surfaces.
    pub fn follow_nav(&mut self, target: &NavTarget, rail_w: f32, animate: bool) -> (bool, bool) {
        let has_any = target.space.is_some() || target.row.is_some();
        if !has_any {
            let had_rail = self.space_pres.value > 0.005;
            let had_side = self.row_pres.value > 0.005 || had_rail;
            self.space_y = None;
            self.row_y = None;
            self.space_pres.snap(0.0);
            self.row_pres.snap(0.0);
            self.prev_space = None;
            self.prev_row = None;
            self.prev_direct = false;
            self.prev_space_y = None;
            self.prev_row_y = None;
            self.selected_at = None;
            self.last = None;
            self.moving = false;
            return (had_rail, had_side);
        }

        let now = Instant::now();
        let first = self.space_y.is_none() && self.row_y.is_none();
        let cur_space = target.space.map(|(i, _)| i);
        let cur_row = target.row.map(|(k, _)| k);
        let selection_changed = cur_space != self.prev_space
            || cur_row != self.prev_row
            || target.in_direct != self.prev_direct;

        if selection_changed {
            if !first && animate {
                self.selected_at = Some(now);
                self.seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.4, |d| d.subsec_nanos() as f32 / 1e9);
            }
            if self.prev_direct
                && !target.in_direct
                && self.space_pres.value < 0.08
                && animate
                && let Some(ry) = self.row_y
            {
                self.space_y = Some(Spring::at(ry.y));
                self.space_x
                    .snap(self.row_x.value - self.row_hw.value + 12.0);
            }
            self.prev_space = cur_space;
            self.prev_row = cur_row;
            self.prev_direct = target.in_direct;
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
            27.0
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
            return (changed, changed);
        }

        let dt = self
            .last
            .map_or(1.0 / 120.0, |last| (now - last).as_secs_f32())
            .max(if selection_changed { 1.0 / 120.0 } else { 0.0 });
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
            space_glow::colors_at(&target.dm_rows, &target.dm_colors, row_spring.y)
        } else if !target.in_direct
            && sp_spring.velocity.abs() > 10.0
            && !target.space_tiles.is_empty()
        {
            space_glow::colors_at(&target.space_tiles, &target.space_colors, sp_spring.y)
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
        let rail_active = self.space_pres.value > 0.005 || selection_changed;
        let side_active = self.row_pres.value > 0.005 || rail_active;
        let dirty = selection_changed || self.moving;
        (dirty && rail_active, dirty && side_active)
    }

    /// Reindexed after rail drag-and-drop: glides without a new selection's glint.
    pub fn reindex(&mut self, space: Option<usize>) {
        if self.prev_space.is_some() && space.is_some() {
            self.prev_space = space;
        }
    }

    pub fn rail_active(&self) -> bool {
        self.space_pres.value > 0.005
    }

    pub fn sidebar_active(&self) -> bool {
        self.row_pres.value > 0.005 || self.space_pres.value > 0.005
    }

    fn since_select(&self) -> f32 {
        self.selected_at
            .map_or(99.0, |at| at.elapsed().as_secs_f32())
    }

    /// The drift timer fired: the next frame's `pace` steps the drift clock.
    pub fn drift(&mut self) {
        self.drift_due = true;
    }

    /// Whether the glow is currently resting without needing a frame step.
    pub fn is_still(&self, animate: bool) -> bool {
        let visible = animate && (self.space_y.is_some() || self.row_y.is_some());
        !visible || !(self.moving || self.last.is_some() || self.since_select() < 1.2)
    }

    /// How often the glow wants frames. Runs at display refresh during hops
    /// and selection glints; at rest the last frame stays (matching web and
    /// Apple), and a scroll, resize, focus or theme change draws again.
    pub fn pace(&mut self, animate: bool) -> Pace {
        let _ = std::mem::take(&mut self.drift_due);
        let visible = animate && (self.space_y.is_some() || self.row_y.is_some());
        if !visible {
            self.clock_at = None;
            return Pace::Still;
        }
        let fast = self.moving || self.last.is_some() || self.since_select() < 1.2;
        if fast {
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

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        tiles: Vec<f32>,
        rail_w: f32,
        sidebar_w: f32,
        stage_h: f32,
        header_h: f32,
        rail_bottom: f32,
        sidebar: Rgb,
        pill_fill: Rgb,
        motion: bool,
    ) -> Option<Paint> {
        let sp = self.space_y?;
        let row = self.row_y?;
        if self.space_pres.value <= 0.005 && self.row_pres.value <= 0.005 {
            return None;
        }
        Some(Paint {
            rail_w,
            sidebar_w,
            stage_h,
            header_h,
            rail_bottom,
            tiles,
            space_x: self.space_x.value,
            space_y: sp.y,
            space_upper: sp.upper,
            space_lower: sp.lower,
            space_round: sp.round,
            space_lean: sp.lean,
            space_presence: self.space_pres.value,
            row_x: self.row_x.value,
            row_y: row.y,
            row_half_w: self.row_hw.value,
            row_half_h: self.row_hh.value,
            row_upper: row.upper,
            row_lower: row.lower,
            row_round: row.round,
            row_lean: row.lean,
            row_presence: self.row_pres.value,
            since_select: self.since_select(),
            seed: self.seed,
            time: if motion { self.clock } else { 2.0 },
            colors: [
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
            ],
            sidebar,
            pill_fill,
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

thread_local! {
    static BITMAPS: std::cell::RefCell<[Option<ID2D1Bitmap1>; 2]> =
        const { std::cell::RefCell::new([None, None]) };
    /// What each slot's bitmap was rendered from (`slice_key`).
    static KEYS: std::cell::RefCell<[Vec<u32>; 2]> =
        const { std::cell::RefCell::new([Vec::new(), Vec::new()]) };
    static PIXELS: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Every input of a slice's pixels. A resting glow repaints (hover, the call
/// clock, badges) with the same key, so it draws its last bitmap instead of
/// rendering again. The time since selecting only matters during the glint:
/// at `GLINT_DONE` and after it, nothing it drives shows.
fn slice_key(frame: &NavFrame, scale: f32, x_start: f32, x_end: f32) -> Vec<u32> {
    let mut key = vec![scale, x_start, x_end];
    key.extend([
        frame.rail_width,
        frame.total_width,
        frame.stage_height,
        frame.header_height,
        frame.rail_top,
        frame.rail_bottom,
        frame.tile_half,
        frame.tile_radius,
        frame.space_x,
        frame.space_y,
        frame.space_upper,
        frame.space_lower,
        frame.space_round,
        frame.space_lean,
        frame.space_presence,
        frame.row_x,
        frame.row_y,
        frame.row_half_w,
        frame.row_half_h,
        frame.row_radius,
        frame.row_upper,
        frame.row_lower,
        frame.row_round,
        frame.row_lean,
        frame.row_presence,
        frame.since_select.min(space_glow::GLINT_DONE),
        frame.seed,
        frame.time,
    ]);
    key.extend(frame.colors.iter().flatten());
    key.extend(frame.sidebar);
    key.extend(frame.pill_fill);
    key.extend(frame.tiles);
    key.into_iter().map(f32::to_bits).collect()
}

fn nav_frame<'a>(p: &'a Paint, tile_half: f32, tile_radius: f32) -> NavFrame<'a> {
    NavFrame {
        rail_width: p.rail_w,
        total_width: p.rail_w + p.sidebar_w,
        stage_height: p.stage_h,
        header_height: p.header_h,
        // The sidebar does not scroll, so rows never pass under another list.
        row_bottom: p.stage_h,
        rail_top: 0.0,
        rail_bottom: p.rail_bottom,
        tile_half,
        tile_radius,
        tiles: &p.tiles,
        space_x: p.space_x,
        space_y: p.space_y,
        space_upper: p.space_upper,
        space_lower: p.space_lower,
        space_round: p.space_round,
        space_lean: p.space_lean,
        space_presence: p.space_presence,
        row_x: p.row_x,
        row_y: p.row_y,
        row_half_w: p.row_half_w,
        row_half_h: p.row_half_h,
        row_radius: 9.5,
        row_upper: p.row_upper,
        row_lower: p.row_lower,
        row_round: p.row_round,
        row_lean: p.row_lean,
        row_presence: p.row_presence,
        since_select: p.since_select,
        seed: p.seed,
        time: p.time,
        colors: p.colors,
        sidebar: p.sidebar,
        pill_fill: p.pill_fill,
    }
}

/// Draws the rail slice (`0..rail_w`) of `p` onto the rail Direct2D surface.
pub fn draw_rail(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
) -> Result<()> {
    blit_slice(dc, p, tile_half, tile_radius, scale, 0.0, p.rail_w, 0)
}

/// Draws the sidebar slice (`rail_w..rail_w + sidebar_w`) of `p` onto the sidebar
/// Direct2D surface behind channel and DM text.
pub fn draw_sidebar(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
) -> Result<()> {
    blit_slice(
        dc,
        p,
        tile_half,
        tile_radius,
        scale,
        p.rail_w,
        p.rail_w + p.sidebar_w,
        1,
    )
}

#[allow(clippy::too_many_arguments)]
fn blit_slice(
    dc: &ID2D1DeviceContext,
    p: &Paint,
    tile_half: f32,
    tile_radius: f32,
    scale: f32,
    x_start: f32,
    x_end: f32,
    slot: usize,
) -> Result<()> {
    let frame = nav_frame(p, tile_half, tile_radius);
    let Some((band_top, band_bottom)) = space_glow::nav_band(&frame, x_start, x_end) else {
        return Ok(());
    };
    let top_px = (band_top * scale).floor().max(0.0) as usize;
    let bot_px = (band_bottom * scale).ceil().min((p.stage_h * scale).ceil()) as usize;
    if bot_px <= top_px {
        return Ok(());
    }
    let x0_px = (x_start * scale).floor().max(0.0) as usize;
    let x1_px = (x_end * scale).ceil().max(x0_px as f32) as usize;
    let width_px = x1_px - x0_px;
    let rows = bot_px - top_px;
    if width_px == 0 || rows == 0 {
        return Ok(());
    }
    let (w, h) = (width_px as u32, rows as u32);
    let key = slice_key(&frame, scale, x_start, x_end);
    let unchanged = KEYS.with_borrow(|keys| keys[slot] == key);
    let cached = BITMAPS.with_borrow(|cache| {
        cache[slot].clone().filter(|bmp| {
            let size = unsafe { bmp.GetPixelSize() };
            unchanged && size.width == w && size.height == h
        })
    });
    let bitmap = if let Some(bmp) = cached {
        bmp
    } else {
        render_slice(dc, &frame, scale, (x0_px, width_px, top_px, rows), slot)?
    };
    KEYS.with_borrow_mut(|keys| keys[slot] = key);
    let y0 = top_px as f32 / scale;
    unsafe {
        dc.DrawBitmap(
            &bitmap,
            Some(&crate::gfx::rect(
                0.0,
                y0,
                width_px as f32 / scale,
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

/// Renders a slice into its slot's bitmap, reusing the bitmap when its size
/// fits.
fn render_slice(
    dc: &ID2D1DeviceContext,
    frame: &NavFrame,
    scale: f32,
    (x0_px, width_px, top_px, rows): (usize, usize, usize, usize),
    slot: usize,
) -> Result<ID2D1Bitmap1> {
    let (w, h) = (width_px as u32, rows as u32);
    PIXELS.with_borrow_mut(|pixels| -> Result<ID2D1Bitmap1> {
        space_glow::render_nav_slice_into(
            frame, scale, x0_px, width_px, top_px, rows, true, pixels,
        );
        BITMAPS.with_borrow_mut(|cache| -> Result<ID2D1Bitmap1> {
            if let Some(bmp) = cache[slot].as_ref() {
                let size = unsafe { bmp.GetPixelSize() };
                if size.width == w
                    && size.height == h
                    && unsafe { bmp.CopyFromMemory(None, pixels.as_ptr().cast(), w * 4) }.is_ok()
                {
                    return Ok(bmp.clone());
                }
            }
            let bmp = crate::gfx::bitmap_on(dc, w, h, pixels)?;
            cache[slot] = Some(bmp.clone());
            Ok(bmp)
        })
    })
}

/// Releases cached glow slice bitmaps when the window is hidden in the tray.
pub fn release() {
    BITMAPS.with_borrow_mut(|cache| {
        cache[0] = None;
        cache[1] = None;
    });
    KEYS.with_borrow_mut(|keys| {
        keys[0].clear();
        keys[1].clear();
    });
    PIXELS.with_borrow_mut(|pixels| *pixels = Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_target(
        space: Option<(usize, f32)>,
        row: Option<(usize, RowRect)>,
        in_direct: bool,
    ) -> NavTarget {
        NavTarget {
            space,
            row,
            in_direct,
            colors: space_glow::DEFAULT_COLORS,
            space_tiles: vec![27.0, 77.0, 127.0],
            space_colors: vec![space_glow::DEFAULT_COLORS; 3],
            dm_rows: vec![],
            dm_colors: vec![],
        }
    }

    #[test]
    fn unified_glow_starts_in_place_glides_and_drains_into_dm() {
        let mut g = Glow::default();
        let t0 = sample_target(Some((0, 27.0)), Some((0, (72.0, 80.0, 196.0, 32.0))), false);
        assert_eq!(g.follow_nav(&t0, 60.0, true), (true, true));
        assert_eq!(g.pace(true), Pace::Still);

        // Switching to a DM starts draining the space lobe while moving to the DM row.
        let dm = sample_target(None, Some((100, (72.0, 220.0, 196.0, 32.0))), true);
        let (rd, sd) = g.follow_nav(&dm, 60.0, true);
        assert!(rd && sd);
        assert_eq!(g.pace(true), Pace::Fast);

        // Animations off: snaps immediately to DM with zero rail presence.
        assert_eq!(g.follow_nav(&dm, 60.0, false), (true, true));
        assert_eq!(g.pace(false), Pace::Still);
        assert!(!g.rail_active());
        assert!(g.sidebar_active());
    }

    #[test]
    fn drift_clock_rests_when_still_and_steps_on_fast_frames() {
        let pause = || std::thread::sleep(std::time::Duration::from_millis(5));
        let mut g = Glow::default();
        let t0 = sample_target(Some((0, 27.0)), Some((0, (72.0, 80.0, 196.0, 32.0))), false);
        g.follow_nav(&t0, 60.0, true);
        assert_eq!(g.pace(true), Pace::Still);
        pause();
        // At rest, no frames are requested and the clock stays frozen.
        g.drift();
        assert_eq!(g.pace(true), Pace::Still);
        assert_eq!(g.clock, 0.0);
        // Out of sight the clock holds.
        assert_eq!(g.pace(false), Pace::Still);
        assert_eq!(g.clock, 0.0);
        // A switch steps it on every frame.
        let dm = sample_target(None, Some((100, (72.0, 220.0, 196.0, 32.0))), true);
        g.follow_nav(&dm, 60.0, true);
        assert_eq!(g.pace(true), Pace::Fast);
        pause();
        g.follow_nav(&dm, 60.0, true);
        assert_eq!(g.pace(true), Pace::Fast);
        assert!(g.clock > 0.0);
    }

    #[test]
    fn switching_spaces_keeps_channel_pill_and_never_drops_toward_space_tile() {
        let mut g = Glow::default();
        let t0 = sample_target(Some((0, 27.0)), Some((0, (72.0, 80.0, 196.0, 32.0))), false);
        assert_eq!(g.follow_nav(&t0, 60.0, true), (true, true));
        assert_eq!(g.row_pres.value, 1.0);

        // Switching to a space near the bottom keeps the channel pill present without retracting.
        let t1 = sample_target(
            Some((2, 480.0)),
            Some((0, (72.0, 80.0, 196.0, 32.0))),
            false,
        );
        let (rd, sd) = g.follow_nav(&t1, 60.0, true);
        assert!(rd && sd);
        assert_eq!(g.row_pres.value, 1.0);
        assert_eq!(g.row_y.unwrap().y, 96.0);

        // Even if no row is active (e.g. collapsed category), the row pill holds its y
        // instead of flying down toward the space tile at y = 480.
        let no_row = sample_target(Some((2, 480.0)), None, false);
        g.follow_nav(&no_row, 60.0, true);
        assert_eq!(g.row_y.unwrap().y, 96.0);
    }
}
