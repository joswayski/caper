//! Hidden Caper Clicker minigame window for GTK 4, backed by
//! `caper_client::clicker::CaperClicker` and the interactive Squishy Caper canvas.

use caper_client::clicker::{ACHIEVEMENTS, CaperClicker, GENERATORS, format_capers, format_rate};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

fn storage_path() -> PathBuf {
    glib::user_data_dir().join("caper/clicker.txt")
}

pub fn load() -> CaperClicker {
    match std::fs::read_to_string(storage_path()) {
        Ok(raw) => CaperClicker::deserialize(&raw),
        Err(_) => CaperClicker::new(),
    }
}

pub fn save(game: &CaperClicker) {
    let path = storage_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, game.serialize());
}

pub fn is_unlocked() -> bool {
    load().unlocked_easter_egg
}

pub fn mark_unlocked() {
    let mut game = load();
    if !game.unlocked_easter_egg {
        game.unlocked_easter_egg = true;
        save(&game);
    }
}

pub fn open_window(parent: &gtk::Window, on_report: Rc<dyn Fn(u32, u32)>) {
    let mut initial = load();
    initial.unlocked_easter_egg = true;
    save(&initial);

    let game = Rc::new(RefCell::new(initial));
    let banner_text = Rc::new(RefCell::new(String::new()));
    let earned_text = Rc::new(RefCell::new(String::new()));
    let confirm_reset = Rc::new(Cell::new(false));
    let upgrades_sig = Rc::new(RefCell::new(String::new()));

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

    let status_label = crate::ui::label("", &["small"]);
    status_label.set_halign(gtk::Align::Center);
    status_label.set_visible(false);
    root.append(&status_label);

    let golden_btn = gtk::Button::with_label("Golden Caper!");
    golden_btn.set_halign(gtk::Align::Center);
    golden_btn.set_visible(false);
    root.append(&golden_btn);

    let earned_label = crate::ui::label("", &["muted", "small"]);
    earned_label.set_halign(gtk::Align::Center);
    earned_label.set_visible(false);

    let upgrades_heading = crate::ui::label("UPGRADES", &["settings-section"]);
    upgrades_heading.set_xalign(0.0);
    upgrades_heading.set_visible(false);
    let upgrades_box = gtk::Box::new(gtk::Orientation::Vertical, 6);

    let generators_heading = crate::ui::label("BRINE WORKS", &["settings-section"]);
    generators_heading.set_xalign(0.0);
    let generators_box = gtk::Box::new(gtk::Orientation::Vertical, 6);

    let mut gen_rows: Vec<(
        &'static str,
        gtk::Button,
        gtk::Label,
        gtk::Label,
        gtk::Label,
    )> = Vec::with_capacity(GENERATORS.len());

    let footer_stats = crate::ui::label("0 squishes · 0/8 badges", &["muted", "small"]);
    footer_stats.set_hexpand(true);
    footer_stats.set_xalign(0.0);

    let cancel_reset = gtk::Button::with_label("Cancel");
    cancel_reset.set_visible(false);
    let reset_btn = gtk::Button::with_label("Reset");

    let refresh: Rc<dyn Fn()>;
    {
        let game = game.clone();
        let banner_text = banner_text.clone();
        let earned_text = earned_text.clone();
        let confirm_reset = confirm_reset.clone();
        let upgrades_sig = upgrades_sig.clone();
        let count_label = count_label.clone();
        let rate_label = rate_label.clone();
        let status_label = status_label.clone();
        let golden_btn = golden_btn.clone();
        let earned_label = earned_label.clone();
        let upgrades_heading = upgrades_heading.clone();
        let upgrades_box = upgrades_box.clone();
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
            tag_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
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
                if g.combo_multiplier() > 1.0 {
                    rate.push_str(&format!(" · Combo {:.1}×", g.combo_multiplier()));
                }
                rate_label.set_text(&rate);

                let msg = banner_text.borrow();
                if msg.is_empty() {
                    status_label.set_visible(false);
                } else {
                    status_label.set_text(&msg);
                    status_label.set_visible(true);
                }
                drop(msg);

                let earned = earned_text.borrow();
                if earned.is_empty() {
                    earned_label.set_visible(false);
                } else {
                    earned_label.set_text(&earned);
                    earned_label.set_visible(true);
                }
                drop(earned);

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
                        let banner_buy = banner_text.clone();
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
                                    save(&g);
                                }
                                ok
                            };
                            if bought {
                                banner_buy.borrow_mut().clear();
                                sig_buy.borrow_mut().clear();
                            }
                        });
                        upgrades_box.append(&btn);
                    }
                }

                for (idx, def) in GENERATORS.iter().enumerate() {
                    let (_, btn, name_lbl, owned_lbl, cost_lbl) = &gen_rows_for_refresh[idx];
                    let price = g.generator_cost(def);
                    let owned = g.owned_count(def.id);
                    let each = g.generator_cps_each(def);
                    name_lbl.set_text(&format!("{} · +{}/s", def.name, format_rate(each)));
                    owned_lbl.set_text(&owned.to_string());
                    cost_lbl.set_text(&format_capers(price));
                    btn.set_sensitive(g.capers >= price);
                }

                footer_stats.set_text(&format!(
                    "{} squishes · {}/{} badges",
                    g.total_clicks,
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
            let refresh_buy = refresh.clone();
            btn.connect_clicked(move |_| {
                let bought = {
                    let mut g = game_buy.borrow_mut();
                    let ok = g.buy_generator(gen_id);
                    if ok {
                        caper_client::voice::play_squishy_sound(
                            caper_client::squishy::SquishySound::Boing,
                            g.owned_count(gen_id),
                        );
                        save(&g);
                    }
                    ok
                };
                if bought {
                    refresh_buy();
                }
            });
        }
    }

    {
        let game_gold = game.clone();
        let banner_gold = banner_text.clone();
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
                    save(&g);
                }
                res
            };
            if let Some((msg, _)) = outcome {
                *banner_gold.borrow_mut() = msg;
                refresh_gold();
            }
        });
    }

    let squishy_area = {
        let game_sq = game.clone();
        let banner_sq = banner_text.clone();
        let earned_sq = earned_text.clone();
        let refresh_sq = refresh.clone();
        crate::squishy::build_squishy_area_interactive(
            200,
            on_report,
            Rc::new(move |flung| {
                let (earned, unlocked) = game_sq.borrow_mut().squish(flung);
                *earned_sq.borrow_mut() = if flung {
                    format!("+{} FLING!", format_capers(earned))
                } else {
                    format!("+{}", format_capers(earned))
                };
                if let Some(ach) = unlocked.last() {
                    *banner_sq.borrow_mut() = format!("Badge unlocked: {}!", ach.name);
                }
                refresh_sq();
            }),
        )
    };
    root.append(&squishy_area);
    root.append(&earned_label);
    root.append(&upgrades_heading);
    root.append(&upgrades_box);
    root.append(&generators_heading);
    root.append(&generators_box);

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
        let banner_r = banner_text.clone();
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
                    save(&g);
                }
                *banner_r.borrow_mut() = "Jar rinsed clean. Fresh brine!".into();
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
    {
        let win_weak = window.downgrade();
        let game_tick = game.clone();
        let banner_tick = banner_text.clone();
        let refresh_tick = refresh.clone();
        let ticks = ticks.clone();
        glib::timeout_add_local(Duration::from_millis(100), move || {
            if win_weak.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            let unlocked = game_tick.borrow_mut().tick(0.1);
            if let Some(ach) = unlocked.last() {
                *banner_tick.borrow_mut() = format!("Badge unlocked: {}!", ach.name);
            }
            let count = ticks.get().wrapping_add(1);
            ticks.set(count);
            if count.is_multiple_of(20) {
                save(&game_tick.borrow());
            }
            refresh_tick();
            glib::ControlFlow::Continue
        });
    }

    {
        let game_close = game;
        window.connect_close_request(move |_| {
            save(&game_close.borrow());
            glib::Propagation::Proceed
        });
    }

    window.present();
}
