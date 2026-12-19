//! Hidden Caper Clicker minigame state, persistence, and Direct2D layout helpers
//! for the native Win32 client.

use super::{BUTTON_H, Builder, CHIP_H, Item, SPart, Settings, Style};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::overlay::Rect;
use crate::text;
use caper_client::clicker::{
    ACHIEVEMENTS, BuyMode, CaperClicker, GENERATORS, format_capers, format_rate, now_ms,
    welcome_back,
};
use caper_client::squishy::{SquishBatcher, SquishyCaper, SquishySound};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::core::Result;

/// 60 fps animation + CPS timer while `Page::Clicker` is open.
pub const TIMER_CLICKER: usize = 61;

pub const MASCOT_SIZE: f32 = 180.0;

/// A banner goes away this long after it was last set.
const BANNER_TTL: Duration = Duration::from_secs(4);

pub struct ClickerState {
    pub game: CaperClicker,
    pub squishy: SquishyCaper,
    pub batcher: SquishBatcher,
    pub last_frame: Instant,
    pub save_accum: f64,
    pub banner: String,
    /// When `banner` was last set, for its auto-dismiss.
    banner_at: Instant,
    pub last_earned: String,
    pub confirm_reset: bool,
    pub dragging: bool,
    /// How many generators a store tap buys (not saved).
    pub buy_mode: BuyMode,
    /// Snapshot of the last serialized state (excluding timestamp) written to disk.
    last_saved: String,
}

fn storage_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("LOCALAPPDATA"))?;
    Some(PathBuf::from(base).join("Caper/windows/clicker.txt"))
}

pub fn load_game() -> CaperClicker {
    storage_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or_else(CaperClicker::new, |raw| CaperClicker::deserialize(&raw))
}

static SAVE_LOCK: Mutex<()> = Mutex::new(());
static PENDING_SAVE: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);
static SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn write_save_file(path: &std::path::Path, data: &str) {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, data);
}

pub fn save_game(game: &CaperClicker) {
    let Some(path) = storage_path() else { return };
    *PENDING_SAVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let data = game.serialize(now_ms());
    write_save_file(&path, &data);
}

pub fn save_game_async(game: &CaperClicker) {
    let Some(path) = storage_path() else { return };
    let data = game.serialize(now_ms());
    *PENDING_SAVE.lock().unwrap_or_else(|e| e.into_inner()) = Some((path, data));
    if SAVING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_ok()
    {
        let _ = std::thread::Builder::new()
            .name("caper-clicker-save".into())
            .spawn(|| {
                loop {
                    let next = PENDING_SAVE
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    let Some((path, data)) = next else {
                        SAVING.store(false, std::sync::atomic::Ordering::Release);
                        let more = PENDING_SAVE
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .is_some();
                        if !more
                            || SAVING
                                .compare_exchange(
                                    false,
                                    true,
                                    std::sync::atomic::Ordering::AcqRel,
                                    std::sync::atomic::Ordering::Acquire,
                                )
                                .is_err()
                        {
                            break;
                        }
                        continue;
                    };
                    write_save_file(&path, &data);
                }
            });
    }
}

/// Snapshot of text/button-affecting clicker state so 60 fps mascot wobble
/// doesn't trigger a full DirectWrite relayout when nothing textual changed.
#[derive(PartialEq, Eq)]
pub struct LayoutSig {
    capers: String,
    frenzy_sec: u32,
    golden_sec: Option<u32>,
    combo: Option<String>,
    achievements: usize,
    upgrades: usize,
    banner_len: usize,
    last_earned_len: usize,
}

impl ClickerState {
    /// Opens the saved game: pays what the Brine Works made while it was
    /// closed, then saves it unlocked (a save first would restart the time
    /// away).
    pub fn load() -> Self {
        caper_client::voice::warm_squishy_sounds();
        let mut game = load_game();
        let earned = game.apply_offline(now_ms());
        game.unlocked_easter_egg = true;
        save_game_async(&game);
        let last_saved = game.serialize(0);
        let mut state = Self {
            game,
            squishy: SquishyCaper::new(!crate::files::motion()),
            batcher: SquishBatcher::default(),
            last_frame: Instant::now(),
            save_accum: 0.0,
            banner: String::new(),
            banner_at: Instant::now(),
            last_earned: String::new(),
            confirm_reset: false,
            dragging: false,
            buy_mode: BuyMode::One,
            last_saved,
        };
        if earned >= 1.0 {
            state.set_banner(welcome_back(earned));
        }
        state
    }

