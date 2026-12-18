//! Discord-style hover, as web's `Tooltip` and the other clients: every
//! control's tooltip is Caper's own tip, a raised surface with a caret that
//! points at the control, and icons move a little on hover (style.css's
//! `motion-*` rules, which apply only under `window.motion`).
//!
//! GTK's tooltips can't be placed above a control or carry a caret, so the
//! tips here are small popovers. Each window watches its pointer (and that
//! of its popovers, whose events pass through it): resting ~300 ms on a
//! widget with a tooltip shows its tip, centred above it (below where there
//! is no room) and kept inside the window with the caret still on the
//! control; moving straight on to another hands off at once. A press, key,
//! scroll or leaving hides it at once. Widgets keep their tooltip text,
//! which is also their accessible description; GTK's own tip is switched
//! off on each as it is first hovered. A `rich-tip` widget keeps GTK's
//! tooltip for its custom content.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::{gdk, glib, prelude::*};

/// How long the pointer rests on a control before its tip shows.
const DELAY: Duration = Duration::from_millis(300);
/// Moving from one tip to the next within this shows the next at once.
const HANDOFF: Duration = Duration::from_millis(350);
/// The gap between the control and the tip's body.
const GAP: i32 = 8;
/// The caret's height over the body's edge, and its full drawn size.
const CARET_RISE: i32 = 5;
const CARET_WIDTH: i32 = 12;
const CARET_HEIGHT: i32 = 6;
/// The nearest a tip comes to the window's edge.
const EDGE: f64 = 8.0;
/// The body's corner radius: the caret stays clear of the corners.
const RADIUS: i32 = 8;

struct Shown {
    anchor: glib::WeakRef<gtk::Widget>,
    popover: gtk::Popover,
    unmap: Option<glib::SignalHandlerId>,
}

#[derive(Default)]
struct State {
    /// The tip on screen.
    shown: Option<Shown>,
    /// The control waiting out `DELAY`, and its timer.
    pending: Option<(glib::WeakRef<gtk::Widget>, glib::SourceId)>,
    /// When a tip last went away because the pointer moved off it.
    left_at: Option<Instant>,
    /// A control pressed (or quieted while its popover is open): no tip
    /// until the pointer leaves it.
    pressed: Option<glib::WeakRef<gtk::Widget>>,
    quiet: Vec<glib::WeakRef<gtk::Widget>>,
    /// Tips set with `set` instead of a tooltip, by widget address.
    texts: HashMap<usize, (glib::WeakRef<gtk::Widget>, Rc<str>)>,
    pruned_at: usize,
    /// Last `(surface_ptr, picked_widget_ptr)` resolved by `target`, avoiding
    /// repeated ancestor walks and tooltip queries while the pointer moves
    /// within the same widget.
    last_picked: Option<(usize, usize, Option<glib::WeakRef<gtk::Widget>>)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Starts Caper's tips and icon motion in every window, now and later.
pub fn install() {
    let windows = gtk::Window::toplevels();
    let adopt_all = |windows: &gtk::gio::ListModel| {
        for index in 0..windows.n_items() {
            if let Some(window) = windows.item(index).and_downcast::<gtk::Window>() {
                watch(&window);
            }
        }
    };
    adopt_all(&windows);
    windows.connect_items_changed(move |windows, _, _, added| {
        if added > 0 {
            adopt_all(windows);
        }
    });
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_enable_animations_notify(move |_| {
            let windows = gtk::Window::toplevels();
            for index in 0..windows.n_items() {
                if let Some(window) = windows.item(index).and_downcast::<gtk::Window>() {
                    set_motion(&window);
                }
            }
        });
    }
}

/// Icons move only while animations are on (the desktop's reduced-motion
/// choice): style.css's motion rules hang off `window.motion`.
fn set_motion(window: &gtk::Window) {
    if crate::images::motion() {
        window.add_css_class("motion");
    } else {
        window.remove_css_class("motion");
    }
}

