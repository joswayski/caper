//! Hidden Caper Clicker minigame window for GTK 4, backed by
//! `caper_client::clicker::CaperClicker` and the interactive Squishy Caper canvas.

use caper_client::clicker::{
    ACHIEVEMENTS, BuyMode, CaperClicker, GENERATORS, format_capers, format_rate, now_ms,
    welcome_back,
};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a banner stays after it was last set.
const BANNER_SEC: Duration = Duration::from_secs(4);

/// The banner's text and when it was set; cleared [`BANNER_SEC`] later.
type Banner = Rc<RefCell<Option<(String, Instant)>>>;

fn show(banner: &Banner, text: String) {
    *banner.borrow_mut() = Some((text, Instant::now()));
}

fn storage_path() -> PathBuf {
    glib::user_data_dir().join("caper/clicker.txt")
}

pub fn load() -> CaperClicker {
    match std::fs::read_to_string(storage_path()) {
        Ok(raw) => CaperClicker::deserialize(&raw),
        Err(_) => CaperClicker::new(),
    }
}

static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static PENDING_SAVE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static SAVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn write(contents: &str) {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = storage_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, contents);
}

thread_local! {
    static LAST_SAVED: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn save_if_changed(game: &CaperClicker) {
    let sig = game.serialize(0);
    if LAST_SAVED.with_borrow(|last| last.as_deref() == Some(sig.as_str())) {
        return;
    }
    *PENDING_SAVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    write(&game.serialize(now_ms()));
    LAST_SAVED.with_borrow_mut(|last| *last = Some(sig));
}

fn save_if_changed_async(game: &CaperClicker) {
    let sig = game.serialize(0);
    if LAST_SAVED.with_borrow(|last| last.as_deref() == Some(sig.as_str())) {
        return;
    }
    LAST_SAVED.with_borrow_mut(|last| *last = Some(sig));
    save_async(game);
}

fn save_async(game: &CaperClicker) {
    LAST_SAVED.with_borrow_mut(|last| *last = Some(game.serialize(0)));
    let payload = game.serialize(now_ms());
    *PENDING_SAVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(payload);
    if SAVING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_ok()
    {
        std::thread::spawn(|| {
            loop {
                let next = PENDING_SAVE
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                let Some(contents) = next else {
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
                write(&contents);
            }
        });
    }
}

pub fn open_window(parent: &gtk::Window, on_report: Rc<dyn Fn(u32, u32)>) {
    caper_client::voice::warm_squishy_sounds();
    let mut initial = load();
    // Pay the time away before the save below stamps a fresh `saved_at`.
    let offline = initial.apply_offline(now_ms());
    initial.unlocked_easter_egg = true;
    save_async(&initial);

    let game = Rc::new(RefCell::new(initial));
    let banner: Banner = Rc::new(RefCell::new(None));
    if offline >= 1.0 {
        show(&banner, welcome_back(offline));
    }
    let earned_text = Rc::new(RefCell::new(String::new()));
    let confirm_reset = Rc::new(Cell::new(false));
    let upgrades_sig = Rc::new(RefCell::new(String::new()));
    let mode = Rc::new(Cell::new(BuyMode::One));
    // Which badges the list shows as unlocked, one bit each; all ones until
    // the first refresh fills it in.
    let badges_sig = Rc::new(Cell::new(u16::MAX));

    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Caper Clicker")
        .default_width(520)
        .default_height(680)
        .build();
    crate::app::close_on_escape(&window);
    window.add_css_class("caper");
    window.add_css_class("dialog");

    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    root.set_margin_top(18);
    root.set_margin_bottom(18);
    root.set_margin_start(18);
    root.set_margin_end(18);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let title = crate::ui::label("Caper Clicker", &["title"]);
    title.set_hexpand(true);
    title.set_xalign(0.0);
    header.append(&title);
    let done = gtk::Button::with_label("Done");
    {
        let w = window.downgrade();
        done.connect_clicked(move |_| {
            if let Some(win) = w.upgrade() {
                win.close();
            }
        });
    }
    header.append(&done);
    root.append(&header);

    let count_label = crate::ui::label("0 capers", &["title"]);
    count_label.set_halign(gtk::Align::Center);
    root.append(&count_label);

    let rate_label = crate::ui::label("0/s · +1/squish", &["muted", "small"]);
    rate_label.set_halign(gtk::Align::Center);
    root.append(&rate_label);

    // The banner floats over the empty top of the caper's area (added with
    // it below), so arriving and leaving never moves anything; squishes pass
    // through it to the caper.
    let status_label = crate::ui::label("", &["clicker-banner"]);
    status_label.set_halign(gtk::Align::Center);
    status_label.set_valign(gtk::Align::Start);
    status_label.set_wrap(true);
    status_label.set_max_width_chars(40);
    status_label.set_justify(gtk::Justification::Center);
    status_label.set_can_target(false);
    status_label.set_visible(false);
    crate::ui::arrive(&status_label);

    // Floats over the caper's top too, as on web, so it never moves the caper.
    let golden_btn = gtk::Button::with_label("Golden Caper!");
    golden_btn.set_halign(gtk::Align::Center);
    golden_btn.set_valign(gtk::Align::Start);
    golden_btn.set_margin_top(24);
    golden_btn.set_visible(false);

    let tip_label = crate::ui::label("", &["muted", "small"]);
    tip_label.set_halign(gtk::Align::Center);
    tip_label.set_wrap(true);
    tip_label.set_justify(gtk::Justification::Center);

    let earned_label = crate::ui::label("", &["muted", "small"]);
    earned_label.set_halign(gtk::Align::Center);
    earned_label.set_valign(gtk::Align::Center);
    // The squish pop's slot is always as tall as its biggest pop (1.5×, see
    // the squish below), so neither the first pop nor a harder squish's
    // bigger text moves what follows.
    let earned_slot = gtk::Overlay::new();
    let earned_sizer = crate::ui::label(" ", &["muted", "small"]);
    let sizer_attrs = gtk::pango::AttrList::new();
    sizer_attrs.insert(gtk::pango::AttrFloat::new_scale(1.5));
    earned_sizer.set_attributes(Some(&sizer_attrs));
    earned_sizer.set_opacity(0.0);
    earned_slot.set_child(Some(&earned_sizer));
    earned_slot.add_overlay(&earned_label);

    let upgrades_heading = crate::ui::label("UPGRADES", &["settings-section"]);
    upgrades_heading.set_xalign(0.0);
    upgrades_heading.set_visible(false);
    let upgrades_box = gtk::Box::new(gtk::Orientation::Vertical, 6);

    // "Brine Works" with the 1× / 10× / Max buy toggle at its end.
    let generators_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let generators_heading = crate::ui::label("BRINE WORKS", &["settings-section"]);
    generators_heading.set_xalign(0.0);
    generators_heading.set_hexpand(true);
    generators_head.append(&generators_heading);
    let mode_tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    mode_tabs.set_valign(gtk::Align::Center);
    let mut first_tab: Option<gtk::ToggleButton> = None;
    let mut mode_buttons = Vec::with_capacity(BuyMode::ALL.len());
    for buy_mode in BuyMode::ALL {
        let tab = gtk::ToggleButton::with_label(buy_mode.label());
        tab.add_css_class("inbox-tab");
        if let Some(first) = &first_tab {
            tab.set_group(Some(first));
        } else {
            tab.set_active(true);
            first_tab = Some(tab.clone());
        }
        mode_tabs.append(&tab);
        mode_buttons.push((buy_mode, tab));
    }
    generators_head.append(&mode_tabs);
    let generators_box = gtk::Box::new(gtk::Orientation::Vertical, 6);

    let mut gen_rows: Vec<(
        &'static str,
        gtk::Button,
        gtk::Label,
        gtk::Label,
        gtk::Label,
    )> = Vec::with_capacity(GENERATORS.len());

    // Badges: every achievement in order, its name hidden until unlocked.
    let badges_heading = crate::ui::label("", &["settings-section"]);
    badges_heading.set_xalign(0.0);
    let badges_grid = gtk::Grid::new();
    badges_grid.set_column_spacing(6);
    badges_grid.set_row_spacing(6);
    badges_grid.set_column_homogeneous(true);
    let mut badge_cells: Vec<(gtk::Box, gtk::Label)> = Vec::with_capacity(ACHIEVEMENTS.len());
    for (idx, ach) in ACHIEVEMENTS.iter().enumerate() {
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
        cell.add_css_class("clicker-badge");
        let name = crate::ui::label("???", &[]);
        name.set_xalign(0.0);
        let desc = crate::ui::label(ach.description, &["muted", "small"]);
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        cell.append(&name);
        cell.append(&desc);
        let idx = i32::try_from(idx).unwrap_or(0);
        badges_grid.attach(&cell, idx % 2, idx / 2, 1, 1);
        badge_cells.push((cell, name));
    }

    let footer_stats = crate::ui::label("0 squishes · 0 flings · 0/8 badges", &["muted", "small"]);
    footer_stats.set_hexpand(true);
    footer_stats.set_xalign(0.0);

    let cancel_reset = gtk::Button::with_label("Cancel");
    cancel_reset.set_visible(false);
    let reset_btn = gtk::Button::with_label("Reset");

    let refresh: Rc<dyn Fn()>;
    {
        let game = game.clone();
        let banner = banner.clone();
        let earned_text = earned_text.clone();
        let confirm_reset = confirm_reset.clone();
        let upgrades_sig = upgrades_sig.clone();
        let mode = mode.clone();
        let badges_sig = badges_sig.clone();
        let count_label = count_label.clone();
        let rate_label = rate_label.clone();
        let status_label = status_label.clone();
        let golden_btn = golden_btn.clone();
        let tip_label = tip_label.clone();
        let earned_label = earned_label.clone();
        let upgrades_heading = upgrades_heading.clone();
        let upgrades_box = upgrades_box.clone();
        let badges_heading = badges_heading.clone();
        let footer_stats = footer_stats.clone();
        let cancel_reset = cancel_reset.clone();
        let reset_btn = reset_btn.clone();

        for def in &GENERATORS {
            let btn = gtk::Button::new();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.set_margin_top(6);
            row.set_margin_bottom(6);
            row.set_margin_start(8);
            row.set_margin_end(8);
            let left = gtk::Box::new(gtk::Orientation::Vertical, 2);
            left.set_hexpand(true);
            let name_lbl = crate::ui::label(def.name, &[]);
            name_lbl.set_xalign(0.0);
            let tag_lbl = crate::ui::label(def.tagline, &["muted", "small"]);
            tag_lbl.set_xalign(0.0);
            tag_lbl.set_wrap(true);
            left.append(&name_lbl);
            left.append(&tag_lbl);

            let right = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let owned_lbl = crate::ui::label("0", &[]);
            owned_lbl.set_xalign(1.0);
            let cost_lbl = crate::ui::label(&format_capers(def.base_cost), &["muted", "small"]);
            cost_lbl.set_xalign(1.0);
            right.append(&owned_lbl);
            right.append(&cost_lbl);

            row.append(&left);
            row.append(&right);
            btn.set_child(Some(&row));
            generators_box.append(&btn);
            gen_rows.push((def.id, btn, name_lbl, owned_lbl, cost_lbl));
        }

        let gen_rows_rc = Rc::new(gen_rows);
        let gen_rows_for_refresh = gen_rows_rc.clone();

        refresh = Rc::new({
            let game = game.clone();
            let mode = mode.clone();
            move || {
                let g = game.borrow();
                count_label.set_text(&format!("{} capers", format_capers(g.capers)));
                let mut rate = format!(
                    "{}/s · +{}/squish",
                    format_rate(g.cps()),
                    format_capers(g.per_click().round())
                );
                if g.frenzy_sec > 0.0 {
                    rate.push_str(&format!(" · Frenzy 7× ({}s)", g.frenzy_sec.ceil() as u32));
                }
                if let Some(combo) = g.combo_label() {
                    rate.push_str(" · ");
                    rate.push_str(&combo);
                }
                rate_label.set_text(&rate);
                tip_label.set_text(&g.tip());

                match &*banner.borrow() {
                    Some((msg, _)) => {
                        status_label.set_text(msg);
                        status_label.set_visible(true);
                    }
                    None => status_label.set_visible(false),
                }

                earned_label.set_text(&earned_text.borrow());

                if let Some(golden) = &g.golden {
                    golden_btn.set_label(&format!(
                        "Golden Caper! ({}s)",
                        golden.remaining_sec.ceil() as u32
                    ));
                    golden_btn.set_visible(true);
                } else {
                    golden_btn.set_visible(false);
                }

                let visible = g.visible_upgrades();
                let sig: String = visible
                    .iter()
                    .map(|u| {
                        let ok = if g.capers >= u.cost { '1' } else { '0' };
                        format!("{}:{ok},", u.id)
                    })
                    .collect();
                if *upgrades_sig.borrow() != sig {
                    *upgrades_sig.borrow_mut() = sig;
                    while let Some(child) = upgrades_box.first_child() {
                        upgrades_box.remove(&child);
                    }
                    upgrades_heading.set_visible(!visible.is_empty());
                    for up in &visible {
                        let btn = gtk::Button::new();
                        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                        row.set_margin_top(6);
                        row.set_margin_bottom(6);
                        row.set_margin_start(8);
                        row.set_margin_end(8);
                        let left = gtk::Box::new(gtk::Orientation::Vertical, 2);
                        left.set_hexpand(true);
                        let n = crate::ui::label(up.name, &[]);
                        n.set_xalign(0.0);
                        let d = crate::ui::label(up.description, &["muted", "small"]);
                        d.set_xalign(0.0);
                        left.append(&n);
                        left.append(&d);
                        let c = crate::ui::label(&format_capers(up.cost), &["muted", "small"]);
                        row.append(&left);
                        row.append(&c);
                        btn.set_child(Some(&row));
                        btn.set_sensitive(g.capers >= up.cost);
                        let up_id = up.id;
                        let game_buy = game.clone();
                        let banner_buy = banner.clone();
                        let sig_buy = upgrades_sig.clone();
                        btn.connect_clicked(move |_| {
                            let bought = {
                                let mut g = game_buy.borrow_mut();
                                let ok = g.buy_upgrade(up_id);
                                if ok {
                                    caper_client::voice::play_squishy_sound(
                                        caper_client::squishy::SquishySound::Blep,
                                        g.upgrades.len() as u32,
                                    );
                                    save_async(&g);
                                }
                                ok
                            };
                            if bought {
                                *banner_buy.borrow_mut() = None;
                                sig_buy.borrow_mut().clear();
                            }
                        });
                        upgrades_box.append(&btn);
                    }
                }

                let buy_mode = mode.get();
                for (idx, def) in GENERATORS.iter().enumerate() {
                    let (_, btn, name_lbl, owned_lbl, cost_lbl) = &gen_rows_for_refresh[idx];
                    let offer = g.offer(def, buy_mode);
                    let owned = g.owned_count(def.id);
                    let each = g.generator_cps_each(def);
                    name_lbl.set_text(&format!("{} · +{}/s", def.name, format_rate(each)));
                    owned_lbl.set_text(&owned.to_string());
                    cost_lbl.set_text(&offer.price_label(buy_mode));
                    btn.set_sensitive(offer.affordable);
                }

                // Badges change rarely; touch their widgets only when they do.
                let unlocked = ACHIEVEMENTS
                    .iter()
                    .enumerate()
                    .filter(|(_, ach)| g.achievements.contains(ach.id))
                    .fold(0_u16, |bits, (idx, _)| bits | 1 << idx);
                if badges_sig.get() != unlocked {
                    badges_sig.set(unlocked);
                    badges_heading.set_text(&format!(
                        "BADGES ({}/{})",
                        g.achievements.len(),
                        ACHIEVEMENTS.len()
                    ));
                    for (idx, (ach, (cell, name))) in
                        ACHIEVEMENTS.iter().zip(badge_cells.iter()).enumerate()
                    {
                        let got = unlocked & (1 << idx) != 0;
                        name.set_text(if got { ach.name } else { "???" });
                        cell.set_opacity(if got { 1.0 } else { 0.5 });
                    }
                }

                footer_stats.set_text(&format!(
                    "{} squishes · {} flings · {}/{} badges",
                    g.total_clicks,
                    g.total_flings,
                    g.achievements.len(),
                    ACHIEVEMENTS.len()
                ));
                let confirming = confirm_reset.get();
                cancel_reset.set_visible(confirming);
                reset_btn.set_label(if confirming { "Confirm reset" } else { "Reset" });
            }
        });

        for (id, btn, _, _, _) in gen_rows_rc.iter() {
            let gen_id = *id;
            let game_buy = game.clone();
            let mode_buy = mode.clone();
            let refresh_buy = refresh.clone();
            btn.connect_clicked(move |_| {
                let bought = {
                    let mut g = game_buy.borrow_mut();
                    let ok = g.buy_generator(gen_id, mode_buy.get());
                    if ok {
                        caper_client::voice::play_squishy_sound(
                            caper_client::squishy::SquishySound::Boing,
                            g.owned_count(gen_id),
                        );
                        save_async(&g);
                    }
                    ok
                };
                if bought {
                    refresh_buy();
                }
            });
        }
    }

    for (buy_mode, tab) in &mode_buttons {
        let buy_mode = *buy_mode;
        let mode = mode.clone();
        let refresh_mode = refresh.clone();
        tab.connect_toggled(move |tab| {
            if tab.is_active() {
                mode.set(buy_mode);
                refresh_mode();
            }
        });
    }

    {
        let game_gold = game.clone();
        let banner_gold = banner.clone();
        let refresh_gold = refresh.clone();
        golden_btn.connect_clicked(move |_| {
            let outcome = {
                let mut g = game_gold.borrow_mut();
                let res = g.claim_golden();
                if res.is_some() {
                    caper_client::voice::play_squishy_sound(
                        caper_client::squishy::SquishySound::Dizzy,
                        g.total_clicks as u32,
                    );
                    save_async(&g);
                }
                res
            };
            if let Some((msg, _)) = outcome {
                show(&banner_gold, msg);
                refresh_gold();
            }
        });
    }

    let squishy_area = {
        let game_sq = game.clone();
        let banner_sq = banner.clone();
        let earned_sq = earned_text.clone();
        let refresh_sq = refresh.clone();
        let earned_label_sq = earned_label.clone();
        crate::squishy::build_squishy_area_interactive(
            200,
            on_report,
            Rc::new(move |flung, power| {
                let (earned, unlocked) = game_sq.borrow_mut().squish(flung, power);
                *earned_sq.borrow_mut() = CaperClicker::pop_text(earned, flung, power);
                // Harder squishes pop bigger.
                let attrs = gtk::pango::AttrList::new();
                attrs.insert(gtk::pango::AttrFloat::new_scale(
                    1.0 + 0.5 * power.clamp(0.0, 1.0),
                ));
                earned_label_sq.set_attributes(Some(&attrs));
                if let Some(ach) = unlocked.last() {
                    show(&banner_sq, format!("Badge unlocked: {}!", ach.name));
                }
                refresh_sq();
            }),
        )
    };
    let arena = gtk::Overlay::new();
    arena.set_child(Some(&squishy_area));
    arena.add_overlay(&status_label);
    arena.add_overlay(&golden_btn);
    root.append(&arena);
    root.append(&tip_label);
    root.append(&earned_slot);
    root.append(&upgrades_heading);
    root.append(&upgrades_box);
    root.append(&generators_head);
    root.append(&generators_box);
    root.append(&badges_heading);
    root.append(&badges_grid);

    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    footer.set_margin_top(6);
    footer.append(&footer_stats);
    footer.append(&cancel_reset);
    footer.append(&reset_btn);
    root.append(&footer);

    {
        let confirm = confirm_reset.clone();
        let refresh_c = refresh.clone();
        cancel_reset.connect_clicked(move |_| {
            confirm.set(false);
            refresh_c();
        });
    }
    {
        let game_r = game.clone();
        let banner_r = banner.clone();
        let earned_r = earned_text.clone();
        let confirm = confirm_reset.clone();
        let sig_r = upgrades_sig.clone();
        let refresh_r = refresh.clone();
        reset_btn.connect_clicked(move |_| {
            if confirm.get() {
                confirm.set(false);
                {
                    let mut g = game_r.borrow_mut();
                    g.reset_game();
                    save_async(&g);
                }
                show(&banner_r, "Jar rinsed clean. Fresh brine!".into());
                earned_r.borrow_mut().clear();
                sig_r.borrow_mut().clear();
            } else {
                confirm.set(true);
            }
            refresh_r();
        });
    }

    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&root)
        .build();
    window.set_child(Some(&scroll));

    refresh();

    let ticks = Rc::new(Cell::new(0_u32));
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let last_tick = Rc::new(Cell::new(Instant::now()));
    let sync_timer: Rc<dyn Fn()> = {
        let win_weak = window.downgrade();
        let game_tick = game.clone();
        let banner_tick = banner.clone();
        let refresh_tick = refresh.clone();
        let ticks = ticks.clone();
        let timer = timer.clone();
        let last_tick = last_tick.clone();
        Rc::new(move || {
            let Some(win) = win_weak.upgrade() else {
                if let Some(id) = timer.borrow_mut().take() {
                    id.remove();
                }
                return;
            };
            // Rests while Caper is in the background or the Clicker is
            // minimized, as on Windows; the next tick catches up on the time
            // that passed.
            let minimized = win
                .surface()
                .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
                .is_some_and(|top| top.state().contains(gtk::gdk::ToplevelState::MINIMIZED));
            let foreground = gtk::Window::list_toplevels().iter().any(|top| {
                top.downcast_ref::<gtk::Window>()
                    .is_some_and(|top| top.is_active())
            });
            let active = foreground && !minimized;
            if !active {
                if let Some(id) = timer.borrow_mut().take() {
                    id.remove();
                }
                save_if_changed_async(&game_tick.borrow());
                return;
            }
            if timer.borrow().is_some() {
                return;
            }
            let win_weak = win.downgrade();
            let game_tick = game_tick.clone();
            let banner_tick = banner_tick.clone();
            let refresh_tick = refresh_tick.clone();
            let ticks = ticks.clone();
            let timer_done = timer.clone();
            let last_tick = last_tick.clone();
            // The game advances by the time that really passed, so paused or
            // throttled timers catch up seamlessly when focused again.
            let id = glib::timeout_add_local(Duration::from_millis(100), move || {
                if win_weak.upgrade().is_none() {
                    *timer_done.borrow_mut() = None;
                    return glib::ControlFlow::Break;
                }
                let now = Instant::now();
                let dt = now.duration_since(last_tick.replace(now)).as_secs_f64();
                let unlocked = game_tick.borrow_mut().tick(dt);
                if let Some(ach) = unlocked.last() {
                    show(&banner_tick, format!("Badge unlocked: {}!", ach.name));
                }
                let expired = banner_tick
                    .borrow()
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() >= BANNER_SEC);
                if expired {
                    *banner_tick.borrow_mut() = None;
                }
                let count = ticks.get().wrapping_add(1);
                ticks.set(count);
                if count.is_multiple_of(20) {
                    save_if_changed_async(&game_tick.borrow());
                }
                refresh_tick();
                glib::ControlFlow::Continue
            });
            *timer.borrow_mut() = Some(id);
        })
    };

    {
        let sync = sync_timer.clone();
        window.connect_is_active_notify(move |_| sync());
    }
    let parent_sig = {
        let sync = sync_timer.clone();
        Cell::new(Some(parent.connect_is_active_notify(move |_| sync())))
    };
    let parent_weak = parent.downgrade();
    {
        let sync = sync_timer.clone();
        let watched = Rc::new(Cell::new(false));
        window.connect_map(move |win| {
            if !watched.replace(true)
                && let Some(toplevel) = win
                    .surface()
                    .and_then(|s| s.downcast::<gtk::gdk::Toplevel>().ok())
            {
                let sync_state = sync.clone();
                toplevel.connect_state_notify(move |_| sync_state());
            }
            sync();
        });
    }

    {
        let game_close = game;
        window.connect_close_request(move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
            if let Some(sig) = parent_sig.take()
                && let Some(parent) = parent_weak.upgrade()
            {
                parent.disconnect(sig);
            }
            save_if_changed(&game_close.borrow());
            glib::Propagation::Proceed
        });
    }

    window.present();
}