    pub fn layout_sig(&self) -> LayoutSig {
        let g = &self.game;
        LayoutSig {
            capers: format_capers(g.capers),
            frenzy_sec: g.frenzy_sec.ceil() as u32,
            golden_sec: g.golden.as_ref().map(|x| x.remaining_sec.ceil() as u32),
            combo: g.combo_label(),
            achievements: g.achievements.len(),
            upgrades: g.visible_upgrades().len(),
            banner_len: self.banner.len(),
            last_earned_len: self.last_earned.len(),
        }
    }

    /// Shows `text` for the next four seconds.
    pub fn set_banner(&mut self, text: String) {
        self.banner = text;
        self.banner_at = Instant::now();
    }

    pub fn save(&mut self) {
        let sig = self.game.serialize(0);
        if sig == self.last_saved {
            return;
        }
        save_game(&self.game);
        self.last_saved = sig;
    }

    pub fn save_async(&mut self) {
        let sig = self.game.serialize(0);
        if sig == self.last_saved {
            return;
        }
        save_game_async(&self.game);
        self.last_saved = sig;
    }

    pub fn press(&mut self, nx: f32, ny: f32) {
        self.dragging = true;
        self.squishy.press(nx, ny);
        caper_client::voice::play_squishy_sound(SquishySound::Squish, self.squishy.pokes);
    }

    pub fn move_pointer(&mut self, nx: f32, ny: f32) {
        self.squishy.move_pointer(nx, ny);
    }

    pub fn release(&mut self) -> Option<(u32, u32)> {
        self.dragging = false;
        if !self.squishy.pressed {
            return None;
        }
        let flung = self.squishy.release();
        caper_client::voice::play_squishy_sound(
            SquishySound::for_release(self.squishy.mood),
            self.squishy.pokes,
        );
        self.apply_squish(flung, f64::from(self.squishy.last_power));
        // A squish counts when it is let go, so a press-and-drag is one squish.
        self.batcher.record(1, u32::from(flung))
    }

    pub fn poke(&mut self, flung: bool) -> Option<(u32, u32)> {
        self.squishy.poke(flung);
        caper_client::voice::play_squishy_sound(
            SquishySound::for_release(self.squishy.mood),
            self.squishy.pokes,
        );
        // Keys and accessibility pokes have no hold or stretch.
        self.apply_squish(flung, 0.0);
        self.batcher.record(1, u32::from(flung))
    }

    /// Pays a squish as strong as `power` (0 a tap, 1 a long hold or full stretch).
    fn apply_squish(&mut self, flung: bool, power: f64) {
        let (earned, unlocked) = self.game.squish(flung, power);
        self.last_earned = CaperClicker::pop_text(earned, flung, power);
        if let Some(ach) = unlocked.last() {
            self.set_banner(format!("Badge unlocked: {}!", ach.name));
        }
    }

    pub fn step(&mut self) -> Option<(u32, u32)> {
        let now = Instant::now();
        // The game earns for the real time since the last frame, even when
        // the timer was throttled; the squishy's physics stays stable.
        let elapsed = now.saturating_duration_since(self.last_frame).as_secs_f64();
        let dt = elapsed.min(0.1);
        self.last_frame = now;
        self.squishy.set_reduced_motion(!crate::files::motion());
        self.squishy.step(dt as f32);
        let unlocked = self.game.tick(elapsed);
        if let Some(ach) = unlocked.last() {
            self.set_banner(format!("Badge unlocked: {}!", ach.name));
        } else if !self.banner.is_empty()
            && now.saturating_duration_since(self.banner_at) >= BANNER_TTL
        {
            self.banner.clear();
        }
        self.save_accum += elapsed;
        if self.save_accum >= 2.0 {
            self.save_accum = 0.0;
            self.save_async();
        }
        self.batcher.tick(dt as f32)
    }

    pub fn flush(&mut self) -> Option<(u32, u32)> {
        self.batcher.take()
    }
}

