//! Shared Cookie-Clicker-style Caper Clicker engine for desktop clients
//! (Windows Direct2D and Linux GTK4), mirroring web, Apple, and Android.

use std::collections::{BTreeMap, BTreeSet};

pub const COST_GROWTH: f64 = 1.15;

#[derive(Clone, Copy, Debug)]
pub struct GeneratorDef {
    pub id: &'static str,
    pub name: &'static str,
    pub tagline: &'static str,
    pub base_cost: f64,
    pub base_cps: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum UpgradeEffect {
    ClickMultiplier(f64),
    ClickCpsPercent(f64),
    FlingMultiplier(f64),
    GeneratorMultiplier(&'static str, f64),
    GlobalMultiplier(f64),
}

#[derive(Clone, Copy, Debug)]
pub struct UpgradeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub cost: f64,
    pub effect: UpgradeEffect,
}

#[derive(Clone, Copy, Debug)]
pub struct AchievementDef {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldenKind {
    Frenzy,
    Lucky,
}

#[derive(Clone, Copy, Debug)]
pub struct GoldenCaper {
    pub id: u32,
    pub kind: GoldenKind,
    pub remaining_sec: f64,
}

pub const GENERATORS: [GeneratorDef; 8] = [
    GeneratorDef {
        id: "dropper",
        name: "Brine Dropper",
        tagline: "Drips artisanal salt water onto a single bud.",
        base_cost: 15.0,
        base_cps: 0.2,
    },
    GeneratorDef {
        id: "jar",
        name: "Pickling Jar",
        tagline: "A mason jar humming with quiet fermentation.",
        base_cost: 100.0,
        base_cps: 1.0,
    },
    GeneratorDef {
        id: "bush",
        name: "Caper Bush",
        tagline: "Sun-baked Mediterranean foliage sprouting fresh buds.",
        base_cost: 1_100.0,
        base_cps: 8.0,
    },
    GeneratorDef {
        id: "press",
        name: "Brine Press",
        tagline: "Gently squishes capers at industrial cadence.",
        base_cost: 12_000.0,
        base_cps: 47.0,
    },
    GeneratorDef {
        id: "orchard",
        name: "Coastal Orchard",
        tagline: "Terraced cliffside groves overlooking the Aegean.",
        base_cost: 130_000.0,
        base_cps: 260.0,
    },
    GeneratorDef {
        id: "factory",
        name: "Pickle Factory",
        tagline: "Conveyor belts of endlessly bouncing berries.",
        base_cost: 1_400_000.0,
        base_cps: 1_400.0,
    },
    GeneratorDef {
        id: "reactor",
        name: "Brine Reactor",
        tagline: "Harnesses pure spring-physics oscillation.",
        base_cost: 20_000_000.0,
        base_cps: 7_800.0,
    },
    GeneratorDef {
        id: "cosmic",
        name: "Cosmic Caper",
        tagline: "Bends spacetime into one giant squishy bud.",
        base_cost: 330_000_000.0,
        base_cps: 44_000.0,
    },
];

pub const UPGRADES: [UpgradeDef; 10] = [
    UpgradeDef {
        id: "plump-fingers",
        name: "Plump Fingers",
        description: "Manual squishes earn 2× capers.",
        cost: 50.0,
        effect: UpgradeEffect::ClickMultiplier(2.0),
    },
    UpgradeDef {
        id: "extra-briny",
        name: "Extra Briny",
        description: "Brine Droppers produce 2× faster.",
        cost: 250.0,
        effect: UpgradeEffect::GeneratorMultiplier("dropper", 2.0),
    },
    UpgradeDef {
        id: "spring-thumbs",
        name: "Spring-Loaded Thumbs",
        description: "Each squish adds +2% of your capers/sec.",
        cost: 500.0,
        effect: UpgradeEffect::ClickCpsPercent(0.02),
    },
    UpgradeDef {
        id: "mason-lids",
        name: "Heirloom Mason Lids",
        description: "Pickling Jars produce 2× faster.",
        cost: 1_000.0,
        effect: UpgradeEffect::GeneratorMultiplier("jar", 2.0),
    },
    UpgradeDef {
        id: "dizzy-slingshot",
        name: "Dizzy Slingshot",
        description: "Dizzy flings pay 10× instead of 5×.",
        cost: 2_500.0,
        effect: UpgradeEffect::FlingMultiplier(10.0),
    },
    UpgradeDef {
        id: "sea-salt-mist",
        name: "Sea-Salt Mist",
        description: "Caper Bushes produce 2× faster.",
        cost: 11_000.0,
        effect: UpgradeEffect::GeneratorMultiplier("bush", 2.0),
    },
    UpgradeDef {
        id: "mochi-physics",
        name: "Mochi Physics",
        description: "Manual squishes earn another 2× capers.",
        cost: 25_000.0,
        effect: UpgradeEffect::ClickMultiplier(2.0),
    },
    UpgradeDef {
        id: "hydraulic-jelly",
        name: "Hydraulic Jelly",
        description: "Brine Presses produce 2× faster.",
        cost: 120_000.0,
        effect: UpgradeEffect::GeneratorMultiplier("press", 2.0),
    },
    UpgradeDef {
        id: "golden-harvest",
        name: "Golden Harvest",
        description: "All caper production +50%.",
        cost: 500_000.0,
        effect: UpgradeEffect::GlobalMultiplier(1.5),
    },
    UpgradeDef {
        id: "eternal-brine",
        name: "Eternal Brine",
        description: "All caper production 2×.",
        cost: 5_000_000.0,
        effect: UpgradeEffect::GlobalMultiplier(2.0),
    },
];

pub const ACHIEVEMENTS: [AchievementDef; 8] = [
    AchievementDef {
        id: "first-squish",
        name: "First Squish",
        description: "Poke the Caper once.",
    },
    AchievementDef {
        id: "hundred-squishes",
        name: "Hundred Club",
        description: "Squish the Caper 100 times.",
    },
    AchievementDef {
        id: "dizzy-spinner",
        name: "Dizzy Spinner",
        description: "Fling the Caper into a dizzy spin.",
    },
    AchievementDef {
        id: "jar-collector",
        name: "Jar Collector",
        description: "Own 10 Pickling Jars.",
    },
    AchievementDef {
        id: "thousand-capers",
        name: "A Thousand Capers",
        description: "Harvest 1,000 lifetime capers.",
    },
    AchievementDef {
        id: "golden-catch",
        name: "Golden Catch",
        description: "Catch a shimmering Golden Caper.",
    },
    AchievementDef {
        id: "brine-baron",
        name: "Brine Baron",
        description: "Reach 100 capers per second.",
    },
    AchievementDef {
        id: "millionaire",
        name: "Caper Millionaire",
        description: "Harvest 1,000,000 lifetime capers.",
    },
];

#[derive(Clone, Debug)]
pub struct CaperClicker {
    pub capers: f64,
    pub lifetime_capers: f64,
    pub total_clicks: u64,
    pub total_flings: u64,
    pub golden_caught: u64,
    pub owned: BTreeMap<String, u32>,
    pub upgrades: BTreeSet<String>,
    pub achievements: BTreeSet<String>,
    pub unlocked_easter_egg: bool,
    pub combo: u32,
    pub combo_timer_sec: f64,
    pub frenzy_sec: f64,
    pub golden: Option<GoldenCaper>,
    next_golden_sec: f64,
    next_golden_id: u32,
}

impl Default for CaperClicker {
    fn default() -> Self {
        Self::new()
    }
}

impl CaperClicker {
    pub fn new() -> Self {
        Self {
            capers: 0.0,
            lifetime_capers: 0.0,
            total_clicks: 0,
            total_flings: 0,
            golden_caught: 0,
            owned: BTreeMap::new(),
            upgrades: BTreeSet::new(),
            achievements: BTreeSet::new(),
            unlocked_easter_egg: false,
            combo: 0,
            combo_timer_sec: 0.0,
            frenzy_sec: 0.0,
            golden: None,
            next_golden_sec: 45.0,
            next_golden_id: 1,
        }
    }

