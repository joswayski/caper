//! Interactive Squishy Caper loading widget for GTK 4 (Cairo vector drawing +
//! `caper_client::squishy` spring physics).

use caper_client::squishy::{
    BODY_SEGMENTS, BODY_START, LEFT_CHEEK, LEFT_EYE, MOUTH, Mood, ParticleKind, Point, RIGHT_CHEEK,
    RIGHT_EYE, SHINE_CUBIC, SHINE_START, SquishBatcher, SquishyCaper, TOP_SHINE_CUBIC,
    TOP_SHINE_START,
};
use gtk::{cairo, gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

const CANVAS_SIZE: i32 = 164;

/// Builds an interactive Squishy Caper GTK4 canvas (drag, stretch, fling, hover
/// gaze, keyboard Space/Enter poke, subtle procedural sounds, and batched squish
/// reporting). Frame ticks only run while the widget is mapped & visible, and
/// pending squishes flush automatically on idle or unmap.
pub fn build_squishy_area(size: i32, on_report: Rc<dyn Fn(u32, u32)>) -> gtk::DrawingArea {
    let (area, _engine) = build_squishy_area_with_caption(size, None, on_report, None);
    area
}

/// Interactive Squishy Caper canvas with an extra per-squish callback (`flung`)
/// used by the hidden Caper Clicker minigame.
pub fn build_squishy_area_interactive(
    size: i32,
    on_report: Rc<dyn Fn(u32, u32)>,
    on_squish: Rc<dyn Fn(bool, f64)>,
) -> gtk::DrawingArea {
    let (area, _engine) = build_squishy_area_with_caption(size, None, on_report, Some(on_squish));
    area
}

fn build_squishy_area_with_caption(
    size: i32,
    sub: Option<gtk::Label>,
    on_report: Rc<dyn Fn(u32, u32)>,
    on_squish: Option<Rc<dyn Fn(bool, f64)>>,
) -> (gtk::DrawingArea, Rc<RefCell<SquishyCaper>>) {
    // The captioned caper is the loading page's, which keeps playing.
    let engine = Rc::new(RefCell::new(if sub.is_some() {
        SquishyCaper::loading(!crate::images::motion())
    } else {
        SquishyCaper::new(!crate::images::motion())
    }));
    let batcher = Rc::new(RefCell::new(SquishBatcher::default()));
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .halign(gtk::Align::Center)
        .focusable(true)
        .build();
    area.set_cursor_from_name(Some("grab"));

    // Draw callback
    let draw_engine = engine.clone();
    area.set_draw_func(move |_area, cr, width, height| {
        let state = draw_engine.borrow();
        draw_caper(cr, width as f64, height as f64, &state);
    });

    // Drag / press / release interaction
    // Frame-clock tick callback: runs only while the squishy is mapped, the
    // window is active and it is animating (or reduced motion is off),
    // stopping when idle, hidden or unfocused so the display frame clock does
    // not wake at 60-144 Hz.
    let last_frame = Rc::new(Cell::new(0_i64));
    let drawn_at_rest = Rc::new(Cell::new(false));
    let tick_active = Rc::new(Cell::new(false));
    let ensure_tick: Rc<dyn Fn()> = {
        let area_weak = area.downgrade();
        let tick_engine = engine.clone();
        let tick_batch = batcher.clone();
        let tick_report = on_report.clone();
        let last_frame = last_frame.clone();
        let drawn_at_rest = drawn_at_rest.clone();
        let tick_active = tick_active.clone();
        let sub = sub.clone();
        Rc::new(move || {
            let Some(area_ref) = area_weak.upgrade() else {
                return;
            };
            if tick_active.replace(true) {
                return;
            }
            let tick_engine = tick_engine.clone();
            let tick_batch = tick_batch.clone();
            let tick_report = tick_report.clone();
            let last_frame = last_frame.clone();
            let drawn_at_rest = drawn_at_rest.clone();
            let tick_active = tick_active.clone();
            let sub = sub.clone();
            area_ref.add_tick_callback(move |widget, clock| {
                // GTK keeps ticking a realized widget after it unmaps (the
                // loading page and empty states once the conversation shows);
                // `connect_map` re-arms it.
                let active = widget.is_mapped()
                    && widget
                        .root()
                        .and_downcast::<gtk::Window>()
                        .is_none_or(|w| w.is_active());
                if !active {
                    last_frame.set(0);
                    tick_active.set(false);
                    return glib::ControlFlow::Break;
                }
                let now = clock.frame_time();
                let prev = last_frame.replace(now);
                let dt = if prev == 0 {
                    1.0 / 60.0
                } else {
                    ((now - prev).max(0) as f64 / 1_000_000.0) as f32
                };
                let mut state = tick_engine.borrow_mut();
                state.set_reduced_motion(!crate::images::motion());
                if state.is_idle_at_rest() {
                    drop(state);
                    if let Some((squishes, flings)) = tick_batch.borrow_mut().take() {
                        tick_report(squishes, flings);
                    }
                    if !drawn_at_rest.replace(true) {
                        widget.queue_draw();
                    }
                    last_frame.set(0);
                    tick_active.set(false);
                    return glib::ControlFlow::Break;
                }
                drawn_at_rest.set(false);
                state.step(dt);
                if let Some(sub_ref) = &sub {
                    if let Some(caption) = state.sub_caption() {
                        if sub_ref.text().as_str() != caption {
                            sub_ref.set_text(&caption);
                        }
                        sub_ref.set_opacity(1.0);
                    } else {
                        if sub_ref.text().as_str() != "psst — squish me" {
                            sub_ref.set_text("psst — squish me");
                        }
                        sub_ref.set_opacity(f64::from(state.hint_opacity()));
                    }
                }
                drop(state);
                if let Some((squishes, flings)) = tick_batch.borrow_mut().tick(dt) {
                    tick_report(squishes, flings);
                }
                widget.queue_draw();
                glib::ControlFlow::Continue
            });
        })
    };

    let drag = gtk::GestureDrag::new();
    let drag_origin = Rc::new(Cell::new((0.0_f64, 0.0_f64)));

    {
        let eng = engine.clone();
        let origin = drag_origin.clone();
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        drag.connect_drag_begin(move |_, x, y| {
            origin.set((x, y));
            let (nx, ny) = to_normalized(x, y, area_ref.width(), area_ref.height());
            let mut state = eng.borrow_mut();
            state.press(nx, ny);
            caper_client::voice::play_squishy_sound(
                caper_client::squishy::SquishySound::Squish,
                state.pokes,
            );
            drop(state);
            area_ref.set_cursor_from_name(Some("grabbing"));
            area_ref.queue_draw();
            wake();
        });
    }
    {
        let eng = engine.clone();
        let origin = drag_origin.clone();
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        drag.connect_drag_update(move |_, ox, oy| {
            let (sx, sy) = origin.get();
            let (nx, ny) = to_normalized(sx + ox, sy + oy, area_ref.width(), area_ref.height());
            eng.borrow_mut().move_pointer(nx, ny);
            wake();
        });
    }
    {
        let eng = engine.clone();
        let batch = batcher.clone();
        let report = on_report.clone();
        let squish_cb = on_squish.clone();
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        drag.connect_drag_end(move |_, _, _| {
            let mut state = eng.borrow_mut();
            let was_pressed = state.pressed;
            let flung = state.release();
            let power = f64::from(state.last_power);
            // A squish counts when it is let go, so a press-and-drag is one squish.
            let flush = if was_pressed {
                batch.borrow_mut().record(1, u32::from(flung))
            } else {
                None
            };
            if was_pressed {
                caper_client::voice::play_squishy_sound(
                    caper_client::squishy::SquishySound::for_release(state.mood),
                    state.pokes,
                );
            }
            drop(state);
            if was_pressed && let Some(cb) = &squish_cb {
                cb(flung, power);
            }
            if let Some((squishes, flings)) = flush {
                report(squishes, flings);
            }
            area_ref.set_cursor_from_name(Some("grab"));
            area_ref.queue_draw();
            wake();
        });
    }
    {
        let eng = engine.clone();
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        drag.connect_cancel(move |_, _| {
            let mut state = eng.borrow_mut();
            if state.pressed {
                state.release();
            }
            drop(state);
            area_ref.set_cursor_from_name(Some("grab"));
            area_ref.queue_draw();
            wake();
        });
    }
    area.add_controller(drag);

    // Hover eye-tracking
    let motion = gtk::EventControllerMotion::new();
    {
        let eng = engine.clone();
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        motion.connect_motion(move |_, x, y| {
            let (nx, ny) = to_normalized(x, y, area_ref.width(), area_ref.height());
            eng.borrow_mut().move_pointer(nx, ny);
            wake();
        });
    }
    {
        let eng = engine.clone();
        let wake = ensure_tick.clone();
        motion.connect_leave(move |_| {
            eng.borrow_mut().leave_pointer();
            wake();
        });
    }
    area.add_controller(motion);

    // Keyboard Space/Enter poke
    let keys = gtk::EventControllerKey::new();
    {
        let eng = engine.clone();
        let batch = batcher.clone();
        let report = on_report.clone();
        let squish_cb = on_squish;
        let area_ref = area.clone();
        let wake = ensure_tick.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            if matches!(key, gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter) {
                let mut state = eng.borrow_mut();
                let flung = mods.contains(gdk::ModifierType::SHIFT_MASK);
                state.poke(flung);
                let flush = batch
                    .borrow_mut()
                    .record(1, u32::from(state.mood == Mood::Dizzy));
                caper_client::voice::play_squishy_sound(
                    caper_client::squishy::SquishySound::for_release(state.mood),
                    state.pokes,
                );
                drop(state);
                if let Some(cb) = &squish_cb {
                    // A key press is a tap.
                    cb(flung, 0.0);
                }
                if let Some((squishes, flings)) = flush {
                    report(squishes, flings);
                }
                area_ref.queue_draw();
                wake();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    area.add_controller(keys);

    // Re-arm the tick callback when the widget maps or its host window regains focus,
    // disconnecting the window signal on unmap so popovers do not leak handlers.
    type ActiveSignal = Rc<Cell<Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>>>;
    let active_signal: ActiveSignal = Rc::new(Cell::new(None));
    {
        let wake = ensure_tick.clone();
        let active_signal = active_signal.clone();
        area.connect_map(move |widget| {
            if let Some((old_window, id)) = active_signal.take()
                && let Some(window) = old_window.upgrade()
            {
                window.disconnect(id);
            }
            if let Some(window) = widget.root().and_downcast::<gtk::Window>() {
                let wake_focus = wake.clone();
                let id = window.connect_is_active_notify(move |w| {
                    if w.is_active() {
                        wake_focus();
                    }
                });
                active_signal.set(Some((window.downgrade(), id)));
            }
            wake();
        });
    }
    ensure_tick();

    // Flush any pending squishes and disconnect the host window signal on unmap.
    {
        let unmap_batch = batcher;
        let unmap_report = on_report;
        let unmap_signal = active_signal;
        area.connect_unmap(move |_| {
            if let Some((old_window, id)) = unmap_signal.take()
                && let Some(window) = old_window.upgrade()
            {
                window.disconnect(id);
            }
            if let Some((squishes, flings)) = unmap_batch.borrow_mut().take() {
                unmap_report(squishes, flings);
            }
        });
    }

    (area, engine)
}

/// Builds the centered loading screen containing the Wordmark, the interactive
/// Squishy Caper canvas, "Loading your spaces…", and a subtle delayed hint/quip.
pub fn build_loading_page(on_report: Rc<dyn Fn(u32, u32)>) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
    page.set_halign(gtk::Align::Center);
    page.set_valign(gtk::Align::Center);

    if let Some(texture) = crate::images::wordmark(132, 35) {
        let mark = gtk::Picture::for_paintable(&texture);
        mark.set_size_request(132, 35);
        mark.set_can_shrink(true);
        mark.set_content_fit(gtk::ContentFit::ScaleDown);
        mark.set_alternative_text(Some("Caper"));
        mark.set_halign(gtk::Align::Center);
        page.append(&mark);
    }

    let status = crate::ui::label("Loading your spaces…", &["muted"]);
    status.set_halign(gtk::Align::Center);

    let sub = crate::ui::label("psst — squish me", &["muted", "small"]);
    sub.set_halign(gtk::Align::Center);
    sub.set_opacity(0.0);

    let (area, _engine) =
        build_squishy_area_with_caption(CANVAS_SIZE, Some(sub.clone()), on_report, None);

    page.append(&area);
    page.append(&status);
    page.append(&sub);
    page
}

fn to_normalized(x: f64, y: f64, width: i32, height: i32) -> (f32, f32) {
    let w = (width.max(1)) as f64;
    let h = (height.max(1)) as f64;
    let scale = w.min(h) / 200.0;
    let cx = w / 2.0;
    let cy = h / 2.0 + 4.0 * scale;
    let radius = (52.0 * scale).max(1.0);
    (((x - cx) / radius) as f32, ((y - cy) / radius) as f32)
}

fn draw_caper(cr: &cairo::Context, width: f64, height: f64, state: &SquishyCaper) {
    let scale = width.min(height) / 200.0;
    let cx = width / 2.0;
    let cy = height / 2.0 + 4.0 * scale;
    let radius = 52.0 * scale;

    let map_body = |pt: Point| -> (f64, f64) {
        let d = state.deform(pt, 0.0);
        (cx + f64::from(d.x) * radius, cy + f64::from(d.y) * radius)
    };
    let map_face = |pt: Point, ex: f32, ey: f32| -> (f64, f64) {
        let d = state.deform(
            Point {
                x: pt.x + ex,
                y: pt.y + ey,
            },
            0.09,
        );
        (cx + f64::from(d.x) * radius, cy + f64::from(d.y) * radius)
    };

    // 1. Soft ground shadow
    let total_squish = f64::from(state.total_squish());
    let hop = f64::from(state.hop_y);
    let shadow_rx = (44.0 + total_squish * 14.0) * (1.0 + hop * 0.85);
    let shadow_rx = shadow_rx.max(20.0) * scale;
    let shadow_ry = ((8.5 + total_squish * 2.0) * (1.0 + hop * 0.65)).max(4.0) * scale;
    let shadow_cx = cx + f64::from(state.pull_x) * radius * 0.24;
    let shadow_cy = cy + 54.0 * scale;
    let shadow_alpha = (0.28 + hop * 0.4).max(0.10);
    let _ = cr.save();
    cr.translate(shadow_cx, shadow_cy);
    cr.scale(shadow_rx, shadow_ry);
    cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
    cr.set_source_rgba(0.0, 0.0, 0.0, shadow_alpha);
    let _ = cr.fill();
    let _ = cr.restore();

    // 2. Malleable Caper body
    let (sx, sy) = map_body(BODY_START);
    cr.move_to(sx, sy);
    for seg in BODY_SEGMENTS {
        let (c1x, c1y) = map_body(seg.c1);
        let (c2x, c2y) = map_body(seg.c2);
        let (tx, ty) = map_body(seg.to);
        cr.curve_to(c1x, c1y, c2x, c2y, tx, ty);
    }
    cr.close_path();
    cr.set_source_rgb(99.0 / 255.0, 142.0 / 255.0, 70.0 / 255.0);
    let _ = cr.fill_preserve();
    cr.set_source_rgb(55.0 / 255.0, 84.0 / 255.0, 38.0 / 255.0);
    cr.set_line_width(1.5 * scale);
    cr.set_line_join(cairo::LineJoin::Round);
    let _ = cr.stroke();

    // 3. Soft highlights
    cr.set_line_cap(cairo::LineCap::Round);
    let (ts_x, ts_y) = map_body(TOP_SHINE_START);
    let (tc1x, tc1y) = map_body(TOP_SHINE_CUBIC.c1);
    let (tc2x, tc2y) = map_body(TOP_SHINE_CUBIC.c2);
    let (ttx, tty) = map_body(TOP_SHINE_CUBIC.to);
    cr.move_to(ts_x, ts_y);
    cr.curve_to(tc1x, tc1y, tc2x, tc2y, ttx, tty);
    cr.set_source_rgba(122.0 / 255.0, 168.0 / 255.0, 92.0 / 255.0, 0.55);
    cr.set_line_width(4.2 * scale);
    let _ = cr.stroke();

    let (ss_x, ss_y) = map_body(SHINE_START);
    let (sc1x, sc1y) = map_body(SHINE_CUBIC.c1);
    let (sc2x, sc2y) = map_body(SHINE_CUBIC.c2);
    let (stx, sty) = map_body(SHINE_CUBIC.to);
    cr.move_to(ss_x, ss_y);
    cr.curve_to(sc1x, sc1y, sc2x, sc2y, stx, sty);
    cr.set_source_rgba(192.0 / 255.0, 224.0 / 255.0, 168.0 / 255.0, 0.42);
    cr.set_line_width(3.1 * scale);
    let _ = cr.stroke();

    // 4. Face
    let tilt = f64::from(state.spin) - 16.0 * PI / 180.0;
    let gaze_x = state.look_x * 0.165;
    let gaze_y = state.look_y * 0.115;
    let left_eye = map_face(LEFT_EYE, gaze_x, gaze_y);
    let right_eye = map_face(RIGHT_EYE, gaze_x, gaze_y);
    let mouth = map_face(MOUTH, gaze_x * 0.52, gaze_y * 0.42);

    let blush_alpha = f64::from(state.blush_opacity());
    if blush_alpha > 0.02 {
        for cheek in [
            map_face(LEFT_CHEEK, gaze_x * 0.3, gaze_y * 0.25),
            map_face(RIGHT_CHEEK, gaze_x * 0.3, gaze_y * 0.25),
        ] {
            let _ = cr.save();
            cr.translate(cheek.0, cheek.1);
            cr.rotate(tilt);
            cr.scale(6.4 * scale, 4.0 * scale);
            cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
            cr.set_source_rgba(234.0 / 255.0, 131.0 / 255.0, 131.0 / 255.0, blush_alpha);
            let _ = cr.fill();
            let _ = cr.restore();
        }
    }

    let is_blinking = state.mood == Mood::Idle && state.blink_progress > 0.35;
    let eye_scale_y = if is_blinking {
        (1.0 - f64::from(state.blink_progress) * 0.9).max(0.14)
    } else {
        1.0
    };

    if state.mood == Mood::Cool {
        cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);
        cr.set_line_width(2.3 * scale);
        cr.move_to(left_eye.0, left_eye.1);
        cr.line_to(right_eye.0, right_eye.1);
        let _ = cr.stroke();
    }

    let dizzy_recover = f64::from(state.dizzy_recovery());
    draw_eye(
        cr,
        left_eye,
        state.mood,
        true,
        scale,
        eye_scale_y,
        f64::from(state.elapsed),
        f64::from(state.dizzy_spin),
        dizzy_recover,
        tilt,
    );
    draw_eye(
        cr,
        right_eye,
        state.mood,
        false,
        scale,
        eye_scale_y,
        f64::from(state.elapsed),
        f64::from(state.dizzy_spin),
        dizzy_recover,
        tilt,
    );
    draw_mouth(cr, mouth, state.mood, scale, tilt, dizzy_recover);

    // 5. Floating particles
    for p in &state.particles {
        let life = (1.0 - f64::from(p.age / p.max_age)).clamp(0.0, 1.0);
        let px = cx + f64::from(p.x) * radius;
        let py = cy + f64::from(p.y) * radius;
        let r = f64::from(p.size) * radius * (0.65 + 0.5 * (life * PI).sin());
        let _ = cr.save();
        cr.translate(px, py);
        cr.rotate(f64::from(p.rotation));
        match p.kind {
            ParticleKind::Bubble => {
                cr.arc(0.0, 0.0, r, 0.0, 2.0 * PI);
                cr.set_source_rgba(122.0 / 255.0, 168.0 / 255.0, 92.0 / 255.0, life * 0.85);
                let _ = cr.fill();
            }
            ParticleKind::Star => {
                for i in 0..8 {
                    let rad = if i % 2 == 0 { r * 1.15 } else { r * 0.48 };
                    let a = f64::from(i) * PI / 4.0 - PI / 2.0;
                    if i == 0 {
                        cr.move_to(a.cos() * rad, a.sin() * rad);
                    } else {
                        cr.line_to(a.cos() * rad, a.sin() * rad);
                    }
                }
                cr.close_path();
                cr.set_source_rgba(226.0 / 255.0, 195.0 / 255.0, 107.0 / 255.0, life);
                let _ = cr.fill();
            }
            ParticleKind::Heart => {
                cr.move_to(0.0, r * 0.75);
                cr.curve_to(-r * 1.2, 0.0, -r * 0.85, -r * 0.95, 0.0, -r * 0.25);
                cr.curve_to(r * 0.85, -r * 0.95, r * 1.2, 0.0, 0.0, r * 0.75);
                cr.close_path();
                cr.set_source_rgba(235.0 / 255.0, 128.0 / 255.0, 144.0 / 255.0, life);
                let _ = cr.fill();
            }
        }
        let _ = cr.restore();
    }

    // 6. Floating callout text
    if let Some(c) = &state.callout {
        let progress = f64::from(c.age / c.max_age).clamp(0.0, 1.0);
        let alpha = (1.0 - progress.powf(1.8)).clamp(0.0, 1.0);
        let _ = cr.save();
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(13.0 * scale);
        if let Ok(ext) = cr.text_extents(c.text) {
            let tx = cx + f64::from(c.x) * radius - ext.width() / 2.0;
            let ty = cy + f64::from(c.y) * radius - progress * 24.0 * scale;
            cr.set_source_rgba(0.95, 0.95, 0.96, alpha);
            cr.move_to(tx, ty);
            let _ = cr.show_text(c.text);
        }
        let _ = cr.restore();
    }
}

fn smoothstep_unit(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[allow(clippy::too_many_arguments)]
fn draw_eye(
    cr: &cairo::Context,
    pt: (f64, f64),
    mood: Mood,
    is_left: bool,
    scale: f64,
    eye_scale_y: f64,
    elapsed: f64,
    dizzy_spin: f64,
    dizzy_recover: f64,
    tilt: f64,
) {
    let _ = cr.save();
    cr.translate(pt.0, pt.1);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);

    match mood {
        Mood::Squished => {
            cr.rotate(tilt);
            cr.set_line_width(3.2 * scale);
            let dir = if is_left { 1.0 } else { -1.0 };
            cr.move_to(-4.5 * dir * scale, -3.8 * scale);
            cr.line_to(3.2 * dir * scale, 0.0);
            cr.line_to(-4.5 * dir * scale, 3.8 * scale);
            let _ = cr.stroke();
        }
        Mood::Happy => {
            cr.rotate(tilt);
            cr.set_line_width(3.2 * scale);
            cr.move_to(-4.8 * scale, 1.5 * scale);
            cr.curve_to(
                -1.6 * scale,
                -3.2 * scale,
                1.6 * scale,
                -3.2 * scale,
                4.8 * scale,
                1.5 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Stretched => {
            cr.arc(0.0, 0.0, 5.4 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.set_source_rgb(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0);
            cr.arc(-1.7 * scale, -1.8 * scale, 1.8 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Mood::Dizzy => {
            let spiral_alpha = 1.0 - smoothstep_unit(dizzy_recover / 0.82);
            let spiral_scale = 1.0 - 0.35 * dizzy_recover;
            if spiral_alpha > 0.01 {
                let _ = cr.save();
                cr.rotate(dizzy_spin * if is_left { 1.0 } else { -1.0 });
                cr.scale(spiral_scale, spiral_scale);
                cr.set_source_rgba(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0, spiral_alpha);
                cr.set_line_width(2.2 * scale);
                let steps = 20;
                for i in 0..=steps {
                    let t = f64::from(i) / f64::from(steps);
                    let a = t * PI * 3.8;
                    let r = t * 5.0 * scale;
                    if i == 0 {
                        cr.move_to(a.cos() * r, a.sin() * r);
                    } else {
                        cr.line_to(a.cos() * r, a.sin() * r);
                    }
                }
                let _ = cr.stroke();
                let _ = cr.restore();
            }
            let normal_alpha = smoothstep_unit((dizzy_recover - 0.22) / 0.78);
            if normal_alpha > 0.01 {
                let _ = cr.save();
                cr.rotate(tilt);
                cr.set_source_rgba(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0, normal_alpha);
                cr.scale(4.4 * scale, 4.4 * (0.45 + 0.55 * normal_alpha) * scale);
                cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
                let _ = cr.fill();
                let _ = cr.restore();
            }
        }
        Mood::Yay => {
            cr.rotate(tilt);
            cr.arc(0.0, 0.2 * scale, 5.8 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.set_source_rgb(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0);
            cr.arc(-1.9 * scale, -1.8 * scale, 2.0 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(1.9 * scale, 1.7 * scale, 1.0 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Mood::Cool => {
            cr.rotate(tilt);
            cr.move_to(-6.4 * scale, -3.2 * scale);
            cr.line_to(6.4 * scale, -3.2 * scale);
            cr.curve_to(
                6.4 * scale,
                2.4 * scale,
                4.2 * scale,
                4.6 * scale,
                0.0,
                4.6 * scale,
            );
            cr.curve_to(
                -4.2 * scale,
                4.6 * scale,
                -6.4 * scale,
                2.4 * scale,
                -6.4 * scale,
                -3.2 * scale,
            );
            cr.close_path();
            let _ = cr.fill();
            cr.set_source_rgb(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0);
            cr.move_to(-4.2 * scale, -1.8 * scale);
            cr.line_to(-2.4 * scale, -1.8 * scale);
            cr.line_to(-3.6 * scale, 1.6 * scale);
            cr.line_to(-4.8 * scale, 1.6 * scale);
            cr.close_path();
            let _ = cr.fill();
        }
        Mood::Blep | Mood::Wink => {
            if is_left {
                cr.arc(0.0, 0.0, 5.0 * scale, 0.0, 2.0 * PI);
                let _ = cr.fill();
                cr.set_source_rgb(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0);
                cr.arc(-1.4 * scale, -1.5 * scale, 1.5 * scale, 0.0, 2.0 * PI);
                let _ = cr.fill();
            } else {
                cr.rotate(tilt);
                cr.set_line_width(3.2 * scale);
                cr.move_to(-4.5 * scale, 0.5 * scale);
                cr.curve_to(
                    -1.5 * scale,
                    -2.8 * scale,
                    1.5 * scale,
                    -2.8 * scale,
                    4.5 * scale,
                    0.5 * scale,
                );
                let _ = cr.stroke();
            }
        }
        Mood::Worried => {
            cr.rotate(tilt);
            cr.arc(0.0, 0.8 * scale, 3.6 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.set_line_width(2.3 * scale);
            if is_left {
                cr.move_to(-5.0 * scale, -4.5 * scale);
                cr.line_to(3.5 * scale, -6.8 * scale);
            } else {
                cr.move_to(-3.5 * scale, -6.8 * scale);
                cr.line_to(5.0 * scale, -4.5 * scale);
            }
            let _ = cr.stroke();
        }
        Mood::Love => {
            cr.rotate(tilt);
            let r = 5.6 * scale;
            cr.move_to(0.0, 0.4 * scale + r * 0.75);
            cr.curve_to(
                -r * 1.2,
                0.4 * scale,
                -r * 0.85,
                0.4 * scale - r * 0.95,
                0.0,
                0.4 * scale - r * 0.25,
            );
            cr.curve_to(
                r * 0.85,
                0.4 * scale - r * 0.95,
                r * 1.2,
                0.4 * scale,
                0.0,
                0.4 * scale + r * 0.75,
            );
            cr.close_path();
            cr.set_source_rgb(235.0 / 255.0, 128.0 / 255.0, 144.0 / 255.0);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);
            cr.set_line_width(1.2 * scale);
            let _ = cr.stroke();
        }
        Mood::Starry => {
            cr.rotate(tilt + (elapsed * 8.0).sin() * 10.0 * PI / 180.0);
            for i in 0..8 {
                let rad = if i % 2 == 0 { 6.2 * scale } else { 2.7 * scale };
                let a = f64::from(i) * PI / 4.0 - PI / 2.0;
                if i == 0 {
                    cr.move_to(a.cos() * rad, a.sin() * rad);
                } else {
                    cr.line_to(a.cos() * rad, a.sin() * rad);
                }
            }
            cr.close_path();
            cr.set_source_rgb(226.0 / 255.0, 195.0 / 255.0, 107.0 / 255.0);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);
            cr.set_line_width(1.2 * scale);
            let _ = cr.stroke();
        }
        Mood::Smug => {
            cr.rotate(tilt);
            cr.move_to(-4.8 * scale, -1.2 * scale);
            cr.line_to(4.8 * scale, -1.2 * scale);
            cr.arc(0.0, -1.2 * scale, 4.6 * scale, 0.0, PI);
            cr.close_path();
            let _ = cr.fill();
            cr.set_line_width(2.3 * scale);
            cr.move_to(-5.4 * scale, -1.4 * scale);
            cr.line_to(5.4 * scale, -1.4 * scale);
            let _ = cr.stroke();
        }
        Mood::Shy => {
            cr.rotate(tilt);
            cr.set_line_width(3.2 * scale);
            cr.move_to(-4.2 * scale, -0.8 * scale);
            cr.curve_to(
                -1.4 * scale,
                2.8 * scale,
                1.4 * scale,
                2.8 * scale,
                4.2 * scale,
                -0.8 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Giggle => {
            cr.rotate(tilt);
            cr.set_line_width(3.2 * scale);
            let dir = if is_left { 1.0 } else { -1.0 };
            cr.move_to(-4.6 * dir * scale, -3.2 * scale);
            cr.line_to(3.2 * dir * scale, 0.4 * scale);
            cr.line_to(-4.6 * dir * scale, 3.8 * scale);
            let _ = cr.stroke();
        }
        Mood::Surprised => {
            cr.rotate(tilt);
            cr.arc(0.0, 0.6 * scale, 5.2 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.set_source_rgb(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0);
            cr.arc(-1.6 * scale, -1.1 * scale, 1.9 * scale, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);
            cr.set_line_width(2.3 * scale);
            cr.move_to(-4.4 * scale, -6.6 * scale);
            cr.curve_to(
                -1.5 * scale,
                -9.0 * scale,
                1.5 * scale,
                -9.0 * scale,
                4.4 * scale,
                -6.6 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Sleepy => {
            cr.rotate(tilt);
            cr.set_line_width(2.3 * scale);
            cr.move_to(-4.6 * scale, 0.2 * scale);
            cr.curve_to(
                -1.5 * scale,
                3.8 * scale,
                1.5 * scale,
                3.8 * scale,
                4.6 * scale,
                0.2 * scale,
            );
            let _ = cr.stroke();
            cr.move_to(-4.4 * scale, -2.6 * scale);
            cr.line_to(4.4 * scale, -2.6 * scale);
            let _ = cr.stroke();
        }
        Mood::Idle => {
            cr.rotate(tilt);
            cr.scale(4.4 * scale, 4.4 * eye_scale_y * scale);
            cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
    }
    let _ = cr.restore();
}

fn draw_mouth(
    cr: &cairo::Context,
    pt: (f64, f64),
    mood: Mood,
    scale: f64,
    tilt: f64,
    dizzy_recover: f64,
) {
    let _ = cr.save();
    cr.translate(pt.0, pt.1);
    cr.rotate(tilt);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);

    match mood {
        Mood::Squished => {
            cr.scale(3.1 * scale, 2.4 * scale);
            cr.arc(0.0, 0.4, 1.0, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Mood::Stretched => {
            cr.scale(4.2 * scale, 5.4 * scale);
            cr.arc(0.0, 0.3, 1.0, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Mood::Happy | Mood::Love | Mood::Starry => {
            cr.set_line_width(3.2 * scale);
            cr.move_to(-7.5 * scale, -1.2 * scale);
            cr.curve_to(
                -2.5 * scale,
                5.5 * scale,
                2.5 * scale,
                5.5 * scale,
                7.5 * scale,
                -1.2 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Blep => {
            cr.set_line_width(3.0 * scale);
            cr.move_to(-6.5 * scale, -0.5 * scale);
            cr.curve_to(
                -2.0 * scale,
                3.0 * scale,
                2.0 * scale,
                3.0 * scale,
                6.5 * scale,
                -0.5 * scale,
            );
            let _ = cr.stroke();

            cr.move_to(-2.6 * scale, 1.8 * scale);
            cr.curve_to(
                -3.2 * scale,
                8.8 * scale,
                3.8 * scale,
                8.8 * scale,
                3.2 * scale,
                1.8 * scale,
            );
            cr.close_path();
            cr.set_source_rgb(232.0 / 255.0, 114.0 / 255.0, 130.0 / 255.0);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(22.0 / 255.0, 33.0 / 255.0, 17.0 / 255.0);
            cr.set_line_width(1.8 * scale);
            let _ = cr.stroke();
        }
        Mood::Dizzy => {
            cr.set_line_width(lerp_f64(2.3, 3.2, dizzy_recover) * scale);
            cr.move_to(
                lerp_f64(-7.5, -6.4, dizzy_recover) * scale,
                lerp_f64(1.0, -0.4, dizzy_recover) * scale,
            );
            cr.curve_to(
                lerp_f64(-5.0, -4.2, dizzy_recover) * scale,
                lerp_f64(-2.2, 1.6, dizzy_recover) * scale,
                lerp_f64(-2.5, -2.1, dizzy_recover) * scale,
                lerp_f64(-2.2, 2.55, dizzy_recover) * scale,
                0.0,
                lerp_f64(1.0, 2.425, dizzy_recover) * scale,
            );
            cr.curve_to(
                lerp_f64(2.5, 2.1, dizzy_recover) * scale,
                lerp_f64(4.2, 2.3, dizzy_recover) * scale,
                lerp_f64(5.0, 4.2, dizzy_recover) * scale,
                lerp_f64(4.2, 1.1, dizzy_recover) * scale,
                lerp_f64(7.5, 6.4, dizzy_recover) * scale,
                lerp_f64(1.0, -1.2, dizzy_recover) * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Worried => {
            cr.set_line_width(2.3 * scale);
            cr.move_to(-5.5 * scale, 3.2 * scale);
            cr.curve_to(
                -1.8 * scale,
                -scale,
                1.8 * scale,
                -scale,
                5.5 * scale,
                3.2 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Yay => {
            cr.move_to(-7.8 * scale, -1.6 * scale);
            cr.line_to(7.8 * scale, -1.6 * scale);
            cr.curve_to(
                3.6 * scale,
                10.8 * scale,
                -3.6 * scale,
                10.8 * scale,
                -7.8 * scale,
                -1.6 * scale,
            );
            cr.close_path();
            let _ = cr.fill();
            let _ = cr.save();
            cr.translate(0.0, 3.6 * scale);
            cr.scale(3.2 * scale, 1.6 * scale);
            cr.arc(0.0, 0.0, 1.0, 0.0, 2.0 * PI);
            let _ = cr.restore();
            cr.set_source_rgb(232.0 / 255.0, 114.0 / 255.0, 130.0 / 255.0);
            let _ = cr.fill();
        }
        Mood::Wink => {
            cr.move_to(-6.6 * scale, -1.2 * scale);
            cr.line_to(7.2 * scale, -2.6 * scale);
            cr.curve_to(
                4.8 * scale,
                8.0 * scale,
                -2.4 * scale,
                8.0 * scale,
                -6.6 * scale,
                -1.2 * scale,
            );
            cr.close_path();
            let _ = cr.fill();
        }
        Mood::Smug | Mood::Cool => {
            cr.set_line_width(3.2 * scale);
            cr.move_to(-5.5 * scale, 1.6 * scale);
            cr.curve_to(
                -scale,
                3.6 * scale,
                3.2 * scale,
                2.4 * scale,
                6.8 * scale,
                -2.2 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Shy => {
            cr.set_line_width(2.3 * scale);
            cr.move_to(-5.4 * scale, 0.4 * scale);
            cr.curve_to(
                -3.6 * scale,
                3.6 * scale,
                -1.8 * scale,
                3.6 * scale,
                0.0,
                0.6 * scale,
            );
            cr.curve_to(
                1.8 * scale,
                3.6 * scale,
                3.6 * scale,
                3.6 * scale,
                5.4 * scale,
                0.4 * scale,
            );
            let _ = cr.stroke();
        }
        Mood::Giggle => {
            cr.move_to(-7.2 * scale, -1.2 * scale);
            cr.line_to(7.2 * scale, -1.2 * scale);
            cr.curve_to(
                3.5 * scale,
                8.2 * scale,
                -3.5 * scale,
                8.2 * scale,
                -7.2 * scale,
                -1.2 * scale,
            );
            cr.close_path();
            let _ = cr.fill();
        }
        Mood::Surprised => {
            cr.scale(3.4 * scale, 4.1 * scale);
            cr.arc(0.0, 0.4, 1.0, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Mood::Sleepy => {
            cr.set_line_width(2.3 * scale);
            cr.scale(2.8 * scale, 3.3 * scale);
            cr.arc(0.0, 0.55, 1.0, 0.0, 2.0 * PI);
            let _ = cr.stroke();
        }
        Mood::Idle => {
            cr.set_line_width(3.2 * scale);
            cr.move_to(-6.4 * scale, -0.4 * scale);
            cr.curve_to(
                -2.0 * scale,
                3.6 * scale,
                2.0 * scale,
                3.4 * scale,
                6.4 * scale,
                -1.2 * scale,
            );
            let _ = cr.stroke();
        }
    }
    let _ = cr.restore();
}