/// Store rows' inner padding and the gap between the name and owned columns.
const ROW_PAD: f32 = 12.0;
/// The owned count and price column at a store row's right.
const PRICE_W: f32 = 108.0;
const BADGE_GAP: f32 = 8.0;

impl Builder<'_> {
    /// Height of `text` in `format`, wrapped at `w`.
    fn height_in(&self, text: &str, format: &IDWriteTextFormat, w: f32) -> Result<f32> {
        let l = self.g.layout(&gfx::wide(text), format, w.max(1.0))?;
        Ok(gfx::metrics(&l).height)
    }

    /// A centred line the full width, at least one line tall even when empty
    /// so lines that come and go never move the mascot or the store.
    fn centered(&mut self, text: &str, s: Style) -> Result<()> {
        let h = self
            .measure(text, s, self.inner)?
            .max(self.measure("Ag", s, self.inner)?);
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (0.0, self.y, self.inner, h),
            text: text.into(),
            style: s,
            face: None,
        });
        self.texts += 1;
        self.y += h + 2.0;
        Ok(())
    }

    /// An uppercase section heading, as web and Apple show the store's.
    fn heading(&mut self, text: &str) -> Result<f32> {
        let h = self.measure(text, Style::Section, self.inner)?;
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (0.0, self.y, self.inner, h),
            text: text.into(),
            style: Style::Section,
            face: None,
        });
        self.texts += 1;
        Ok(h)
    }

    pub(super) fn clicker(&mut self, state: &ClickerState) -> Result<()> {
        let g = &state.game;
        let gfx_ref: &Gfx = self.g;
        let formats = &gfx_ref.formats;

        // The scoreboard: a big count, its rates, and a banner line.
        self.centered(&format!("{} capers", format_capers(g.capers)), Style::Hero)?;
        let mut rate = format!(
            "{}/s · +{}/squish",
            format_rate(g.cps()),
            format_capers(g.per_click().round())
        );
        if g.frenzy_sec > 0.0 {
            rate.push_str(&format!(
                " · Brine Frenzy 7× · {}s",
                g.frenzy_sec.ceil() as u32
            ));
        }
        if let Some(combo) = g.combo_label() {
            rate.push_str(" · ");
            rate.push_str(&combo);
        }
        self.centered(&rate, Style::Center)?;
        // The banner's slot is always one line, whatever it says: a longer
        // banner wraps over the mascot's empty top, as web's floats over it,
        // so a banner coming or going never moves the mascot.
        let banner_top = self.y;
        let line = self.measure("Ag", Style::Pop, self.inner)?;
        let banner_h = self
            .measure(&state.banner, Style::Pop, self.inner)?
            .max(line);
        self.y += line + 4.0;

        // The mascot; the banner and a Golden Caper float over its top, as on web.
        let mx = ((self.inner - MASCOT_SIZE) / 2.0).max(0.0);
        let mascot_top = self.y;
        self.items.push(Item {
            part: SPart::ClickerMascot,
            rect: (mx, mascot_top, MASCOT_SIZE, MASCOT_SIZE),
            text: "Squish Caper".into(),
            style: Style::Label,
            face: None,
        });
        // After the mascot, so it draws over the caper; text never takes the
        // pointer, so squishes still reach the mascot under it.
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (0.0, banner_top, self.inner, banner_h),
            text: state.banner.clone(),
            style: Style::Pop,
            face: None,
        });
        self.texts += 1;
        if let Some(golden) = &g.golden {
            let label = format!("Golden Caper! ({}s)", golden.remaining_sec.ceil() as u32);
            let w = self.width(&label, Style::Label)? + 24.0;
            self.items.push(Item {
                part: SPart::ClickerGolden,
                rect: ((self.inner - w) / 2.0, mascot_top, w, BUTTON_H),
                text: label,
                style: Style::Label,
                face: None,
            });
        }
        self.y = mascot_top + MASCOT_SIZE + 4.0;
        self.centered(&state.last_earned, Style::Pop)?;
        self.centered(&g.tip(), Style::Center)?;

        // Upgrades: name and effect, the price on the right.
        let visible = g.visible_upgrades();
        if !visible.is_empty() {
            self.separator();
            let h = self.heading("UPGRADES")?;
            self.y += h + 10.0;
            let text_w = self.inner - 2.0 * ROW_PAD - PRICE_W;
            for (k, up) in visible.iter().enumerate() {
                let rh = 2.0 * ROW_PAD
                    + self.height_in(up.name, &formats.label, text_w)?
                    + 2.0
                    + self.height_in(up.description, &formats.direct_note, text_w)?;
                self.items.push(Item {
                    part: SPart::ClickerUpgrade(k),
                    rect: (0.0, self.y, self.inner, rh),
                    text: format!(
                        "{}, {} capers. {}",
                        up.name,
                        format_capers(up.cost),
                        up.description
                    ),
                    style: Style::Label,
                    face: None,
                });
                self.y += rh + 8.0;
            }
            self.y -= 8.0;
        }

        // Brine Works: the heading with 1× / 10× / Max beside it, then a
        // row per generator with its owned count and price on the right.
        self.separator();
        let top = self.y;
        let h = self.heading("BRINE WORKS")?;
        let widths = BuyMode::ALL
            .iter()
            .map(|m| Ok(self.width(m.label(), Style::Label)? + 22.0))
            .collect::<Result<Vec<f32>>>()?;
        let mut x = self.inner - widths.iter().sum::<f32>() - 2.0;
        let chip_y = top + (h - CHIP_H) / 2.0;
        for (k, (mode, w)) in BuyMode::ALL.iter().zip(&widths).enumerate() {
            self.items.push(Item {
                part: SPart::ClickerBuyMode(k),
                rect: (x, chip_y, *w, CHIP_H),
                text: format!("Buy {}", mode.label()),
                style: Style::Label,
                face: None,
            });
            x += w;
        }
        self.y = top + h.max(CHIP_H) + 10.0;
        let text_w = self.inner - 2.0 * ROW_PAD - PRICE_W;
        for (k, def) in GENERATORS.iter().enumerate() {
            let offer = g.offer(def, state.buy_mode);
            let rh = 2.0 * ROW_PAD
                + self.height_in(def.name, &formats.label, text_w)?
                + 2.0
                + self.height_in(def.tagline, &formats.direct_note, text_w)?;
            self.items.push(Item {
                part: SPart::ClickerGenerator(k),
                rect: (0.0, self.y, self.inner, rh),
                text: format!(
                    "{}, {} owned, +{}/s each, {} capers. {}",
                    def.name,
                    g.owned_count(def.id),
                    format_rate(g.generator_cps_each(def)),
                    offer.price_label(state.buy_mode),
                    def.tagline
                ),
                style: Style::Label,
                face: None,
            });
            self.y += rh + 8.0;
        }
        self.y -= 8.0;

        // Badges: two columns of cards; locked ones keep their name hidden.
        self.separator();
        let h = self.heading(&format!(
            "BADGES ({}/{})",
            g.achievements.len(),
            ACHIEVEMENTS.len()
        ))?;
        self.y += h + 10.0;
        let col_w = (self.inner - BADGE_GAP) / 2.0;
        let text_w = col_w - 2.0 * ROW_PAD;
        for pair in ACHIEVEMENTS.chunks(2) {
            let mut rh: f32 = 0.0;
            for ach in pair {
                let name = if g.achievements.contains(ach.id) {
                    ach.name
                } else {
                    "???"
                };
                rh = rh.max(
                    2.0 * ROW_PAD
                        + self.height_in(name, &formats.quote_name, text_w)?
                        + 2.0
                        + self.height_in(ach.description, &formats.direct_note, text_w)?,
                );
            }
            for (c, ach) in pair.iter().enumerate() {
                let unlocked = g.achievements.contains(ach.id);
                let name = if unlocked { ach.name } else { "???" };
                self.items.push(Item {
                    part: SPart::Text(self.texts),
                    rect: (c as f32 * (col_w + BADGE_GAP), self.y, col_w, rh),
                    text: format!("{name}\n{}", ach.description),
                    style: Style::Badge(unlocked),
                    face: None,
                });
                self.texts += 1;
            }
            self.y += rh + BADGE_GAP;
        }
        self.y -= BADGE_GAP;

        // Totals on the left, Reset (and its Cancel) on the right.
        self.separator();
        let reset_label = if state.confirm_reset {
            "Confirm reset"
        } else {
            "Reset"
        };
        let rw = self.width(reset_label, Style::Label)? + 24.0;
        let cw = if state.confirm_reset {
            self.width("Cancel", Style::Label)? + 24.0
        } else {
            0.0
        };
        let buttons_w = rw + if cw > 0.0 { cw + 8.0 } else { 0.0 };
        let stats = format!(
            "{} squishes · {} flings · {}/{} badges",
            g.total_clicks,
            g.total_flings,
            g.achievements.len(),
            ACHIEVEMENTS.len()
        );
        let sh = self.measure(&stats, Style::Detail, self.inner - buttons_w - 12.0)?;
        let row_h = sh.max(BUTTON_H);
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (
                0.0,
                self.y + (row_h - sh) / 2.0,
                self.inner - buttons_w - 12.0,
                sh,
            ),
            text: stats,
            style: Style::Detail,
            face: None,
        });
        self.texts += 1;
        let mut x = self.inner - buttons_w;
        let by = self.y + (row_h - BUTTON_H) / 2.0;
        if state.confirm_reset {
            self.items.push(Item {
                part: SPart::ClickerResetCancel,
                rect: (x, by, cw, BUTTON_H),
                text: "Cancel".into(),
                style: Style::Label,
                face: None,
            });
            x += cw + 8.0;
        }
        self.items.push(Item {
            part: SPart::ClickerReset,
            rect: (x, by, rw, BUTTON_H),
            text: reset_label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += row_h;
        Ok(())
    }
}