    pub fn owned_count(&self, id: &str) -> u32 {
        self.owned.get(id).copied().unwrap_or(0)
    }

    pub fn generator_cost(&self, def: &GeneratorDef) -> f64 {
        let count = self.owned_count(def.id);
        (def.base_cost * COST_GROWTH.powi(count as i32)).ceil()
    }

    pub fn generator_cps_each(&self, def: &GeneratorDef) -> f64 {
        let mut mult = 1.0;
        for up in &UPGRADES {
            if !self.upgrades.contains(up.id) {
                continue;
            }
            match up.effect {
                UpgradeEffect::GeneratorMultiplier(id, factor) if id == def.id => mult *= factor,
                UpgradeEffect::GlobalMultiplier(factor) => mult *= factor,
                _ => {}
            }
        }
        if self.frenzy_sec > 0.0 {
            mult *= 7.0;
        }
        def.base_cps * mult
    }

    pub fn cps(&self) -> f64 {
        GENERATORS
            .iter()
            .map(|def| f64::from(self.owned_count(def.id)) * self.generator_cps_each(def))
            .sum()
    }

    pub fn combo_multiplier(&self) -> f64 {
        if self.combo < 5 {
            1.0
        } else if self.combo < 15 {
            1.5
        } else if self.combo < 30 {
            2.0
        } else {
            3.0
        }
    }