fn watch(window: &gtk::Window) {
    if window.has_css_class("caper-tips") {
        return;
    }
    window.add_css_class("caper-tips");
    set_motion(window);
    let events = gtk::EventControllerLegacy::new();
    events.set_propagation_phase(gtk::PropagationPhase::Capture);
    events.connect_event(|_, event| {
        match event.event_type() {
            gdk::EventType::MotionNotify if !event.is_pointer_emulated() => {
                hover(target(event));
            }
            gdk::EventType::ButtonPress
            | gdk::EventType::KeyPress
            | gdk::EventType::Scroll
            | gdk::EventType::TouchBegin => press(),
            _ => {}
        }
        glib::Propagation::Proceed
    });
    window.add_controller(events);
    let pointer = gtk::EventControllerMotion::new();
    pointer.connect_leave(|_| {
        STATE.with_borrow_mut(|state| state.last_picked = None);
        hover(None);
    });
    window.add_controller(pointer);
}

/// Gives `widget` the tip `text` without a GTK tooltip, which also sets an
/// accessible description: for controls built by the hundred (a message's
/// tools) that already carry the text as their name. Empty text: no tip.
pub fn set(widget: &impl IsA<gtk::Widget>, text: &str) {
    let widget = widget.as_ref();
    let key = widget.as_ptr() as usize;
    STATE.with_borrow_mut(|state| {
        state.last_picked = None;
        state
            .texts
            .insert(key, (widget.downgrade(), Rc::from(text)));
        if state.texts.len() > state.pruned_at * 2 + 256 {
            state
                .texts
                .retain(|_, (widget, _)| widget.upgrade().is_some());
            state.pruned_at = state.texts.len();
        }
    });
}

/// No tip on `anchor` while `popover` (which it opened) is open.
pub fn quiet(popover: &impl IsA<gtk::Popover>, anchor: &impl IsA<gtk::Widget>) {
    let anchor = anchor.as_ref().clone();
    hide();
    STATE.with_borrow_mut(|state| state.quiet.push(anchor.downgrade()));
    let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
    let own = handler.clone();
    *handler.borrow_mut() = Some(popover.as_ref().connect_closed(move |popover| {
        STATE.with_borrow_mut(|state| {
            state
                .quiet
                .retain(|quiet| quiet.upgrade().is_some_and(|quiet| quiet != anchor));
            // The pointer still rests on the control that opened it.
            state.pressed = Some(anchor.downgrade());
        });
        if let Some(handler) = own.borrow_mut().take() {
            popover.disconnect(handler);
        }
    }));
}

/// `widget`'s tip, if it shows Caper's.
fn text(widget: &gtk::Widget) -> Option<Rc<str>> {
    if widget.has_css_class("rich-tip") {
        return None;
    }
    let key = widget.as_ptr() as usize;
    let set = STATE.with_borrow(|state| {
        state
            .texts
            .get(&key)
            .filter(|(owner, text)| {
                !text.trim().is_empty() && owner.upgrade().is_some_and(|owner| &owner == widget)
            })
            .map(|(_, text)| text.clone())
    });
    set.or_else(|| {
        widget
            .tooltip_text()
            .filter(|text| !text.trim().is_empty())
            .map(|text| Rc::from(text.as_str()))
    })
}

/// Whether `widget` carries a non-empty Caper tip, without allocating an `Rc<str>`.
fn has_tip(widget: &gtk::Widget) -> bool {
    if widget.has_css_class("rich-tip") {
        return false;
    }
    let key = widget.as_ptr() as usize;
    let in_map = STATE.with_borrow(|state| {
        state.texts.get(&key).is_some_and(|(owner, text)| {
            !text.trim().is_empty() && owner.upgrade().is_some_and(|owner| &owner == widget)
        })
    });
    in_map
        || ((widget.has_tooltip() || widget.has_css_class("caper-tipped"))
            && widget
                .tooltip_text()
                .is_some_and(|text| !text.trim().is_empty()))
}