impl Settings {
    /// A store row (an upgrade or a generator) or a buy-quantity chip.
    /// Affordable rows are raised with a green edge; the rest step back to
    /// the surface, keeping their names readable and muting the price.
    pub(super) fn draw_store_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        item: &Item,
        (x, y, w, h): Rect,
        enabled: bool,
        hover: bool,
    ) -> Result<()> {
        let Some(c) = &self.clicker else {
            return Ok(());
        };
        let pressed = hover && self.pressed == Some(item.part);
        let game = &c.game;
        let (name, rate, detail, owned, price) = match item.part {
            SPart::ClickerBuyMode(k) => return self.draw_buy_mode(g, dc, k, (x, y, w, h), hover),
            SPart::ClickerUpgrade(k) => {
                let Some(up) = game.visible_upgrades().get(k).copied() else {
                    return Ok(());
                };
                (up.name, None, up.description, None, format_capers(up.cost))
            }
            SPart::ClickerGenerator(k) => {
                let Some(def) = GENERATORS.get(k) else {
                    return Ok(());
                };
                let offer = game.offer(def, c.buy_mode);
                (
                    def.name,
                    Some(format!("+{}/s", format_rate(game.generator_cps_each(def)))),
                    def.tagline,
                    Some(game.owned_count(def.id).to_string()),
                    offer.price_label(c.buy_mode),
                )
            }
            _ => return Ok(()),
        };
        let r = rect(x + 0.5, y + 0.5, x + w - 0.5, y + h - 0.5);
        if enabled {
            let fill = if pressed {
                &g.brushes.pressed
            } else if hover {
                &g.brushes.hover
            } else {
                &g.brushes.raised
            };
            fill_round(dc, r, crate::theme::RADIUS, fill);
            let edge = g.solid(crate::theme::caper())?;
            if !hover {
                unsafe { edge.SetOpacity(0.7) };
            }
            stroke_round(dc, r, crate::theme::RADIUS, &edge);
            unsafe { edge.SetOpacity(1.0) };
        } else {
            stroke_round(dc, r, crate::theme::RADIUS, &g.brushes.border);
        }

        let text_w = w - 2.0 * ROW_PAD - PRICE_W;
        let tx = x + ROW_PAD;
        let n = g.layout(&gfx::wide(name), &g.formats.label, text_w)?;
        text::draw(dc, &n, tx, y + ROW_PAD, &g.brushes.text);
        let nm = gfx::metrics(&n);
        if let Some(rate) = rate {
            let rl = g.layout(&gfx::wide(&rate), &g.formats.direct_note, 1e6)?;
            let rm = gfx::metrics(&rl);
            let rx = tx + nm.widthIncludingTrailingWhitespace + 8.0;
            if nm.lineCount == 1 && rx + rm.widthIncludingTrailingWhitespace <= tx + text_w {
                text::draw(
                    dc,
                    &rl,
                    rx,
                    y + ROW_PAD + (nm.height - rm.height) / 2.0,
                    &g.brushes.muted,
                );
            }
        }
        let d = g.layout(&gfx::wide(detail), &g.formats.direct_note, text_w)?;
        text::draw(dc, &d, tx, y + ROW_PAD + nm.height + 2.0, &g.brushes.muted);

        // The right column: the owned count over the price, or the price alone.
        let right = x + w - ROW_PAD;
        let price_brush = if enabled {
            &g.brushes.terracotta_bright
        } else {
            &g.brushes.muted
        };
        let p = g.layout(&gfx::wide(&price), &g.formats.button, 1e6)?;
        let pm = gfx::metrics(&p);
        if let Some(owned) = owned {
            let o = g.layout(&gfx::wide(&owned), &g.formats.name, 1e6)?;
            let om = gfx::metrics(&o);
            let top = y + (h - om.height - 2.0 - pm.height) / 2.0;
            text::draw(
                dc,
                &o,
                right - om.widthIncludingTrailingWhitespace,
                top,
                &g.brushes.text,
            );
            text::draw(
                dc,
                &p,
                right - pm.widthIncludingTrailingWhitespace,
                top + om.height + 2.0,
                price_brush,
            );
        } else {
            text::draw(
                dc,
                &p,
                right - pm.widthIncludingTrailingWhitespace,
                y + (h - pm.height) / 2.0,
                price_brush,
            );
        }
        Ok(())
    }

    /// 1× / 10× / Max as one segmented pill: the chosen chip is a chalk
    /// fill with ink text, as web's toggle.
    fn draw_buy_mode(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: usize,
        (x, y, w, h): Rect,
        hover: bool,
    ) -> Result<()> {
        if k == 0
            && let Some((lx, _, lw, _)) =
                self.part_rect(SPart::ClickerBuyMode(BuyMode::ALL.len() - 1))
        {
            let track = rect(x - 2.0, y - 2.0, lx + lw + 2.0, y + h + 2.0);
            let radius = h / 2.0 + 2.0;
            fill_round(dc, track, radius, &g.brushes.blackout);
            stroke_round(dc, track, radius, &g.brushes.border);
        }
        let on = self.checked(SPart::ClickerBuyMode(k));
        let r = rect(x, y, x + w, y + h);
        if on {
            fill_round(dc, r, h / 2.0, &g.solid(crate::theme::action())?);
        } else if hover {
            fill_round(dc, r, h / 2.0, &g.brushes.hover);
        }
        let label = BuyMode::ALL.get(k).map_or("", |m| m.label());
        let l = g.layout(&gfx::wide(label), &g.formats.button, 1e6)?;
        let m = gfx::metrics(&l);
        let brush = if on {
            &g.brushes.on_action
        } else if hover {
            &g.brushes.text
        } else {
            &g.brushes.muted
        };
        text::draw(
            dc,
            &l,
            x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
            y + (h - m.height) / 2.0,
            brush,
        );
        Ok(())
    }

    /// A badge card: its name over its description, muted while locked.
    pub(super) fn draw_badge(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        item: &Item,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let unlocked = matches!(item.style, Style::Badge(true));
        let (name, description) = item.text.split_once('\n').unwrap_or((&item.text, ""));
        let r = rect(x + 0.5, y + 0.5, x + w - 0.5, y + h - 0.5);
        if unlocked {
            fill_round(dc, r, crate::theme::RADIUS, &g.brushes.raised);
        }
        stroke_round(dc, r, crate::theme::RADIUS, &g.brushes.border);
        let text_w = w - 2.0 * ROW_PAD;
        let n = g.layout(&gfx::wide(name), &g.formats.quote_name, text_w)?;
        let name_brush = if unlocked {
            &g.brushes.text
        } else {
            &g.brushes.muted
        };
        text::draw(dc, &n, x + ROW_PAD, y + ROW_PAD, name_brush);
        let d = g.layout(&gfx::wide(description), &g.formats.direct_note, text_w)?;
        text::draw(
            dc,
            &d,
            x + ROW_PAD,
            y + ROW_PAD + gfx::metrics(&n).height + 2.0,
            &g.brushes.muted,
        );
        Ok(())
    }
}