    pub fn per_click(&self) -> f64 {
        let mut base = 1.0;
        let mut cps_pct = 0.0;
        let mut global = 1.0;
        for up in &UPGRADES {
            if !self.upgrades.contains(up.id) {
                continue;
            }
            match up.effect {
                UpgradeEffect::ClickMultiplier(factor) => base *= factor,
                UpgradeEffect::ClickCpsPercent(pct) => cps_pct += pct,
                UpgradeEffect::GlobalMultiplier(factor) => global *= factor,
                _ => {}
            }
        }
        let frenzy = if self.frenzy_sec > 0.0 { 7.0 } else { 1.0 };
        ((base * global * frenzy) + self.cps() * cps_pct).max(1.0) * self.combo_multiplier()
    }

    pub fn fling_multiplier(&self) -> f64 {
        let mut mult = 5.0_f64;
        for up in &UPGRADES {
            if self.upgrades.contains(up.id)
                && let UpgradeEffect::FlingMultiplier(factor) = up.effect
            {
                mult = mult.max(factor);
            }
        }
        mult
    }

    pub fn upgrade_unlocked(&self, up: &UpgradeDef) -> bool {
        match up.id {
            "plump-fingers" => self.total_clicks >= 10,
            "extra-briny" => self.owned_count("dropper") >= 1,
            "spring-thumbs" => self.total_clicks >= 40,
            "mason-lids" => self.owned_count("jar") >= 5,
            "dizzy-slingshot" => self.total_flings >= 1,
            "sea-salt-mist" => self.owned_count("bush") >= 5,
            "mochi-physics" => self.total_clicks >= 150,
            "hydraulic-jelly" => self.owned_count("press") >= 5,
            "golden-harvest" => self.lifetime_capers >= 50_000.0,
            "eternal-brine" => self.lifetime_capers >= 1_000_000.0,
            _ => false,
        }
    }

    pub fn visible_upgrades(&self) -> Vec<&'static UpgradeDef> {
        UPGRADES
            .iter()
            .filter(|up| !self.upgrades.contains(up.id) && self.upgrade_unlocked(up))
            .collect()
    }

    pub fn squish(&mut self, flung: bool) -> (f64, Vec<&'static AchievementDef>) {
        self.total_clicks = self.total_clicks.saturating_add(1);
        if flung {
            self.total_flings = self.total_flings.saturating_add(1);
        }
        self.combo = (self.combo + 1).min(40);
        self.combo_timer_sec = 2.2;
        let earned = (self.per_click() * if flung { self.fling_multiplier() } else { 1.0 }).round();
        self.capers += earned;
        self.lifetime_capers += earned;
        (earned, self.check_achievements())
    }

