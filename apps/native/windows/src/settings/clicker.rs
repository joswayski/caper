//! Hidden Caper Clicker minigame state, persistence, and Direct2D layout helpers
//! for the native Win32 client.

use super::{BUTTON_H, Builder, Item, SPart, Style};
use caper_client::clicker::{ACHIEVEMENTS, CaperClicker, GENERATORS, format_capers, format_rate};
use caper_client::squishy::{SquishBatcher, SquishyCaper, SquishySound};
use std::path::PathBuf;
use std::time::Instant;
use windows::core::Result;

/// 60 fps animation + CPS timer while `Page::Clicker` is open.
pub const TIMER_CLICKER: usize = 61;

pub const MASCOT_SIZE: f32 = 180.0;

pub struct ClickerState {
    pub game: CaperClicker,
    pub squishy: SquishyCaper,
    pub batcher: SquishBatcher,
    pub last_frame: Instant,
    pub save_accum: f64,
    pub banner: String,
    pub last_earned: String,
    pub confirm_reset: bool,
    pub dragging: bool,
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

pub fn save_game(game: &CaperClicker) {
    let Some(path) = storage_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, game.serialize());
}

pub fn is_unlocked() -> bool {
    load_game().unlocked_easter_egg
}

pub fn mark_unlocked() {
    let mut game = load_game();
    if !game.unlocked_easter_egg {
        game.unlocked_easter_egg = true;
        save_game(&game);
    }
}

impl ClickerState {
    pub fn load() -> Self {
        let mut game = load_game();
        if !game.unlocked_easter_egg {
            game.unlocked_easter_egg = true;
            save_game(&game);
        }
        Self {
            game,
            squishy: SquishyCaper::new(!crate::files::motion()),
            batcher: SquishBatcher::default(),
            last_frame: Instant::now(),
            save_accum: 0.0,
            banner: String::new(),
            last_earned: String::new(),
            confirm_reset: false,
            dragging: false,
        }
    }

    pub fn save(&self) {
        save_game(&self.game);
    }

    pub fn press(&mut self, nx: f32, ny: f32) -> Option<(u32, u32)> {
        self.dragging = true;
        self.squishy.press(nx, ny);
        caper_client::voice::play_squishy_sound(SquishySound::Squish, self.squishy.pokes);
        self.batcher.record(1, 0)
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
        self.apply_squish(flung);
        if flung {
            self.batcher.record(0, 1)
        } else {
            None
        }
    }

    pub fn poke(&mut self, flung: bool) -> Option<(u32, u32)> {
        self.squishy.poke(flung);
        caper_client::voice::play_squishy_sound(
            SquishySound::for_release(self.squishy.mood),
            self.squishy.pokes,
        );
        self.apply_squish(flung);
        self.batcher.record(1, u32::from(flung))
    }

    fn apply_squish(&mut self, flung: bool) {
        let (earned, unlocked) = self.game.squish(flung);
        self.last_earned = if flung {
            format!("+{} FLING!", format_capers(earned))
        } else {
            format!("+{}", format_capers(earned))
        };
        if let Some(ach) = unlocked.last() {
            self.banner = format!("Badge unlocked: {}!", ach.name);
        }
    }

    pub fn step(&mut self) -> Option<(u32, u32)> {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f64()
            .min(0.1);
        self.last_frame = now;
        self.squishy.set_reduced_motion(!crate::files::motion());
        self.squishy.step(dt as f32);
        let unlocked = self.game.tick(dt);
        if let Some(ach) = unlocked.last() {
            self.banner = format!("Badge unlocked: {}!", ach.name);
        }
        self.save_accum += dt;
        if self.save_accum >= 2.0 {
            self.save_accum = 0.0;
            self.save();
        }
        self.batcher.tick(dt as f32)
    }

    pub fn flush(&mut self) -> Option<(u32, u32)> {
        self.batcher.take()
    }
}