/// The control with a tip under the pointer, in whichever window or
/// popover `event` happened. GTK's own tooltip is switched off on it and
/// on any ancestor that has one, so only Caper's shows.
fn target(event: &gdk::Event) -> Option<gtk::Widget> {
    let surface = event.surface()?;
    let native = gtk::Native::for_surface(&surface)?;
    let (x, y) = event.position()?;
    let (dx, dy) = native.surface_transform();
    let picked = native.pick(x - dx, y - dy, gtk::PickFlags::INSENSITIVE);
    let surface_key = surface.as_ptr() as usize;
    let picked_key = picked.as_ref().map_or(0, |w| w.as_ptr() as usize);
    if let Some(cached) = STATE.with_borrow(|state| {
        state.last_picked.as_ref().and_then(|(s, p, found)| {
            (*s == surface_key && *p == picked_key)
                .then(|| found.as_ref().and_then(glib::WeakRef::upgrade))
        })
    }) {
        return cached;
    }
    let mut widget = picked;
    let mut found = None;
    while let Some(current) = widget {
        if found.is_none() && has_tip(&current) {
            found = Some(current.clone());
        }
        if current.has_tooltip() && !current.has_css_class("rich-tip") {
            adopt(&current);
        }
        if current.is::<gtk::Native>() {
            break;
        }
        widget = current.parent();
    }
    STATE.with_borrow_mut(|state| {
        state.last_picked = Some((
            surface_key,
            picked_key,
            found.as_ref().map(|w| w.downgrade()),
        ));
    });
    found
}

/// Keeps GTK's tooltip off `widget`; setting its tooltip text again would
/// turn it back on.
fn adopt(widget: &gtk::Widget) {
    widget.set_has_tooltip(false);
    if widget.has_css_class("caper-tipped") {
        return;
    }
    widget.add_css_class("caper-tipped");
    widget.connect_has_tooltip_notify(|widget| {
        if widget.has_tooltip() {
            widget.set_has_tooltip(false);
        }
    });
}

fn hover(target: Option<gtk::Widget>) {
    let (current, pressed, quiet, recent) = STATE.with_borrow(|state| {
        let current = state
            .shown
            .as_ref()
            .map(|shown| shown.anchor.upgrade())
            .or_else(|| state.pending.as_ref().map(|(anchor, _)| anchor.upgrade()))
            .flatten();
        let pressed = state.pressed.as_ref().and_then(glib::WeakRef::upgrade);
        let quiet = target.as_ref().is_some_and(|target| {
            state
                .quiet
                .iter()
                .any(|quiet| quiet.upgrade().as_ref() == Some(target))
        });
        let recent =
            state.shown.is_some() || state.left_at.is_some_and(|left| left.elapsed() < HANDOFF);
        (current, pressed, quiet, recent)
    });
    if target.is_some() && target == pressed {
        return;
    }
    if pressed.is_some() {
        STATE.with_borrow_mut(|state| state.pressed = None);
    }
    if target == current {
        return;
    }
    let had = STATE.with_borrow(|state| state.shown.is_some());
    hide();
    if had {
        STATE.with_borrow_mut(|state| state.left_at = Some(Instant::now()));
    }
    let Some(target) = target.filter(|_| !quiet) else {
        return;
    };
    if recent {
        show(&target, true);
        return;
    }
    let weak = target.downgrade();
    let source = glib::timeout_add_local_once(DELAY, move || {
        STATE.with_borrow_mut(|state| state.pending = None);
        if let Some(target) = weak.upgrade() {
            show(&target, false);
        }
    });
    STATE.with_borrow_mut(|state| state.pending = Some((target.downgrade(), source)));
}