    pub fn buy_generator(&mut self, id: &str) -> bool {
        let Some(def) = GENERATORS.iter().find(|g| g.id == id) else {
            return false;
        };
        let cost = self.generator_cost(def);
        if self.capers < cost {
            return false;
        }
        self.capers -= cost;
        let entry = self.owned.entry(def.id.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
        self.check_achievements();
        true
    }

    pub fn buy_upgrade(&mut self, id: &str) -> bool {
        if self.upgrades.contains(id) {
            return false;
        }
        let Some(up) = UPGRADES.iter().find(|u| u.id == id) else {
            return false;
        };
        if !self.upgrade_unlocked(up) || self.capers < up.cost {
            return false;
        }
        self.capers -= up.cost;
        self.upgrades.insert(up.id.to_owned());
        self.check_achievements();
        true
    }

    pub fn claim_golden(&mut self) -> Option<(String, Vec<&'static AchievementDef>)> {
        let golden = self.golden.take()?;
        self.golden_caught = self.golden_caught.saturating_add(1);
        self.next_golden_sec = 48.0 + f64::from((self.next_golden_id * 17) % 28);
        let msg = match golden.kind {
            GoldenKind::Frenzy => {
                self.frenzy_sec = self.frenzy_sec.max(15.0);
                "Brine Frenzy! 7× production & clicks for 15s!".to_owned()
            }
            GoldenKind::Lucky => {
                let bonus = (self.capers * 0.15 + self.cps() * 60.0).round().max(25.0);
                self.capers += bonus;
                self.lifetime_capers += bonus;
                format!("Lucky Harvest! +{} capers!", format_capers(bonus))
            }
        };
        Some((msg, self.check_achievements()))
    }

    pub fn tick(&mut self, raw_dt_sec: f64) -> Vec<&'static AchievementDef> {
        let dt = if raw_dt_sec.is_finite() {
            raw_dt_sec.clamp(0.0, 3_600.0)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return Vec::new();
        }
        let gained = self.cps() * dt;
        self.capers += gained;
        self.lifetime_capers += gained;

        self.combo_timer_sec = (self.combo_timer_sec - dt).max(0.0);
        if self.combo_timer_sec == 0.0 {
            self.combo = 0;
        }
        self.frenzy_sec = (self.frenzy_sec - dt).max(0.0);

        if let Some(mut g) = self.golden {
            g.remaining_sec -= dt;
            if g.remaining_sec <= 0.0 {
                self.golden = None;
                self.next_golden_sec = 45.0 + f64::from((self.next_golden_id * 19) % 25);
            } else {
                self.golden = Some(g);
            }
        } else if self.lifetime_capers >= 25.0 {
            self.next_golden_sec = (self.next_golden_sec - dt).max(0.0);
            if self.next_golden_sec == 0.0 {
                let id = self.next_golden_id;
                self.next_golden_id = self.next_golden_id.saturating_add(1);
                self.golden = Some(GoldenCaper {
                    id,
                    kind: if id.is_multiple_of(2) {
                        GoldenKind::Lucky
                    } else {
                        GoldenKind::Frenzy
                    },
                    remaining_sec: 12.0,
                });
            }
        }

        self.check_achievements()
    }

    pub fn reset_game(&mut self) {
        let unlocked = self.unlocked_easter_egg;
        *self = Self::new();
        self.unlocked_easter_egg = unlocked;
    }

    fn check_achievements(&mut self) -> Vec<&'static AchievementDef> {
        let mut newly = Vec::new();
        let cps = self.cps();
        for ach in &ACHIEVEMENTS {
            if self.achievements.contains(ach.id) {
                continue;
            }
            let met = match ach.id {
                "first-squish" => self.total_clicks >= 1,
                "hundred-squishes" => self.total_clicks >= 100,
                "dizzy-spinner" => self.total_flings >= 1,
                "jar-collector" => self.owned_count("jar") >= 10,
                "thousand-capers" => self.lifetime_capers >= 1_000.0,
                "golden-catch" => self.golden_caught >= 1,
                "brine-baron" => cps >= 100.0,
                "millionaire" => self.lifetime_capers >= 1_000_000.0,
                _ => false,
            };
            if met {
                self.achievements.insert(ach.id.to_owned());
                newly.push(ach);
            }
        }
        newly
    }

    /// Plain key=value save format so desktop apps can persist without extra schema glue.
    pub fn serialize(&self) -> String {
        let mut out = format!(
            "v=1\ncapers={:.3}\nlifetime={:.3}\nclicks={}\nflings={}\ngolden={}\nunlocked={}\n",
            self.capers,
            self.lifetime_capers,
            self.total_clicks,
            self.total_flings,
            self.golden_caught,
            u8::from(self.unlocked_easter_egg),
        );
        for (id, count) in &self.owned {
            if *count > 0 {
                out.push_str(&format!("owned.{id}={count}\n"));
            }
        }
        for id in &self.upgrades {
            out.push_str(&format!("upgrade={id}\n"));
        }
        for id in &self.achievements {
            out.push_str(&format!("achievement={id}\n"));
        }
        out
    }

