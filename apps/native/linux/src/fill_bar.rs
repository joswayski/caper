//! The Fill bar, Caper's volume control on every client: a rounded bar,
//! 0–200%, with its label and percent written inside. The prismatic voice
//! palette spans the whole bar and is revealed from the left up to the
//! value, so louder shows more of the spectrum. Press or drag anywhere to
//! set it (snapping to 100% near the middle), arrow keys step by 5, Home and
//! End go to the ends, and a double click resets it to 100%.

use gtk::{gdk, glib, prelude::*};
use std::cell::Cell;
use std::rc::Rc;

/// The loudest a volume goes, in percent.
pub const MAX: u16 = 200;
/// The untouched volume, marked at the bar's middle.
pub const DEFAULT: u16 = 100;
/// What a drag rounds to and a key moves by.
const STEP: u16 = 5;
/// How close to 100% a drag snaps onto it.
const SNAP: f64 = 6.0;
/// The prismatic voice palette (web's `strata.ts`), stop and colour.
const STOPS: [(f64, u32); 5] = [
    (0.0, 0xA780F2),
    (0.28, 0x68AFEC),
    (0.52, 0x63D2C1),
    (0.76, 0xD7CD82),
    (1.0, 0xE58BB7),
];

/// `value` kept within 0–200%.
pub fn clamp(value: i32) -> u16 {
    value.clamp(0, i32::from(MAX)) as u16
}

/// A key press's value: `delta` from `value`, kept within 0–200%.
pub fn step(value: u16, delta: i32) -> u16 {
    clamp(i32::from(value) + delta)
}

/// A dragged value: 100% within ±6 of it, otherwise the nearest 5%.
pub fn snap(raw: f64) -> u16 {
    if (raw - f64::from(DEFAULT)).abs() <= SNAP {
        return DEFAULT;
    }
    let step = f64::from(STEP);
    clamp(((raw / step).round() * step) as i32)
}

/// The value under the pointer at `x` across a bar `width` wide.
pub fn value_at(x: f64, width: f64) -> u16 {
    if width <= 0.0 {
        return DEFAULT;
    }
    snap((x / width).clamp(0.0, 1.0) * f64::from(MAX))
}

/// How much of the bar's width the fill reveals.
pub fn fill_fraction(value: u16) -> f64 {
    f64::from(value.min(MAX)) / f64::from(MAX)
}

/// The value as the bar writes it.
pub fn percent_text(value: u16) -> String {
    format!("{value}%")
}

/// The fill's opacity: brighter under the pointer, brightest in use.
fn fill_opacity(active: bool, hover: bool) -> f64 {
    if active {
        0.56
    } else if hover {
        0.50
    } else {
        0.42
    }
}

fn channel(rgb: u32, shift: u32) -> f64 {
    f64::from((rgb >> shift) & 0xFF) / 255.0
}

/// One Fill bar. Cloning shares the same control.
#[derive(Clone)]
pub struct FillBar {
    /// The control to place: the bar, accessible as a slider.
    pub root: gtk::Overlay,
    inner: Rc<Inner>,
}

/// What the bar's handlers share. It holds the bar itself weakly, and the
/// drawing holds it weakly, so a dropped bar is freed.
struct Inner {
    root: glib::WeakRef<gtk::Overlay>,
    area: gtk::DrawingArea,
    percent: gtk::Label,
    value: Cell<u16>,
    hover: Cell<bool>,
    dragging: Cell<bool>,
    changed: Box<dyn Fn(u16)>,
}

impl Inner {
    /// The person set `value`: shown, then reported when it changed.
    fn choose(&self, value: u16) {
        if self.value.replace(value) != value {
            self.show();
            (self.changed)(value);
        }
    }

    fn show(&self) {
        let value = self.value.get();
        let text = percent_text(value);
        self.percent.set_label(&text);
        if let Some(root) = self.root.upgrade() {
            // As a template's, since `gtk_accessible_update_property` is
            // bound only from GTK 4.10.
            crate::app::apply_accessibility(
                root.upcast_ref(),
                &format!(
                    "<property name=\"value-now\">{value}</property><property name=\"value-text\">{text}</property>"
                ),
            );
        }
        self.area.queue_draw();
    }