/// A press (or key, or scroll) puts the tip away until the pointer moves to
/// another control.
fn press() {
    let anchor = STATE.with_borrow(|state| {
        state
            .shown
            .as_ref()
            .map(|shown| shown.anchor.clone())
            .or_else(|| state.pending.as_ref().map(|(anchor, _)| anchor.clone()))
    });
    hide();
    STATE.with_borrow_mut(|state| {
        state.left_at = None;
        if anchor.is_some() {
            state.pressed = anchor;
        }
    });
}

/// Hides the tip at once (closing stays instant) and drops a waiting one.
fn hide() {
    let (shown, pending) = STATE.with_borrow_mut(|state| {
        state.last_picked = None;
        (state.shown.take(), state.pending.take())
    });
    if let Some((_, source)) = pending {
        source.remove();
    }
    if let Some(shown) = shown {
        if let (Some(anchor), Some(unmap)) = (shown.anchor.upgrade(), shown.unmap) {
            anchor.disconnect(unmap);
        }
        shown.popover.popdown();
        shown.popover.unparent();
    }
}

fn show(anchor: &gtk::Widget, handoff: bool) {
    hide();
    let Some(text) = text(anchor) else {
        return;
    };
    if !anchor.is_mapped() {
        return;
    }
    let composited = anchor.display().is_composited();
    let label = gtk::Label::builder()
        .label(&*text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(34)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .css_classes(["caper-tip-text"])
        .build();
    let body = gtk::Box::builder()
        .css_classes(["caper-tip-body"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    body.append(&label);
    // The caret overlaps the body's border, hiding it where they meet.
    let frame = gtk::Overlay::builder()
        .css_classes(["caper-tip-frame"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .child(&body)
        .build();
    let popover = gtk::Popover::builder()
        .autohide(false)
        .has_arrow(false)
        .can_focus(false)
        .can_target(false)
        .accessible_role(gtk::AccessibleRole::Tooltip)
        .css_classes(["caper-tip"])
        .child(&frame)
        .build();
    if !composited {
        popover.add_css_class("opaque");
    }
    if handoff {
        popover.add_css_class("handoff");
    }
    popover.set_parent(anchor);

    // Measure the body, then place it: above unless there is no room,
    // inside the window, with the caret on the control's centre.
    let (_, width, _, _) = body.measure(gtk::Orientation::Horizontal, -1);
    let (_, height, _, _) = body.measure(gtk::Orientation::Vertical, width);
    let native = anchor.native();
    let window = native
        .as_ref()
        .and_then(|native| native.clone().downcast::<gtk::Window>().ok());
    let caret = if composited { CARET_RISE } else { 0 };
    let (above, shift) = match window
        .as_ref()
        .and_then(|window| Some((window, anchor.compute_bounds(window)?)))
    {
        Some((window, bounds)) => place(
            f64::from(bounds.x()),
            f64::from(bounds.y()),
            f64::from(bounds.width()),
            f64::from(window.width()),
            f64::from(width),
            f64::from(height + GAP),
        ),
        None => (true, 0),
    };
    popover.add_css_class(if above { "above" } else { "below" });
    popover.set_position(if above {
        gtk::PositionType::Top
    } else {
        gtk::PositionType::Bottom
    });
    // The popover's contents (body and caret) meet the control; its
    // shadow's room (style.css's `contents` margin) is outside them, and
    // outside its input region, so the tip never takes the pointer from
    // the control. Move the body out to `GAP` from it.
    let away = GAP - caret;
    popover.set_offset(shift, if above { -away } else { away });

    if above {
        body.set_margin_bottom(caret);
    } else {
        body.set_margin_top(caret);
    }
    if composited {
        let point = gtk::DrawingArea::builder()
            .content_width(CARET_WIDTH)
            .content_height(CARET_HEIGHT)
            .halign(gtk::Align::Start)
            .valign(if above {
                gtk::Align::End
            } else {
                gtk::Align::Start
            })
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["caper-tip-caret"])
            .build();
        let low = RADIUS.min(width / 2 - CARET_WIDTH / 2).max(0);
        let high = (width - RADIUS - CARET_WIDTH).max(low);
        point.set_margin_start((width / 2 - CARET_WIDTH / 2 - shift).clamp(low, high));
        point.set_draw_func(move |area, cr, w, h| draw_caret(area, cr, w, h, above));
        frame.add_overlay(&point);
    }

    let weak = anchor.downgrade();
    let unmap = anchor.connect_unmap(move |anchor| {
        let ours = STATE.with_borrow(|state| {
            state
                .shown
                .as_ref()
                .is_some_and(|shown| shown.anchor.upgrade().as_ref() == Some(anchor))
        });
        if ours {
            hide();
        }
    });
    STATE.with_borrow_mut(|state| {
        state.shown = Some(Shown {
            anchor: weak,
            popover: popover.clone(),
            unmap: Some(unmap),
        });
        state.left_at = None;
    });
    popover.popup();
}

/// Whether a tip `width` × `tall` (with its gap) goes above a control at
/// `x`, `y` and `anchor_width` in a window `window_width` wide, and how far
/// it slides sideways to stay `EDGE` inside the window.
fn place(
    x: f64,
    y: f64,
    anchor_width: f64,
    window_width: f64,
    width: f64,
    tall: f64,
) -> (bool, i32) {
    let above = y - tall >= EDGE;
    let centre = x + anchor_width / 2.0;
    let left = centre - width / 2.0;
    let fitted = left.min(window_width - EDGE - width).max(EDGE);
    (above, (fitted - left).round() as i32)
}

/// The caret: the body's fill with its border on the two slanted sides,
/// pointing down at the control when the tip is above it.
fn draw_caret(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: i32, h: i32, down: bool) {
    #[allow(deprecated)]
    let style = area.style_context();
    #[allow(deprecated)]
    let fill = style
        .lookup_color("caper_surface_raised")
        .unwrap_or(gdk::RGBA::new(0.098, 0.106, 0.133, 1.0));
    #[allow(deprecated)]
    let edge = style
        .lookup_color("caper_border")
        .unwrap_or(gdk::RGBA::new(1.0, 1.0, 1.0, 0.08));
    let (w, h) = (f64::from(w), f64::from(h));
    // The base sits on the body's 1px border; the fill covers it there.
    let (base, tip) = if down { (0.0, h - 0.5) } else { (h, 0.5) };
    let outline = |cr: &gtk::cairo::Context| {
        cr.move_to(0.0, base);
        cr.line_to(w / 2.0, tip);
        cr.line_to(w, base);
    };
    outline(cr);
    cr.close_path();
    cr.set_source_rgba(
        f64::from(fill.red()),
        f64::from(fill.green()),
        f64::from(fill.blue()),
        f64::from(fill.alpha()),
    );
    let _ = cr.fill();
    cr.new_path();
    outline(cr);
    cr.set_source_rgba(
        f64::from(edge.red()),
        f64::from(edge.green()),
        f64::from(edge.blue()),
        f64::from(edge.alpha()),
    );
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn centres_above_with_room() {
        // A 32px control at x 400 in a 1000px window: centred, above.
        assert_eq!(place(400.0, 300.0, 32.0, 1000.0, 80.0, 40.0), (true, 0));
    }

    #[test]
    fn flips_below_near_the_top() {
        assert!(!place(400.0, 20.0, 32.0, 1000.0, 80.0, 40.0).0);
    }

    #[test]
    fn stays_inside_the_window() {
        // Near the left edge: slides right to 8px in.
        assert_eq!(place(0.0, 300.0, 20.0, 1000.0, 100.0, 40.0).1, 48);
        // Near the right edge: slides left.
        assert_eq!(place(980.0, 300.0, 20.0, 1000.0, 100.0, 40.0).1, -48);
    }
}