    pub fn deserialize(raw: &str) -> Self {
        let mut state = Self::new();
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "capers" => {
                    if let Ok(n) = v.parse::<f64>()
                        && n.is_finite()
                        && n >= 0.0
                    {
                        state.capers = n;
                    }
                }
                "lifetime" => {
                    if let Ok(n) = v.parse::<f64>()
                        && n.is_finite()
                        && n >= 0.0
                    {
                        state.lifetime_capers = n;
                    }
                }
                "clicks" => {
                    if let Ok(n) = v.parse::<u64>() {
                        state.total_clicks = n;
                    }
                }
                "flings" => {
                    if let Ok(n) = v.parse::<u64>() {
                        state.total_flings = n;
                    }
                }
                "golden" => {
                    if let Ok(n) = v.parse::<u64>() {
                        state.golden_caught = n;
                    }
                }
                "unlocked" => {
                    state.unlocked_easter_egg = v == "1" || v == "true";
                }
                "upgrade" => {
                    if UPGRADES.iter().any(|u| u.id == v) {
                        state.upgrades.insert(v.to_owned());
                    }
                }
                "achievement" => {
                    if ACHIEVEMENTS.iter().any(|a| a.id == v) {
                        state.achievements.insert(v.to_owned());
                    }
                }
                _ => {
                    if let Some(id) = k.strip_prefix("owned.")
                        && GENERATORS.iter().any(|g| g.id == id)
                        && let Ok(n) = v.parse::<u32>()
                        && n > 0
                    {
                        state.owned.insert(id.to_owned(), n);
                    }
                }
            }
        }
        state.lifetime_capers = state.lifetime_capers.max(state.capers);
        state.check_achievements();
        state
    }
}

pub fn format_capers(value: f64) -> String {
    if !value.is_finite() || value < 0.0 {
        return "0".to_owned();
    }
    if value < 1_000.0 {
        return format!("{}", value.floor() as u64);
    }
    for (limit, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if value >= limit {
            let scaled = value / limit;
            return if scaled >= 100.0 {
                format!("{scaled:.1}{suffix}")
            } else {
                format!("{scaled:.2}{suffix}")
            };
        }
    }
    format!("{}", value.floor() as u64)
}

pub fn format_rate(value: f64) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0".to_owned();
    }
    if value < 10.0 {
        return format!("{value:.1}");
    }
    format_capers(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squishes_earn_capers_and_flings_pay_five_times() {
        let mut g = CaperClicker::new();
        let (earned, unlocked) = g.squish(false);
        assert_eq!(earned, 1.0);
        assert!(unlocked.iter().any(|a| a.id == "first-squish"));

        let (fling_earned, fling_unlocked) = g.squish(true);
        assert_eq!(fling_earned, 5.0);
        assert!(fling_unlocked.iter().any(|a| a.id == "dizzy-spinner"));
    }

    #[test]
    fn generators_upgrades_golden_and_serialization_round_trip() {
        let mut g = CaperClicker::new();
        g.capers = 500.0;
        g.lifetime_capers = 500.0;
        g.total_clicks = 15;
        g.unlocked_easter_egg = true;

        assert!(g.buy_generator("dropper"));
        assert!((g.cps() - 0.2).abs() < 1e-6);
        assert!(g.buy_upgrade("extra-briny"));
        assert!((g.cps() - 0.4).abs() < 1e-6);
        assert!(g.buy_upgrade("plump-fingers"));
        assert_eq!(g.per_click(), 2.0);

        g.next_golden_sec = 0.5;
        g.tick(1.0);
        assert!(g.golden.is_some());
        let (msg, ach) = g.claim_golden().unwrap();
        assert!(msg.contains("Brine Frenzy"));
        assert!(ach.iter().any(|a| a.id == "golden-catch"));

        let restored = CaperClicker::deserialize(&g.serialize());
        assert_eq!(restored.owned_count("dropper"), 1);
        assert!(restored.upgrades.contains("extra-briny"));
        assert!(restored.unlocked_easter_egg);
        assert_eq!(format_capers(1_250_000.0), "1.25M");
    }
}