    fn width(&self) -> f64 {
        self.root
            .upgrade()
            .map_or(0.0, |root| f64::from(root.width()))
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64) {
        // Inside the bar's 1px border: the item radius minus it.
        let radius = 7.0_f64.min(h / 2.0);
        cr.new_sub_path();
        cr.arc(w - radius, radius, radius, -90f64.to_radians(), 0.0);
        cr.arc(w - radius, h - radius, radius, 0.0, 90f64.to_radians());
        cr.arc(
            radius,
            h - radius,
            radius,
            90f64.to_radians(),
            180f64.to_radians(),
        );
        cr.arc(
            radius,
            radius,
            radius,
            180f64.to_radians(),
            270f64.to_radians(),
        );
        cr.close_path();
        cr.clip();

        // The gradient spans the whole bar; the value clips it.
        let gradient = gtk::cairo::LinearGradient::new(0.0, 0.0, w, 0.0);
        for (offset, rgb) in STOPS {
            gradient.add_color_stop_rgb(offset, channel(rgb, 16), channel(rgb, 8), channel(rgb, 0));
        }
        let focused = self
            .root
            .upgrade()
            .is_some_and(|root| root.has_visible_focus());
        let opacity = fill_opacity(self.dragging.get() || focused, self.hover.get());
        cr.save().ok();
        cr.rectangle(0.0, 0.0, w * fill_fraction(self.value.get()), h);
        cr.clip();
        if cr.set_source(&gradient).is_ok() {
            cr.paint_with_alpha(opacity).ok();
        }
        cr.restore().ok();

        // 100% at the middle, inset 6px from the bar's outer edges.
        #[allow(deprecated)]
        let text = area
            .style_context()
            .lookup_color("caper_text")
            .unwrap_or(gdk::RGBA::new(0.957, 0.957, 0.965, 1.0));
        cr.set_source_rgba(
            f64::from(text.red()),
            f64::from(text.green()),
            f64::from(text.blue()),
            0.32,
        );
        let inset = 5.0;
        cr.rectangle((w / 2.0).floor(), inset, 1.0, (h - inset * 2.0).max(0.0));
        cr.fill().ok();
    }
}

impl FillBar {
    /// A bar labelled `label` ("Input", "Volume") and named `name` for
    /// assistive technology ("Input volume", "Judy volume"), at `value`;
    /// `changed` hears every value the person sets.
    pub fn new(label: &str, name: &str, value: u16, changed: impl Fn(u16) + 'static) -> Self {
        let root = gtk::Overlay::builder()
            .accessible_role(gtk::AccessibleRole::Slider)
            .focusable(true)
            .hexpand(true)
            .build();
        root.add_css_class("fill-bar");
        root.set_overflow(gtk::Overflow::Hidden);
        root.set_cursor_from_name(Some("ew-resize"));
        crate::app::apply_accessibility(
            root.upcast_ref(),
            &format!(
                "<property name=\"label\">{}</property><property name=\"value-min\">0</property><property name=\"value-max\">{MAX}</property>",
                glib::markup_escape_text(name)
            ),
        );

        let area = gtk::DrawingArea::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .hexpand(true)
            .vexpand(true)
            .build();
        root.set_child(Some(&area));

        // The label and percent sit over the fill, vertically centered.
        let text = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        text.add_css_class("fill-bar-text");
        text.set_can_target(false);
        text.set_valign(gtk::Align::Center);
        let name_label = gtk::Label::builder()
            .label(label)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        name_label.add_css_class("fill-bar-label");
        let percent = gtk::Label::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .xalign(1.0)
            .build();
        percent.add_css_class("fill-bar-percent");
        text.append(&name_label);
        text.append(&percent);
        root.add_overlay(&text);

        let inner = Rc::new(Inner {
            root: root.downgrade(),
            area,
            percent,
            value: Cell::new(clamp(i32::from(value))),
            hover: Cell::new(false),
            dragging: Cell::new(false),
            changed: Box::new(changed),
        });
        inner.show();
        let bar = Self { root, inner };
        bar.connect();
        bar
    }

    /// Shows `value` without reporting it, as when the saved value moved.
    pub fn set_value(&self, value: u16) {
        let value = clamp(i32::from(value));
        if self.inner.value.replace(value) != value {
            self.inner.show();
        }
    }