impl Builder<'_> {
    pub(super) fn clicker(&mut self, state: &ClickerState) -> Result<()> {
        let g = &state.game;
        self.text(&format!("{} capers", format_capers(g.capers)), Style::Title)?;
        let mut rate = format!(
            "{}/s · +{}/squish",
            format_rate(g.cps()),
            format_capers(g.per_click().round())
        );
        if g.frenzy_sec > 0.0 {
            rate.push_str(&format!(" · Frenzy 7× ({}s)", g.frenzy_sec.ceil() as u32));
        }
        if g.combo_multiplier() > 1.0 {
            rate.push_str(&format!(" · Combo {:.1}×", g.combo_multiplier()));
        }
        self.text(&rate, Style::Detail)?;
        if !state.banner.is_empty() {
            self.text(&state.banner, Style::Label)?;
        }
        self.y += 4.0;

        if let Some(golden) = &g.golden {
            let label = format!("Golden Caper! ({}s)", golden.remaining_sec.ceil() as u32);
            self.button(SPart::ClickerGolden, &label)?;
            self.y += 6.0;
        }

        let mx = ((self.inner - MASCOT_SIZE) / 2.0).max(0.0);
        self.items.push(Item {
            part: SPart::ClickerMascot,
            rect: (mx, self.y, MASCOT_SIZE, MASCOT_SIZE),
            text: "Squish Caper".into(),
            style: Style::Label,
            face: None,
        });
        self.y += MASCOT_SIZE + 6.0;

        if !state.last_earned.is_empty() {
            self.text(&state.last_earned, Style::Detail)?;
        }

        let visible = g.visible_upgrades();
        if !visible.is_empty() {
            self.separator();
            self.text("Upgrades", Style::Section)?;
            self.y += 4.0;
            for (k, up) in visible.iter().enumerate() {
                let label = format!(
                    "{} — {} ({})",
                    up.name,
                    up.description,
                    format_capers(up.cost)
                );
                self.items.push(Item {
                    part: SPart::ClickerUpgrade(k),
                    rect: (0.0, self.y, self.inner, BUTTON_H),
                    text: label,
                    style: Style::Label,
                    face: None,
                });
                self.y += BUTTON_H + 6.0;
            }
        }

        self.separator();
        self.text("Brine Works", Style::Section)?;
        self.y += 4.0;
        for (k, def) in GENERATORS.iter().enumerate() {
            let price = g.generator_cost(def);
            let owned = g.owned_count(def.id);
            let each = g.generator_cps_each(def);
            let label = format!(
                "{} ×{} · +{}/s — {}",
                def.name,
                owned,
                format_rate(each),
                format_capers(price)
            );
            self.items.push(Item {
                part: SPart::ClickerGenerator(k),
                rect: (0.0, self.y, self.inner, BUTTON_H),
                text: label,
                style: Style::Label,
                face: None,
            });
            self.y += BUTTON_H + 6.0;
        }

        self.separator();
        self.text(
            &format!(
                "{} squishes · {}/{} badges",
                g.total_clicks,
                g.achievements.len(),
                ACHIEVEMENTS.len()
            ),
            Style::Detail,
        )?;
        self.y += 4.0;
        let mut x = 0.0;
        if state.confirm_reset {
            let cw = self.width("Cancel", Style::Label)? + 24.0;
            self.items.push(Item {
                part: SPart::ClickerResetCancel,
                rect: (x, self.y, cw, BUTTON_H),
                text: "Cancel".into(),
                style: Style::Label,
                face: None,
            });
            x += cw + 8.0;
        }
        let reset_label = if state.confirm_reset {
            "Confirm reset"
        } else {
            "Reset"
        };
        let rw = self.width(reset_label, Style::Label)? + 24.0;
        self.items.push(Item {
            part: SPart::ClickerReset,
            rect: (x, self.y, rw, BUTTON_H),
            text: reset_label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += BUTTON_H + 6.0;
        Ok(())
    }
}