    fn connect(&self) {
        let weak = Rc::downgrade(&self.inner);
        self.inner
            .area
            .set_draw_func(move |area, cr, width, height| {
                if let Some(inner) = weak.upgrade() {
                    inner.draw(area, cr, f64::from(width), f64::from(height));
                }
            });

        let motion = gtk::EventControllerMotion::new();
        let inner = self.inner.clone();
        motion.connect_enter(move |_, _, _| {
            inner.hover.set(true);
            inner.area.queue_draw();
        });
        let inner = self.inner.clone();
        motion.connect_leave(move |_| {
            inner.hover.set(false);
            inner.area.queue_draw();
        });
        self.root.add_controller(motion);

        let focus = gtk::EventControllerFocus::new();
        let inner = self.inner.clone();
        focus.connect_enter(move |_| inner.area.queue_draw());
        let inner = self.inner.clone();
        focus.connect_leave(move |_| inner.area.queue_draw());
        self.root.add_controller(focus);

        // Press or drag anywhere: the value under the pointer. Claimed, so
        // a list row or popover under the bar doesn't take the press too.
        let drag = gtk::GestureDrag::new();
        let inner = self.inner.clone();
        drag.connect_drag_begin(move |gesture, x, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            inner.dragging.set(true);
            if let Some(root) = inner.root.upgrade() {
                root.grab_focus();
            }
            inner.choose(value_at(x, inner.width()));
        });
        let inner = self.inner.clone();
        drag.connect_drag_update(move |gesture, dx, _| {
            if let Some((x, _)) = gesture.start_point() {
                inner.choose(value_at(x + dx, inner.width()));
            }
        });
        let inner = self.inner.clone();
        drag.connect_drag_end(move |_, _, _| {
            inner.dragging.set(false);
            inner.area.queue_draw();
        });
        self.root.add_controller(drag.clone());

        // A double click resets to 100%. Grouped with the drag, which
        // claims each press, so this one still counts them.
        let click = gtk::GestureClick::new();
        let inner = self.inner.clone();
        click.connect_pressed(move |_, presses, _, _| {
            if presses == 2 {
                inner.choose(DEFAULT);
            }
        });
        self.root.add_controller(click.clone());
        click.group_with(&drag);

        let keys = gtk::EventControllerKey::new();
        let inner = self.inner.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let now = inner.value.get();
            let next = match key {
                gdk::Key::Left | gdk::Key::KP_Left | gdk::Key::Down | gdk::Key::KP_Down => {
                    step(now, -i32::from(STEP))
                }
                gdk::Key::Right | gdk::Key::KP_Right | gdk::Key::Up | gdk::Key::KP_Up => {
                    step(now, i32::from(STEP))
                }
                gdk::Key::Home | gdk::Key::KP_Home => 0,
                gdk::Key::End | gdk::Key::KP_End => MAX,
                _ => return glib::Propagation::Proceed,
            };
            inner.choose(next);
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_the_range() {
        assert_eq!(clamp(-20), 0);
        assert_eq!(clamp(130), 130);
        assert_eq!(clamp(250), 200);
    }

    #[test]
    fn keys_step_by_five_within_the_range() {
        assert_eq!(step(100, 5), 105);
        assert_eq!(step(100, -5), 95);
        assert_eq!(step(2, -5), 0);
        assert_eq!(step(198, 5), 200);
        assert_eq!(step(200, 5), 200);
    }

    #[test]
    fn drags_snap_to_100_near_it_and_otherwise_round_to_fives() {
        assert_eq!(snap(94.0), 100);
        assert_eq!(snap(106.0), 100);
        assert_eq!(snap(93.9), 95);
        assert_eq!(snap(106.1), 105);
        assert_eq!(snap(42.4), 40);
        assert_eq!(snap(42.6), 45);
        assert_eq!(snap(-3.0), 0);
        assert_eq!(snap(203.0), 200);
    }

    #[test]
    fn the_pointer_sets_its_value_across_the_bar() {
        assert_eq!(value_at(0.0, 200.0), 0);
        assert_eq!(value_at(100.0, 200.0), 100);
        assert_eq!(value_at(104.0, 200.0), 100);
        assert_eq!(value_at(200.0, 200.0), 200);
        assert_eq!(value_at(-30.0, 200.0), 0);
        assert_eq!(value_at(260.0, 200.0), 200);
        assert_eq!(value_at(30.0, 200.0), 30);
        assert_eq!(value_at(50.0, 0.0), DEFAULT);
    }

    #[test]
    fn the_fill_reveals_value_over_200() {
        assert_eq!(fill_fraction(0), 0.0);
        assert_eq!(fill_fraction(100), 0.5);
        assert_eq!(fill_fraction(200), 1.0);
        assert_eq!(fill_fraction(300), 1.0);
    }

    #[test]
    fn writes_whole_percents() {
        assert_eq!(percent_text(100), "100%");
        assert_eq!(percent_text(0), "0%");
    }

    #[test]
    fn the_fill_brightens_on_hover_and_in_use() {
        assert_eq!(fill_opacity(false, false), 0.42);
        assert_eq!(fill_opacity(false, true), 0.50);
        assert_eq!(fill_opacity(true, false), 0.56);
        assert_eq!(fill_opacity(true, true), 0.56);
    }
}
