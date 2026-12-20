//! The window's widgets, built once. `app` fills and updates them.

use crate::images::{AvatarView, GroupAvatarView, Icon, Images};
use crate::rows;
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// The 132×35 wordmark with web's Easter egg: an invisible button over the
/// Caper at its end (x 114.5, y 11.5, 16.7 square) that opens Caper Clicker,
/// signed in or out.
fn wordmark_egg(
    wordmark: &gtk::Picture,
    window: &gtk::ApplicationWindow,
    on_report: &Rc<dyn Fn(u32, u32)>,
) -> gtk::Overlay {
    // Room for the 28px target centred on the Caper, past the 132px edge.
    wordmark.set_margin_end(6);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(wordmark));
    let egg: gtk::Button = crate::app::named("GtkButton", "Caper Clicker");
    egg.add_css_class("wordmark-egg");
    egg.set_tooltip_text(Some("Caper Clicker"));
    egg.set_size_request(28, 28);
    egg.set_halign(gtk::Align::Start);
    egg.set_valign(gtk::Align::Start);
    egg.set_margin_start(109);
    egg.set_margin_top(6);
    let window = window.downgrade();
    let on_report = on_report.clone();
    egg.connect_clicked(move |_| {
        if let Some(window) = window.upgrade() {
            // Opening marks the clicker unlocked, as Settings' egg does.
            crate::clicker::open_window(window.upcast_ref(), on_report.clone());
        }
    });
    overlay.add_overlay(&egg);
    overlay
}

/// Gives every toplevel, now and later, the hand cursor over its controls
/// (`hands`); the windows that open later (dialogs, the viewer) also
/// `arrive` whenever they show.
pub fn watch_toplevels() {
    let toplevels = gtk::Window::toplevels();
    for window in toplevels.iter::<gtk::Widget>().flatten() {
        hands(&window);
    }
    toplevels.connect_items_changed(move |model, position, _, added| {
        for position in position..position + added {
            if let Some(window) = model.item(position).and_downcast::<gtk::Widget>() {
                hands(&window);
                arrive(&window);
            }
        }
    });
}

/// `--ease-out`, as desktop's exponential out: quick to start, long to settle.
pub fn ease_out(t: f64) -> f64 {
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2f64.powf(-10.0 * t.clamp(0.0, 1.0))
    }
}

/// Plays `widget`'s CSS entrance (style.css's `.arriving` rules) each time
/// it shows, as desktop's `motion`: things arrive rather than appear.
/// Hiding stays instant, and GTK skips the animation when animations are
/// off (reduced motion).
pub fn arrive(widget: &impl IsA<gtk::Widget>) {
    let widget = widget.as_ref();
    if widget.has_css_class("arrives") {
        return;
    }
    widget.add_css_class("arrives");
    widget.connect_map(|widget| widget.add_css_class("arriving"));
    widget.connect_unmap(|widget| widget.remove_css_class("arriving"));
}

/// A device button and its options chevron as one joined control, as
/// Discord's: flush in a shared rounded shape (style.css's `.split`), and
/// hovering either part lights the other a little (`sibling-hover`).
fn split(device: &gtk::Button, chevron: &gtk::Button) -> gtk::Box {
    let joined = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    joined.add_css_class("linked");
    joined.add_css_class("split");
    joined.append(device);
    joined.append(chevron);
    for (part, other) in [(device, chevron), (chevron, device)] {
        let motion = gtk::EventControllerMotion::new();
        let lit = other.clone();
        motion.connect_enter(move |_, _, _| lit.add_css_class("sibling-hover"));
        let lit = other.clone();
        motion.connect_leave(move |_| lit.remove_css_class("sibling-hover"));
        part.add_controller(motion);
    }
    joined
}

/// Keeps `anchor`'s tooltip away while `popover` is open. The pointer rests
/// on the button that opened it, so the tip would otherwise draw over the
/// menu or picker a moment later.
pub fn quiet_tooltip(popover: &impl IsA<gtk::Popover>, anchor: &impl IsA<gtk::Widget>) {
    crate::hover::quiet(popover, anchor);
    let anchor = anchor.as_ref();
    if !anchor.has_tooltip() {
        return;
    }
    anchor.set_has_tooltip(false);
    let anchor = anchor.clone();
    let restore: Rc<Cell<Option<glib::SignalHandlerId>>> = Rc::default();
    let handler = restore.clone();
    restore.set(Some(popover.as_ref().connect_closed(move |popover| {
        anchor.set_has_tooltip(true);
        if let Some(handler) = handler.take() {
            popover.disconnect(handler);
        }
    })));
}

/// GTK 4 menus draw an item's icon only when it has no label. Shows each
/// item's icon (`images::set_menu_icon`) before its label instead, and
/// indents the items without one (notes) so the labels line up. Each
/// submenu (a page of the menu's stack) lines up on its own.
pub fn menu_icons(popover: &gtk::PopoverMenu) {
    fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> {
        std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
    }
    fn collect(
        widget: &gtk::Widget,
        menu: &mut Vec<gtk::Widget>,
        menus: &mut Vec<Vec<gtk::Widget>>,
    ) {
        for child in children(widget) {
            if child.css_name() == "modelbutton" {
                menu.push(child);
            } else if child.is::<gtk::Stack>() {
                for page in children(&child) {
                    let mut submenu = Vec::new();
                    collect(&page, &mut submenu, menus);
                    menus.push(submenu);
                }
            } else {
                collect(&child, menu, menus);
            }
        }
    }
    let (mut menu, mut menus) = (Vec::new(), Vec::new());
    collect(popover.upcast_ref(), &mut menu, &mut menus);
    menus.push(menu);
    for menu in &menus {
        line_up(menu);
    }
}

/// Web's menus put a checkbox at the row's trailing edge. GTK draws a check
/// or radio item's indicator in a box before the icon, and reserves that box
/// on every item of the section, so the box moves last on check items and
/// hides on the others.
fn indicators_last(menu: &[gtk::Widget]) {
    for item in menu {
        let Some(start) = item
            .first_child()
            .filter(|child| child.is::<gtk::Box>() && !child.has_css_class("placed"))
        else {
            continue;
        };
        // A menu shown again keeps its rows; place each box once.
        start.add_css_class("placed");
        let checkable = std::iter::successors(start.first_child(), gtk::Widget::next_sibling)
            .any(|indicator| ["check", "radio"].contains(&indicator.css_name().as_str()));
        if checkable {
            start.insert_before(item, None::<&gtk::Widget>);
        } else {
            start.set_visible(false);
            start.connect_visible_notify(|start| {
                if start.get_visible() {
                    start.set_visible(false);
                }
            });
        }
    }
}

fn line_up(menu: &[gtk::Widget]) {
    indicators_last(menu);
    let parts = |item: &gtk::Widget| {
        let mut children = std::iter::successors(item.first_child(), gtk::Widget::next_sibling);
        let image = children
            .clone()
            .find_map(|child| child.downcast::<gtk::Image>().ok())
            .filter(|image| image.storage_type() != gtk::ImageType::Empty);
        (
            image,
            children.find_map(|child| child.downcast::<gtk::Label>().ok()),
        )
    };
    if !menu.iter().any(|item| parts(item).0.is_some()) {
        return;
    }
    // A submenu's title row, with its back arrow, keeps its place.
    for item in menu.iter().filter(|item| !item.has_css_class("title")) {
        match parts(item) {
            // GTK hides the icon and stops the label expanding again
            // whenever the item updates (its accelerator, once the menu has
            // a window), so they're kept so.
            (Some(image), label) => {
                image.add_css_class("menu-icon");
                image.set_visible(true);
                image.connect_visible_notify(|image| {
                    if !image.get_visible() {
                        image.set_visible(true);
                    }
                });
                if let Some(label) = label {
                    label.set_hexpand(true);
                    label.connect_hexpand_notify(|label| {
                        if !label.hexpands() {
                            label.set_hexpand(true);
                        }
                    });
                }
            }
            (None, Some(label)) => label.add_css_class("menu-indent"),
            (None, None) => {}
        }
    }
}

/// A hand-built menu item's content, as `menu_icons` shows GTK's: its 16px
/// `icon` in the menu grey, then `text`.
pub fn menu_line(images: &Images, icon: Icon, text: &str) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&images.icon_image(icon, crate::images::MENU_ICON_COLOR, 16));
    line.append(&label(text, &[]));
    line
}

/// As desktop, a hand over anything clickable inside `native` (a window or
/// popover): buttons, switches, check boxes, rail tiles, channel rows and
/// single-click grid cells. GTK has no CSS cursor, so the control under the
/// pointer gets one the first time it is hovered. Widgets with their own
/// cursor (text, links, resize handles) keep it, and a disabled control is
/// never picked, so it keeps the arrow.
pub fn hands(native: &impl IsA<gtk::Widget>) {
    let native = native.as_ref();
    let named = |controller: glib::Object| {
        controller
            .downcast::<gtk::EventController>()
            .is_ok_and(|controller| controller.name().as_deref() == Some("hands"))
    };
    if native
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .any(named)
    {
        return;
    }
    let motion = gtk::EventControllerMotion::new();
    motion.set_name(Some("hands"));
    motion.set_propagation_phase(gtk::PropagationPhase::Capture);
    let last = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let point = {
        let last = last.clone();
        move |motion: &gtk::EventControllerMotion, x: f64, y: f64| {
            let Some(native) = motion.widget() else {
                return;
            };
            let Some(target) = native.pick(x, y, gtk::PickFlags::DEFAULT) else {
                last.set(0);
                return;
            };
            let ptr = target.as_ptr() as usize;
            if last.replace(ptr) == ptr {
                return;
            }
            if let Some(widget) = std::iter::successors(Some(target), gtk::Widget::parent)
                .take_while(|widget| widget.cursor().is_none())
                .find(clickable)
            {
                widget.set_cursor_from_name(Some("pointer"));
            }
        }
    };
    motion.connect_enter(point.clone());
    motion.connect_motion(point);
    motion.connect_leave(move |_| last.set(0));
    native.add_controller(motion);
}

/// Marks `popover`'s control under the pointer `.hovered`, which its CSS
/// styles as `:hover`. A popover that keeps the pointer free (no autohide:
/// the composer's suggestions) shares the window's pointer
/// focus, and on X11 the window's own leave clears `:hover` from the control
/// a moment after it lit, so the control never showed it. A leave while the
/// pointer is still over the popover is that one and keeps the mark.
pub fn track_hover(popover: &gtk::Popover, controls: fn(&gtk::Widget) -> bool) {
    let lit: Rc<RefCell<Option<gtk::Widget>>> = Rc::default();
    let set = {
        let lit = lit.clone();
        move |next: Option<gtk::Widget>| {
            let mut lit = lit.borrow_mut();
            if *lit != next {
                if let Some(old) = lit.take() {
                    old.remove_css_class("hovered");
                }
                if let Some(next) = &next {
                    next.add_css_class("hovered");
                }
                *lit = next;
            }
        }
    };
    let under = move |popover: &gtk::Popover, x: f64, y: f64| {
        std::iter::successors(
            popover.pick(x, y, gtk::PickFlags::DEFAULT),
            gtk::Widget::parent,
        )
        .take_while(|widget| widget != popover.upcast_ref::<gtk::Widget>())
        .find(controls)
    };
    let motion = gtk::EventControllerMotion::new();
    let point = {
        let set = set.clone();
        move |motion: &gtk::EventControllerMotion, x: f64, y: f64| {
            if let Some(popover) = motion.widget().and_downcast::<gtk::Popover>() {
                set(under(&popover, x, y));
            }
        }
    };
    motion.connect_enter(point.clone());
    motion.connect_motion(point);
    {
        let set = set.clone();
        motion.connect_leave(move |motion| {
            let still = motion
                .widget()
                .and_downcast::<gtk::Popover>()
                .and_then(|popover| {
                    let surface = popover.surface()?;
                    let pointer = popover.display().default_seat()?.pointer()?;
                    let (sx, sy, _) = surface.device_position(&pointer)?;
                    let (dx, dy) = popover.surface_transform();
                    under(&popover, sx - dx, sy - dy)
                });
            set(still);
        });
    }
    popover.connect_unmap(move |_| set(None));
    popover.add_controller(motion);
}

fn clickable(widget: &gtk::Widget) -> bool {
    let single_click = |parent: Option<gtk::Widget>| match parent {
        Some(parent) => {
            parent
                .downcast_ref::<gtk::GridView>()
                .is_some_and(gtk::GridView::is_single_click_activate)
                || parent
                    .downcast_ref::<gtk::ListView>()
                    .is_some_and(gtk::ListView::is_single_click_activate)
        }
        None => false,
    };
    widget.is::<gtk::Button>()
        || widget.is::<gtk::CheckButton>()
        || widget.is::<gtk::Switch>()
        || widget
            .downcast_ref::<gtk::ListBoxRow>()
            .is_some_and(ListBoxRowExt::is_activatable)
        || widget
            .downcast_ref::<gtk::FlowBoxChild>()
            .is_some_and(|child| {
                child
                    .parent()
                    .and_downcast::<gtk::FlowBox>()
                    .is_some_and(|flow| flow.activates_on_single_click())
            })
        || single_click(widget.parent())
}

/// A "Replying to" bar's text column: its heading on one line, and the
/// quoted excerpt under it in up to two lines, each ending in an ellipsis.
fn compose_text() -> (gtk::Box, gtk::Label, gtk::Label) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    column.set_hexpand(true);
    column.set_valign(gtk::Align::Center);
    let heading = label("", &["muted"]);
    heading.set_ellipsize(pango::EllipsizeMode::End);
    let excerpt = label("", &["muted", "compose-excerpt"]);
    excerpt.set_wrap(true);
    excerpt.set_wrap_mode(pango::WrapMode::WordChar);
    excerpt.set_lines(2);
    excerpt.set_ellipsize(pango::EllipsizeMode::End);
    excerpt.set_visible(false);
    column.append(&heading);
    column.append(&excerpt);
    (column, heading, excerpt)
}

/// Floats a composer over the end of its message list, as web: the list
/// (in `stage`'s child) runs on under `dock`, which sits at the stage's
/// foot. `backdrop`, the dock's solid part (the composer and the bars in
/// its place), is the conversation colour; `fade` eases it out over the 32px
/// above it without taking the pointer, with `typing` along its foot. The
/// list keeps its newest message 32px clear of the backdrop: its allocation
/// ends there and its rows draw on below it (so Page Up/Down page by what
/// the composer leaves visible), and the toast and `empty` sit above it.
fn float_composer(
    stage: &gtk::Overlay,
    list: &List,
    dock: &gtk::Box,
    backdrop: &gtk::Box,
    typing: Option<(&gtk::Box, &gtk::Label)>,
    empty: Option<&gtk::Box>,
) {
    let fade = gtk::Box::new(gtk::Orientation::Vertical, 0);
    fade.add_css_class("composer-fade");
    fade.set_can_target(false);
    if let Some((row, typing)) = typing {
        row.set_valign(gtk::Align::End);
        fade.append(row);
        // While it names someone, the row and composer backdrop sit on solid
        // colour (`.typing-shown`); gone at once when it empties.
        let (band, back) = (fade.downgrade(), backdrop.downgrade());
        typing.connect_label_notify(move |typing| {
            let empty = typing.label().is_empty();
            for widget in [band.upgrade(), back.upgrade()].into_iter().flatten() {
                if empty {
                    widget.remove_css_class("typing-shown");
                } else {
                    widget.add_css_class("typing-shown");
                }
            }
        });
    }
    // Rows draw past the list's end, under the composer, but not over the
    // header: the scroller, which spans the stage, clips them.
    list.view.set_overflow(gtk::Overflow::Visible);
    list.scroller.set_overflow(gtk::Overflow::Hidden);
    recede(&list.view);
    stage.add_overlay(&fade);
    stage.add_overlay(dock);
    stage.add_overlay(&list.jump.toast);
    let height =
        |widget: &gtk::Box, width: i32| widget.measure(gtk::Orientation::Vertical, width).1;
    // (reserve, covered): what the list keeps clear at its end, and the
    // height of the typing row and backdrop under the toast.
    let applied = Rc::new(Cell::new((0, 0)));
    let (view, bar, toast, empty, dock, backdrop, typing) = (
        list.view.downgrade(),
        list.scroller.vscrollbar().downgrade(),
        list.jump.toast.downgrade(),
        empty.map(|empty| empty.downgrade()),
        dock.downgrade(),
        backdrop.downgrade(),
        typing.map(|(row, _)| row.downgrade()),
    );
    let fade_widget = fade.upcast::<gtk::Widget>();
    stage.connect_get_child_position(move |stage, child| {
        let (Some(dock), Some(backdrop)) = (dock.upgrade(), backdrop.upgrade()) else {
            return None;
        };
        let width = stage.width();
        let solid = height(&backdrop, width);
        // The fade/typing band's 16px, scaled with the interface's zoom.
        let band = fade_widget.measure(gtk::Orientation::Vertical, width).1;
        if child == &fade_widget {
            // Measured as the backdrop is laid out, so it never lags it.
            return Some(gdk::Rectangle::new(
                0,
                stage.height() - solid - band,
                width,
                band,
            ));
        }
        if child != dock.upcast_ref::<gtk::Widget>() {
            return None;
        }
        let lead = typing
            .as_ref()
            .and_then(|typing| typing.upgrade())
            .map_or(0, |typing| {
                typing.measure(gtk::Orientation::Vertical, width).1
            });
        let docked = height(&dock, width);
        let next = (docked + band, solid + lead);
        if applied.replace(next) != next {
            // After this layout: margins set while allocating would not
            // take until the next one anyway.
            let (view, bar, toast, empty) =
                (view.clone(), bar.clone(), toast.clone(), empty.clone());
            glib::idle_add_local_once(move || {
                let (reserve, covered) = next;
                if let Some(bar) = bar.upgrade() {
                    bar.set_margin_bottom(reserve);
                }
                if let Some(toast) = toast.upgrade() {
                    toast.set_margin_bottom(covered + 12);
                }
                if let Some(empty) = empty.as_ref().and_then(|empty| empty.upgrade()) {
                    empty.set_margin_bottom(covered);
                }
                // Last: `app` keeps the newest message in view from here.
                if let Some(view) = view.upgrade() {
                    view.set_margin_bottom(reserve);
                }
            });
        }
        // Its height for the stage's width: the overlay's own placement
        // measures it unconstrained, which leaves a wrapped draft short.
        Some(gdk::Rectangle::new(
            0,
            stage.height() - docked,
            width,
            docked,
        ))
    });
}

/// Rows recede as they slide under the typing row and composer, as web's
/// `caper-recede`: over the last 40px before a row's top edge reaches 24px
/// below where the newest row rests at the live end (the list's allocated
/// end, which `float_composer` keeps clear of them), it dims to 70%, so at
/// the live end nothing recedes. Opacity only: the list view allocates its
/// rows itself and GTK 4.8 gives a widget no transform of its own, so they
/// don't also shrink and lower as on web and the other desktops. It is set
/// on the view's `row` widgets, so it multiplies with a message's arrival
/// and pending opacity instead of replacing them. Read after each layout of
/// the window, which every scroll, new row and resize brings, so it tracks
/// the rows' places in the same frame. Off with GTK's animations.
fn recede(view: &gtk::ListView) {
    let hooked = Rc::new(std::cell::RefCell::new(
        None::<(gdk::FrameClock, glib::SignalHandlerId)>,
    ));
    let hook = hooked.clone();
    view.connect_realize(move |view| {
        let Some(clock) = view.frame_clock() else {
            return;
        };
        // Connected after the window's own layout handler, so it runs
        // once the rows have their new places, before they are painted.
        let view = view.downgrade();
        let id = clock.connect_layout(move |_| {
            if let Some(view) = view.upgrade() {
                place_recede(&view);
            }
        });
        *hook.borrow_mut() = Some((clock, id));
    });
    view.connect_unrealize(move |_| {
        if let Some((clock, id)) = hooked.take() {
            clock.disconnect(id);
        }
    });
    // Animations turned on or off: a layout applies it.
    if let Some(settings) = gtk::Settings::default() {
        let view = view.downgrade();
        settings.connect_gtk_enable_animations_notify(move |_| {
            if let Some(view) = view.upgrade() {
                view.queue_allocate();
            }
        });
    }
}

/// Sets each of `view`'s rows' recede opacity from its top edge (`recede`).
fn place_recede(view: &gtk::ListView) {
    if !view.is_mapped() {
        return;
    }
    let motion = crate::images::motion();
    let line = f64::from(view.height()) + 24.0;
    let mut child = view.first_child();
    while let Some(row) = child {
        let t = row
            .compute_bounds(view)
            .filter(|_| motion)
            .map_or(1.0, |bounds| {
                ((line - f64::from(bounds.y())) / 40.0).clamp(0.0, 1.0)
            });
        row.set_opacity(if t >= 1.0 { 1.0 } else { 0.7 + 0.3 * t });
        child = row.next_sibling();
    }
}

/// A message field: a `GtkTextView` with a placeholder. As desktop and web on
/// a keyboard, Enter sends; the channel's composer has no Send button. A
/// thread's composer, as desktop's, puts "Also send to" on its own row and
/// Send reply beside the field.
pub struct Composer {
    /// What the layout holds: the field, and a thread's rows around it.
    pub outer: gtk::Box,
    pub root: gtk::Box,
    /// The files staged in it (`crate::uploads`).
    pub chips: gtk::Box,
    pub attach: gtk::Button,
    pub view: gtk::TextView,
    /// Its formatting: hidden delimiters, styled runs and typing as web's.
    pub rich: Rc<crate::composing::Rich>,
    pub placeholder: gtk::Label,
    /// "Send a GIF", shown while GIFs are on.
    pub gif: gtk::Button,
    /// A thread reply's "Also send to #channel" (hidden in the channel's
    /// composer).
    pub broadcast: gtk::CheckButton,
    /// A thread's Send reply, beside the field. Hidden while there is
    /// nothing to send: no text but whitespace, no staged files or voice
    /// note, no voice message sending or failed, and no reply waiting to be
    /// retried (`Composer::set_unconfirmed`).
    pub send: Option<gtk::Button>,
    /// A reply whose send failed with an unknown outcome waits to be retried.
    unconfirmed: Rc<Cell<bool>>,
    /// Shows or hides Send for the draft's current state.
    recheck: Option<Rc<dyn Fn()>>,
    /// Where a narrow thread's microphone goes: beside "Also send to"
    /// (`app::panes`).
    pub mic_slot: Option<gtk::Box>,
    /// The draft's link preview card, with "Remove link preview".
    pub preview: gtk::Box,
    /// The input row, which the recording bar replaces while recording.
    pub line: gtk::Box,
    /// The microphone: it dictates (`app::recording`).
    pub mic: gtk::Button,
    /// The microphone's face: its icon, or a spinner ("busy") while a
    /// dictation's words come back.
    pub mic_face: gtk::Stack,
    pub mic_busy: gtk::Spinner,
    /// Insert emoji, as on desktop.
    pub emoji: gtk::Button,
    /// Schedule message's clock (the channel's composer only): shown while
    /// there is something to send and scheduling is allowed (no edit set,
    /// a joined conversation; `Composer::set_schedule_allowed`).
    pub schedule: gtk::Button,
    schedule_allowed: Rc<Cell<bool>>,
    schedule_check: Rc<dyn Fn()>,
    pub recording: RecordingBar,
    /// A failed dictation (Retry, Keep as voice note, Discard), above the
    /// input. While transcribing the microphone spins instead.
    pub dictation: DictationRow,
    /// Voice messages sending on their own: progress with Cancel, or
    /// \"not sent\" with Retry and Discard (`app::recording`).
    pub sends: gtk::Box,
}

/// Inline dictation (`[draft?] [Prismatic strata] [■] [↑]`) and iMessage-style
/// voice note pill (`[0:14] [Botanical strata] [×] [■]` → `[▶/❚❚] [bars] [0:14] [+] [×] [↑]`)
/// sharing the composer's exact 44 px height for zero layout shift.
pub struct RecordingBar {
    pub root: gtk::Box,
    pub play: gtk::Button,
    pub play_face: gtk::Stack,
    pub draft_preview: gtk::Label,
    pub timer: gtk::Label,
    /// Multi-strata live waveform while recording, or scrubbable bars in preview.
    pub meter: gtk::DrawingArea,
    /// Delayed anti-flash hint ("Starting microphone…" / "Transcribing…").
    pub note: gtk::Label,
    pub resume: gtk::Button,
    pub discard: gtk::Button,
    pub stop: gtk::Button,
    pub send: gtk::Button,
}

pub struct DictationRow {
    pub root: gtk::Box,
    pub text: gtk::Label,
    pub retry: gtk::Button,
    pub keep: gtk::Button,
    pub drop: gtk::Button,
}

impl RecordingBar {
    fn new(images: &Images) -> Self {
        let root: gtk::Box = crate::app::named("GtkBox", "Voice composer");
        root.set_orientation(gtk::Orientation::Horizontal);
        root.set_spacing(8);
        root.add_css_class("recording-bar");
        root.set_visible(false);

        let discard: gtk::Button = crate::app::named("GtkButton", "Discard voice note");
        discard.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 16)));
        discard.set_tooltip_text(Some("Discard"));
        discard.add_css_class("flat");
        discard.set_valign(gtk::Align::Center);
        root.append(&discard);

        let play: gtk::Button = crate::app::named("GtkButton", "Play voice note");
        let play_face = gtk::Stack::new();
        play_face.add_named(&images.icon_image(Icon::Play, "#ffffff", 14), Some("play"));
        play_face.add_named(
            &images.icon_image(Icon::Pause, "#ffffff", 14),
            Some("pause"),
        );
        play.set_child(Some(&play_face));
        play.set_tooltip_text(Some("Play voice note"));
        play.add_css_class("recording-play");
        play.set_valign(gtk::Align::Center);
        play.set_visible(false);
        root.append(&play);

        let draft_preview = label("", &["recording-draft-preview"]);
        draft_preview.set_visible(false);

        let timer = label("0:00", &["recording-timer"]);
        timer.set_visible(false);

        let meter = gtk::DrawingArea::new();
        meter.set_hexpand(true);
        meter.set_content_height(30);
        let note = label("", &["muted", "small"]);
        note.set_xalign(0.0);
        note.set_valign(gtk::Align::Center);
        note.set_visible(false);
        let stage = gtk::Overlay::new();
        stage.set_child(Some(&meter));
        stage.add_overlay(&note);
        stage.set_hexpand(true);
        root.append(&stage);

        let resume: gtk::Button = crate::app::named("GtkButton", "Resume recording");
        resume.set_visible(false);

        let stop: gtk::Button = crate::app::named("GtkButton", "Stop and insert text");
        stop.set_child(Some(&images.icon_image(Icon::Square, "#f4f4f6", 12)));
        stop.set_tooltip_text(Some("Stop and insert into draft"));
        stop.add_css_class("recording-stop");
        stop.set_valign(gtk::Align::Center);
        root.append(&stop);

        let send: gtk::Button = crate::app::named("GtkButton", "Finish and send");
        send.set_child(Some(&images.icon_image(Icon::ArrowUp, "#090a0c", 16)));
        send.set_tooltip_text(Some("Finish and send"));
        send.add_css_class("recording-send");
        send.set_valign(gtk::Align::Center);
        root.append(&send);

        Self {
            root,
            play,
            play_face,
            draft_preview,
            timer,
            meter,
            note,
            resume,
            discard,
            stop,
            send,
        }
    }
}

impl DictationRow {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        root.add_css_class("dictation-row");
        root.set_visible(false);
        let text = label("", &["small", "error"]);
        text.set_wrap(true);
        text.set_xalign(0.0);
        root.append(&text);
        let small = |name: &str| {
            let button = gtk::Button::with_label(name);
            button.add_css_class("small-button");
            button.set_valign(gtk::Align::Center);
            root.append(&button);
            button
        };
        let retry = small("Retry");
        let keep = small("Keep as voice note");
        let drop = small("Discard");
        Self {
            root,
            text,
            retry,
            keep,
            drop,
        }
    }
}

impl Composer {
    fn new(images: &Images, thread: bool) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("composer");
        // Over its conversation's end: no border or ring (style.css).
        root.add_css_class("floating");
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        chips.add_css_class("chips");
        chips.set_visible(false);
        let chip_scroller = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&chips)
            .build();
        // Hidden with its chips.
        chips
            .bind_property("visible", &chip_scroller, "visible")
            .sync_create()
            .build();
        root.append(&chip_scroller);
        // As web and egui: the draft's link card sits under its text.
        let preview = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        preview.add_css_class("composer-preview");
        preview.set_halign(gtk::Align::Start);
        preview.set_visible(false);
        let dictation = DictationRow::new();
        root.append(&dictation.root);
        let sends = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sends.set_visible(false);
        root.append(&sends);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.add_css_class("composer-line");
        root.append(&line);
        let recording = RecordingBar::new(images);
        root.append(&recording.root);
        root.append(&preview);
        let attach: gtk::Button = crate::app::named("GtkButton", "Attach files");
        attach.set_child(Some(&images.icon_image(Icon::Plus, "#b9bcbe", 18)));
        attach.set_tooltip_text(Some("Attach files"));
        attach.set_valign(gtk::Align::End);
        attach.add_css_class("flat");
        attach.add_css_class("composer-tool");
        line.append(&attach);
        // As web, which names each by its placeholder: two fields both
        // called "Message" would be ambiguous to a screen reader.
        let view: gtk::TextView = crate::app::named(
            "GtkTextView",
            if thread { "Reply to thread" } else { "Message" },
        );
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_hexpand(true);
        let rich = crate::composing::attach(&view, &root);
        let placeholder = label("", &["placeholder"]);
        placeholder.set_can_target(false);
        placeholder.set_valign(gtk::Align::Start);
        placeholder.set_ellipsize(pango::EllipsizeMode::End);
        let field = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(200)
            .child(&view)
            .hexpand(true)
            .build();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&field));
        overlay.add_overlay(&placeholder);
        overlay.set_hexpand(true);
        // A single line sits centred on the buttons; taller text fills the
        // row and the buttons stay at its foot.
        overlay.set_valign(gtk::Align::Center);
        line.append(&overlay);
        let gif: gtk::Button = crate::app::named("GtkButton", "Send a GIF");
        gif.set_child(Some(&images.icon_image(Icon::Gif, "#b9bcbe", 18)));
        gif.set_tooltip_text(Some("Send a GIF"));
        gif.set_valign(gtk::Align::End);
        gif.add_css_class("flat");
        gif.add_css_class("composer-tool");
        gif.set_visible(false);
        line.append(&gif);
        let emoji: gtk::Button = crate::app::named("GtkButton", "Insert emoji");
        emoji.set_child(Some(&images.icon_image(Icon::Smile, "#b9bcbe", 18)));
        emoji.set_tooltip_text(Some("Insert emoji"));
        emoji.set_valign(gtk::Align::End);
        emoji.add_css_class("flat");
        emoji.add_css_class("composer-tool");
        line.append(&emoji);
        let mic: gtk::Button = crate::app::named("GtkButton", "Dictate");
        let mic_face = gtk::Stack::new();
        mic_face.add_named(&images.icon_image(Icon::Mic, "#b9bcbe", 18), Some("mic"));
        let mic_busy = gtk::Spinner::new();
        mic_busy.set_size_request(16, 16);
        mic_face.add_named(&mic_busy, Some("busy"));
        mic.set_child(Some(&mic_face));
        mic.set_tooltip_text(Some("Dictate"));
        mic.set_valign(gtk::Align::End);
        mic.add_css_class("flat");
        mic.add_css_class("composer-tool");
        line.append(&mic);
        let schedule: gtk::Button = crate::app::named("GtkButton", "Schedule message");
        schedule.set_child(Some(&images.icon_image(Icon::Clock, "#b9bcbe", 18)));
        schedule.set_tooltip_text(Some("Schedule message"));
        schedule.set_valign(gtk::Align::End);
        schedule.add_css_class("flat");
        schedule.add_css_class("composer-tool");
        schedule.set_visible(false);
        line.append(&schedule);
        let schedule_allowed = Rc::new(Cell::new(false));
        let schedule_check: Rc<dyn Fn()> = {
            let (button, field, shown, allowed) = (
                schedule.clone(),
                view.clone(),
                chips.clone(),
                schedule_allowed.clone(),
            );
            Rc::new(move || {
                // Schedule lives inside the `+` menu instead of a separate composer clock button.
                let visible = !thread && allowed.get();
                let enabled = visible && (has_text(&field.buffer()) || shown.is_visible());
                button.set_visible(false);
                button.set_sensitive(enabled);
                button.set_tooltip_text(Some(if enabled {
                    "Schedule message"
                } else {
                    "Type a message to schedule"
                }));
            })
        };
        let check = schedule_check.clone();
        view.buffer().connect_changed(move |_| check());
        let check = schedule_check.clone();
        chips.connect_visible_notify(move |_| check());
        let empty = placeholder.clone();
        let counter = label("", &["small", "muted", "composer-counter"]);
        counter.set_halign(gtk::Align::End);
        counter.set_visible(false);
        let counter_ref = counter.clone();
        view.buffer().connect_changed(move |buffer| {
            let count = buffer.char_count();
            empty.set_visible(count == 0);
            if count >= 3000 {
                let formatted = format!("{count}");
                let with_commas = if formatted.len() > 3 {
                    let split = formatted.len() - 3;
                    format!("{},{}", &formatted[..split], &formatted[split..])
                } else {
                    formatted
                };
                counter_ref.set_label(&format!("{with_commas} / 4,000"));
                if count >= 4000 {
                    counter_ref.add_css_class("error");
                    counter_ref.remove_css_class("muted");
                } else {
                    counter_ref.remove_css_class("error");
                    counter_ref.add_css_class("muted");
                }
                counter_ref.set_visible(true);
            } else if counter_ref.is_visible() {
                counter_ref.set_visible(false);
            }
        });
        root.append(&counter);
        let broadcast: gtk::CheckButton =
            crate::app::named("GtkCheckButton", "Also send to channel");
        broadcast.add_css_class("broadcast");
        // "Also send to" and the destination in bold (`app` names it).
        broadcast.set_child(Some(&gtk::Label::new(None)));
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let (mut send, mut mic_slot, mut recheck) = (None, None, None);
        let unconfirmed = Rc::new(Cell::new(false));
        if thread {
            outer.add_css_class("thread-composer");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("broadcast-row");
            broadcast.set_hexpand(true);
            row.append(&broadcast);
            let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.append(&slot);
            outer.append(&row);
            let input = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            root.set_hexpand(true);
            input.append(&root);
            let button: gtk::Button = crate::app::named("GtkButton", "Send reply");
            // A soft glow once there is something to send (CSS `.ready`), else muted.
            let icon = images.icon_image(Icon::Send, "#b9bcbe", 16);
            icon.set_halign(gtk::Align::Center);
            icon.set_valign(gtk::Align::Center);
            button.set_child(Some(&icon));
            button.set_tooltip_text(Some("Send reply"));
            button.add_css_class("send-reply");
            button.set_valign(gtk::Align::End);
            // A click leaves the caret in the field, which keeps it as the
            // sent reply clears and the button hides.
            button.set_focus_on_click(false);
            // Hidden while there is nothing to send; it fades in when there is.
            button.set_visible(false);
            arrive(&button);
            input.append(&button);
            outer.append(&input);
            let ready = {
                let (button, field, shown, voice, retry) = (
                    button.clone(),
                    view.clone(),
                    chips.clone(),
                    sends.clone(),
                    unconfirmed.clone(),
                );
                move || {
                    button.set_visible(
                        has_text(&field.buffer())
                            || shown.is_visible()
                            || voice.is_visible()
                            || retry.get(),
                    );
                    let some = field.buffer().char_count() > 0 || shown.is_visible();
                    if some == button.has_css_class("ready") {
                        return;
                    }
                    if some {
                        button.add_css_class("ready");
                    } else {
                        button.remove_css_class("ready");
                    }
                }
            };
            let changed = ready.clone();
            view.buffer().connect_changed(move |_| changed());
            let staged = ready.clone();
            chips.connect_visible_notify(move |_| staged());
            let voice = ready.clone();
            sends.connect_visible_notify(move |_| voice());
            recheck = Some(Rc::new(ready) as Rc<dyn Fn()>);
            send = Some(button);
            mic_slot = Some(slot);
        } else {
            outer.append(&root);
        }
        Self {
            outer,
            send,
            unconfirmed,
            recheck,
            mic_slot,
            root,
            chips,
            attach,
            view,
            rich,
            placeholder,
            gif,
            broadcast,
            preview,
            line,
            mic,
            mic_face,
            mic_busy,
            emoji,
            schedule,
            schedule_allowed,
            schedule_check,
            recording,
            dictation,
            sends,
        }
    }

    /// Whether the clock may show: a joined conversation's own composer
    /// with no edit set (a reply schedules as a reply).
    pub fn set_schedule_allowed(&self, allowed: bool) {
        if self.schedule_allowed.replace(allowed) != allowed {
            (self.schedule_check)();
        }
    }

    /// The draft's source, hidden delimiters included.
    pub fn text(&self) -> String {
        let buffer = self.view.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string()
    }

    /// Whether this composer's last send failed with an unknown outcome and
    /// waits to be retried, which keeps Send shown with an empty draft.
    pub fn set_unconfirmed(&self, waiting: bool) {
        if self.unconfirmed.replace(waiting) != waiting
            && let Some(recheck) = &self.recheck
        {
            recheck();
        }
    }
}

/// Whether a draft has text to send: anything but whitespace, its hidden
/// delimiters included, as its send reads it.
pub fn has_text(buffer: &gtk::TextBuffer) -> bool {
    !buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .trim()
        .is_empty()
}

/// A message list: the store, the virtualized view and its scroller.
pub struct List {
    pub store: gio::ListStore,
    pub view: gtk::ListView,
    pub scroller: gtk::ScrolledWindow,
    pub jump: JumpButton,
}

/// "You’re viewing older messages" (`caper_client::jump`): a toast centered
/// over the bottom of its list, in the list's overlay, taking no layout
/// space: its label (or "3 new messages") and a primary "Jump to latest".
pub struct JumpButton {
    pub toast: gtk::Box,
    pub button: gtk::Button,
    label: gtk::Label,
    shown: Cell<caper_client::jump::Jump>,
}

impl JumpButton {
    fn new() -> Self {
        let toast = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        toast.add_css_class("jump-latest");
        toast.set_halign(gtk::Align::Center);
        toast.set_valign(gtk::Align::End);
        // Never wider than the list less 12px a side.
        toast.set_margin_start(12);
        toast.set_margin_end(12);
        // A narrow thread panel wraps the label rather than cutting it off.
        let label = gtk::Label::new(None);
        label.set_wrap(true);
        label.set_wrap_mode(pango::WrapMode::WordChar);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        toast.append(&label);
        // Its name, renamed with the count, is not its label's text.
        let button = gtk::Button::new();
        crate::app::show_text(&button, caper_client::jump::BUTTON);
        button.add_css_class("primary");
        button.set_valign(gtk::Align::Center);
        toast.append(&button);
        toast.set_visible(false);
        arrive(&toast);
        let jump = Self {
            toast,
            button,
            label,
            shown: Cell::default(),
        };
        jump.label(caper_client::jump::Jump::default());
        jump
    }

    pub fn state(&self) -> caper_client::jump::Jump {
        self.shown.get()
    }

    /// Shows `jump`; only what changed is touched.
    pub fn show(&self, jump: caper_client::jump::Jump) {
        let before = self.shown.replace(jump);
        if before == jump {
            return;
        }
        if before.count != jump.count {
            self.label(jump);
        }
        self.toast.set_visible(jump.shown);
    }

    fn label(&self, jump: caper_client::jump::Jump) {
        self.label.set_label(&jump.text());
        if jump.unread() {
            self.toast.add_css_class("unread");
        } else {
            self.toast.remove_css_class("unread");
        }
        crate::app::rename(self.button.upcast_ref(), &jump.name());
    }
}

/// "3 unread messages" (`caper_client::unread_banner`): a strip centered
/// over the top of the message list, in the list's overlay while the visit's first unread message
/// is above the viewport or not loaded yet, with a primary "Jump to unread"
/// (or "Load unread") and "Mark as read".
pub struct UnreadBanner {
    pub strip: gtk::Box,
    pub jump: gtk::Button,
    pub dismiss: gtk::Button,
    label: gtk::Label,
    shown: RefCell<Option<caper_client::unread_banner::Banner>>,
}

impl UnreadBanner {
    fn new() -> Self {
        use caper_client::unread_banner as unread;
        // Named "Unread messages" for AT-SPI, as web's region.
        let strip: gtk::Box = crate::app::named("GtkBox", unread::NAME);
        strip.set_spacing(12);
        strip.add_css_class("unread-banner");
        strip.set_valign(gtk::Align::Start);
        strip.set_halign(gtk::Align::Center);
        strip.set_margin_top(10);
        strip.set_margin_start(12);
        strip.set_margin_end(12);
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(pango::EllipsizeMode::End);
        strip.append(&label);
        let jump = gtk::Button::with_label(unread::JUMP);
        jump.add_css_class("primary");
        jump.set_valign(gtk::Align::Center);
        strip.append(&jump);
        let dismiss = gtk::Button::with_label(unread::MARK_READ);
        dismiss.add_css_class("unread-dismiss");
        dismiss.set_valign(gtk::Align::Center);
        strip.append(&dismiss);
        strip.set_visible(false);
        arrive(&strip);
        Self {
            strip,
            jump,
            dismiss,
            label,
            shown: RefCell::default(),
        }
    }

    pub fn state(&self) -> Option<caper_client::unread_banner::Banner> {
        self.shown.borrow().clone()
    }

    /// Shows `banner`, or hides the strip; only what changed is touched.
    pub fn show(&self, banner: Option<caper_client::unread_banner::Banner>) {
        if *self.shown.borrow() == banner {
            return;
        }
        if let Some(banner) = &banner {
            self.label.set_label(&banner.text());
            self.jump.set_label(banner.button());
            self.jump.set_sensitive(banner.enabled());
        }
        self.strip.set_visible(banner.is_some());
        *self.shown.borrow_mut() = banner;
    }
}

impl List {
    /// `spare` rows are built ahead for pages of history (`rows::factory`).
    fn new(name: &str, images: &Rc<Images>, handler: rows::Handler, spare: usize) -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let view: gtk::ListView = crate::app::named("GtkListView", name);
        view.set_model(Some(&gtk::NoSelection::new(Some(store.clone()))));
        view.set_factory(Some(&rows::factory(images.clone(), handler, spare)));
        view.add_css_class("messages");
        // A focused row's Shift+F10 or Menu key opens its menu, as a right
        // click does (`rows::connect`).
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(|keys, key, _, modifiers| {
            let row = keys
                .widget()
                .and_then(|view| view.root())
                .and_then(|window| window.focus())
                .filter(|focus| focus.parent() == keys.widget())
                .and_then(|item| item.first_child());
            match row {
                Some(row) if rows::is_menu_key(key, modifiers) => {
                    let _ = row.activate_action("row-keys.menu", None);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        view.add_controller(keys);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&view)
            .build();
        crate::wheel::attach(&scroller);
        Self {
            store,
            view,
            scroller,
            jump: JumpButton::new(),
        }
    }
}

pub struct Ui {
    pub window: gtk::ApplicationWindow,
    /// "Zoom N%", shown briefly at the top right when the zoom changes.
    pub zoom_notice: gtk::Label,
    pub pages: gtk::Stack,
    pub steps: gtk::Stack,
    pub signin_actions: gtk::Stack,
    pub email: gtk::Entry,
    pub email_button: LoginAction,
    pub code: gtk::Entry,
    pub code_button: LoginAction,
    pub last_attempt: gtk::Label,
    pub spam_hint: gtk::Label,
    pub resend: gtk::Button,
    pub other_email: gtk::Button,
    pub code_hint: gtk::Label,
    pub signin_status: gtk::Label,
    pub signin_error: gtk::Label,
    /// The first-space page: a signed-in account with no spaces names one.
    pub first_name: gtk::Entry,
    pub first_create: gtk::Button,
    pub first_join: gtk::Button,
    pub first_directs: gtk::Button,
    pub first_limit: gtk::Label,
    pub first_error: gtk::Label,
    pub first_logout: gtk::Button,
    /// "Notifications" on the first-space page.
    pub first_inbox: gtk::Button,
    pub rail: gtk::Box,
    /// Space tiles, invitations and create/join at the top of the rail.
    pub rail_spaces: gtk::Box,
    /// The selected space's glow behind the rail; its host shows and hides
    /// in place of the rail.
    pub rail_glow: std::rc::Rc<crate::glow::RailGlow>,
    /// Narrow windows: Browse in the conversation header, Close navigation
    /// in Browse, and the member list's drawer (`app::narrow`).
    pub browse: gtk::Button,
    pub browse_close: gtk::Button,
    pub members_drawer: gtk::Revealer,
    pub members_backdrop: gtk::Box,
    pub space_name: gtk::Label,
    /// The official Caper space's check beside its name.
    pub space_official: gtk::Image,
    pub space_header: gtk::Button,
    pub new_channel: gtk::Button,
    /// Owners: egui's "Channel options" (…): Create channel, Collapse channels.
    pub channel_options: gtk::Button,
    /// "Toggle channels": collapsed, only the open channel and channels with live voice show.
    pub channels_toggle: gtk::Button,
    pub channels_count: gtk::Label,
    pub channel_invites: gtk::Box,
    pub channels: gtk::ListBox,
    /// "Message requests" (its first row toggles) and the incoming requests.
    pub requests: gtk::ListBox,
    /// Pinned in the rail footer: a bell (or bell-off while Do Not Disturb is
    /// on) with an unread badge overlay; opens the notifications inbox.
    pub inbox: gtk::Button,
    pub inbox_count: gtk::Label,
    pub directs: gtk::ListBox,
    /// The bottom sidebar card holding the attached voice drawer above the
    /// account dock.
    pub account_panel: gtk::Box,
    pub account_profile: gtk::Button,
    pub account_avatar: AvatarView,
    pub account_name: gtk::Label,
    /// "Do Not Disturb" under your name and the moon badge on your avatar.
    pub account_status: gtk::Label,
    pub account_moon: gtk::Box,
    pub settings: gtk::Button,
    pub new_direct: gtk::Button,
    /// The attached voice drawer inside the top of `account_panel`, and the
    /// dock's voice toggles.
    pub call_card: gtk::Box,
    /// "Update available" above the account bar.
    pub update_dock: gtk::Button,
    pub mic: gtk::Button,
    pub deafen: gtk::Button,
    pub input_options: gtk::Button,
    pub output_options: gtk::Button,
    /// The header's Join voice, Switch here, Joining… or Leave voice.
    pub voice_join: gtk::Button,
    pub direct_call: gtk::Button,
    /// An incoming DM call: the caller, Accept and Decline.
    pub incoming_call: gtk::Box,
    pub visit_back: gtk::Button,
    /// Team accounts: Feedback icon button in the rail footer, with its
    /// waiting badge overlay.
    pub feedback: gtk::Button,
    pub feedback_item: gtk::Overlay,
    pub feedback_waiting: gtk::Label,
    pub feedback_page: gtk::Box,
    /// A DM's person, before its name (as desktop).
    pub channel_avatar: AvatarView,
    /// A group DM's two faces in place of `channel_avatar`.
    pub channel_group: GroupAvatarView,
    /// A group DM's Group settings, in the header at every width.
    pub group_settings: gtk::Button,
    pub channel_title: gtk::Label,
    /// Clickable peer name dropdown in a 1:1 DM header (Invite to space / Block).
    pub channel_title_button: gtk::Button,
    pub channel_title_menu_label: gtk::Label,
    pub status: gtk::Label,
    pub search_button: gtk::Button,
    pub search_placeholder: gtk::Label,
    pub pins_button: gtk::Button,
    pub members_toggle: gtk::ToggleButton,
    pub members_panel: gtk::Box,
    /// Sidebar | the rest, and conversation | members (`app::panes`).
    pub split: gtk::Paned,
    /// Channels above, Direct messages below.
    pub sidebar_lists: gtk::Paned,
    pub content_split: gtk::Paned,
    pub members_title: gtk::Label,
    pub members_count: gtk::Label,
    pub member_search_button: gtk::Button,
    pub members_close: gtk::Button,
    pub member_search: gtk::SearchEntry,
    pub members: gtk::ListBox,
    /// The member list's scroller: its end loads a large space's next page.
    pub members_scroll: gtk::ScrolledWindow,
    pub list: List,
    /// "3 unread messages" over the top of `list`.
    pub unread: UnreadBanner,
    pub error: gtk::Label,
    /// The banner's way to try again: Retry, Try again or Reconnect.
    pub error_retry: gtk::Button,
    /// Over an empty conversation: "No messages yet." and its note, or
    /// "No joined channels" with Create channel for owners.
    pub empty: gtk::Box,
    pub empty_caper: gtk::DrawingArea,
    pub empty_icon: gtk::Image,
    pub empty_title: gtk::Label,
    pub empty_note: gtk::Label,
    pub empty_action: gtk::Button,
    /// "Message <owner>" when the space has no channels to browse.
    pub empty_message: gtk::Button,
    pub empty_message_label: gtk::Label,
    /// "Invite people" in a solo space's empty channel.
    pub empty_invite: gtk::Button,
    pub compose_bar: gtk::Box,
    pub compose_arrow: gtk::Image,
    pub compose_label: gtk::Label,
    /// A reply's quoted text, under its "Replying to" heading.
    pub compose_excerpt: gtk::Label,
    /// Clickable bottom shelf for all attachments, GIFs, voice and embeds on the quoted message.
    pub compose_shelf: gtk::Box,
    pub compose_cancel: gtk::Button,
    /// After an edit failed (another device changed the message): its
    /// latest text replaces the draft, as desktop's editor.
    pub compose_reload: gtk::Button,
    pub composer: Composer,
    pub composer_error: gtk::Label,
    /// `Scheduled for tomorrow at 9:00 AM.`, briefly, after scheduling.
    pub schedule_note: gtk::Label,
    /// Above the composer while the conversation has pending or failed
    /// scheduled messages (`1 scheduled message · Tomorrow at 9:00 AM`);
    /// it collapses and reopens their list, under it.
    pub scheduled_bar: gtk::Button,
    pub scheduled_label: gtk::Label,
    /// The list's rows (`scheduling`), in a scroller that stops growing.
    pub scheduled_scroller: gtk::ScrolledWindow,
    pub scheduled_list: gtk::Box,
    pub typing: gtk::Label,
    /// A lone typist's status emoji before `typing`.
    pub typing_emojis: gtk::Box,
    /// A jump's window short of the live end: "Load newer messages" at the
    /// end of the list, clear of the toast floating over it.
    pub newer_bar: gtk::Box,
    pub load_newer: gtk::Button,
    pub join_bar: gtk::Box,
    pub join_label: gtk::Label,
    pub join: gtk::Button,
    /// In place of the composer: an incoming request's Accept, Decline and
    /// Block, or Unblock for someone you blocked.
    pub request: RequestBar,
    pub thread_panel: gtk::Box,
    /// The conversation and the thread beside it.
    pub thread_split: gtk::Paned,
    /// The conversation (and the narrow member drawer over it).
    pub stage: gtk::Overlay,
    /// "in #channel" or "with Name", under "Thread".
    pub thread_place: gtk::Label,
    pub conversation: gtk::Box,
    /// Screen shares in your call, above its conversation (`app::screens`).
    pub screen_shares: gtk::Box,
    pub drop: crate::file_drop::Overlay,
    pub thread_drop: crate::file_drop::Overlay,
    pub thread_sub: gtk::Button,
    pub thread_close: gtk::Button,
    /// A narrow thread's way back, as desktop: "Back to channel", or "Back
    /// to conversation" in a DM (GTK 4.8 can't rename one button).
    pub thread_back: [gtk::Button; 2],
    pub thread_list: List,
    pub thread_composer: Composer,
    pub thread_error: gtk::Label,
    /// The thread's own "Replying to" bar: a reply inside a thread quotes
    /// one of its messages, so it never borrows the channel composer's.
    pub thread_reply_bar: gtk::Box,
    pub thread_reply_arrow: gtk::Image,
    pub thread_reply_label: gtk::Label,
    pub thread_reply_excerpt: gtk::Label,
    pub thread_reply_shelf: gtk::Box,
    pub thread_reply_cancel: gtk::Button,
}

impl Ui {
    pub fn build(
        application: &gtk::Application,
        images: &Rc<Images>,
        main_rows: rows::Handler,
        thread_rows: rows::Handler,
        on_report_squishes: Rc<dyn Fn(u32, u32)>,
    ) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title("Caper")
            .default_width(1440)
            .default_height(900)
            .build();
        window.add_css_class("caper");
        let pages = gtk::Stack::new();
        pages.set_transition_type(gtk::StackTransitionType::Crossfade);
        pages.set_transition_duration(200);

        let loading = crate::squishy::build_loading_page(on_report_squishes.clone());
        pages.add_named(&loading, Some("loading"));

        // Sign-in, as desktop: the wordmark over a 440px column (email,
        // then the emailed code), its action right-aligned under the field.
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.add_css_class("signin-column");
        column.set_halign(gtk::Align::Center);
        column.set_size_request(440, -1);
        // GTK 4.8 doesn't name a picture after its alternative text.
        let signin_wordmark: gtk::Picture = crate::app::named("GtkPicture", "Caper");
        if let Some(texture) = crate::images::wordmark(132, 35) {
            signin_wordmark.set_paintable(Some(&texture));
        }
        signin_wordmark.set_size_request(132, 35);
        signin_wordmark.set_can_shrink(true);
        signin_wordmark.set_content_fit(gtk::ContentFit::ScaleDown);
        signin_wordmark.set_alternative_text(Some("Caper"));
        let signin_wordmark_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        signin_wordmark_line.add_css_class("wordmark");
        signin_wordmark_line.set_halign(gtk::Align::Start);
        signin_wordmark_line.append(&wordmark_egg(
            &signin_wordmark,
            &window,
            &on_report_squishes,
        ));
        column.append(&signin_wordmark_line);
        let steps = gtk::Stack::new();
        steps.set_vhomogeneous(false);
        let step = |title: &str, intro: &gtk::Label, field: &str, entry: &gtk::Entry| {
            let step = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let title = label(title, &["first-title"]);
            title.set_xalign(0.0);
            step.append(&title);
            intro.add_css_class("signin-intro");
            intro.set_wrap(true);
            intro.set_xalign(0.0);
            // Wrapped labels ask for their whole text's width; keep 440px.
            intro.set_max_width_chars(44);
            step.append(intro);
            let field = label(field, &["field", "signin-field"]);
            field.set_xalign(0.0);
            // The label names the field for assistive technologies.
            field.set_mnemonic_widget(Some(entry));
            step.append(&field);
            entry.add_css_class("signin-entry");
            step.append(entry);
            step
        };
        let email = gtk::Entry::builder()
            .placeholder_text("you@example.com")
            .input_purpose(gtk::InputPurpose::Email)
            .build();
        let intro = label(
            "Enter your email to sign in or create an account.",
            &["muted"],
        );
        steps.add_named(
            &step("Welcome to Caper", &intro, "Email address", &email),
            Some("email"),
        );
        let code = gtk::Entry::builder()
            .placeholder_text("e.g. ABC234")
            .build();
        let code_hint = label("", &["muted"]);
        steps.add_named(
            &step("Check your email", &code_hint, "Sign-in code", &code),
            Some("code"),
        );
        column.append(&steps);
        let signin_error = label("", &["error", "signin-error"]);
        signin_error.set_wrap(true);
        signin_error.set_xalign(0.0);
        column.append(&signin_error);
        let signin_status = label("", &["muted", "signin-status"]);
        signin_status.set_wrap(true);
        signin_status.set_xalign(0.0);
        column.append(&signin_status);
        let last_attempt = label(
            "One try left — double-check your code before continuing.",
            &["field", "signin-status"],
        );
        last_attempt.set_wrap(true);
        last_attempt.set_xalign(0.0);
        column.append(&last_attempt);
        let actions = gtk::Stack::new();
        actions.set_vhomogeneous(false);
        let email_button = LoginAction::new(images, "Email me a code", false);
        actions.add_named(&email_button.button, Some("email"));
        let code_actions = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let code_button = LoginAction::new(images, "Continue", true);
        code_actions.append(&code_button.button);
        let links = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        links.add_css_class("signin-links");
        let other_email = gtk::Button::with_label("Use a different email");
        other_email.add_css_class("flat");
        let resend = gtk::Button::with_label("Resend code");
        resend.add_css_class("flat");
        links.append(&other_email);
        links.append(&resend);
        code_actions.append(&links);
        // Filled in while resends wait for the server (`App::render_resend`).
        let spam_hint = label("", &["muted", "signin-spam"]);
        spam_hint.set_wrap(true);
        spam_hint.set_xalign(0.0);
        code_actions.append(&spam_hint);
        actions.add_named(&code_actions, Some("code"));
        column.append(&actions);
        let signin = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&column)
            .build();
        signin.add_css_class("signin");
        pages.add_named(&signin, Some("signin"));

        // Web's first-space page.
        let first = gtk::Box::new(gtk::Orientation::Vertical, 0);
        first.add_css_class("first-space");
        first.set_halign(gtk::Align::Center);
        first.set_size_request(440, -1);
        // GTK 4.8 doesn't name a picture after its alternative text.
        let wordmark: gtk::Picture = crate::app::named("GtkPicture", "Caper");
        if let Some(texture) = crate::images::wordmark(132, 35) {
            wordmark.set_paintable(Some(&texture));
        }
        wordmark.set_size_request(132, 35);
        wordmark.set_can_shrink(true);
        wordmark.set_content_fit(gtk::ContentFit::ScaleDown);
        wordmark.set_halign(gtk::Align::Start);
        wordmark.set_alternative_text(Some("Caper"));
        let wordmark_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        wordmark_line.add_css_class("wordmark");
        wordmark_line.set_halign(gtk::Align::Start);
        wordmark_line.append(&wordmark_egg(&wordmark, &window, &on_report_squishes));
        first.append(&wordmark_line);
        let first_inbox = gtk::Button::with_label("Notifications");
        first_inbox.add_css_class("inbox-button");
        first_inbox.set_halign(gtk::Align::Start);
        first.append(&first_inbox);
        let first_title = label("Name your space", &["first-title"]);
        first_title.set_xalign(0.0);
        first.append(&first_title);
        let first_intro = label(
            "Pick a name for your space. You can always change it later.",
            &["first-intro"],
        );
        first_intro.set_wrap(true);
        first_intro.set_xalign(0.0);
        first_intro.set_max_width_chars(44);
        first.append(&first_intro);
        let first_label = label("Space name", &["field", "plain", "first-field"]);
        first_label.set_xalign(0.0);
        first.append(&first_label);
        let first_name = gtk::Entry::builder()
            .placeholder_text("Gaming nights")
            .max_length(80)
            .build();
        first_label.set_mnemonic_widget(Some(&first_name));
        first.append(&first_name);
        let first_limit = label(
            "You have reached your space limit.",
            &["muted", "first-limit"],
        );
        first_limit.set_xalign(0.0);
        first.append(&first_limit);
        let first_error = label("", &["error", "first-error"]);
        first_error.set_wrap(true);
        first_error.set_xalign(0.0);
        first.append(&first_error);
        let first_create = gtk::Button::with_label("Create space");
        first_create.add_css_class("primary");
        first_create.add_css_class("first-create");
        first.append(&first_create);
        let first_join = gtk::Button::with_label("Join with invite link");
        first_join.add_css_class("secondary");
        first_join.set_margin_top(12);
        first.append(&first_join);
        let first_footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        first_footer.set_margin_top(24);
        let first_directs = gtk::Button::with_label("Open direct messages");
        first_directs.add_css_class("flat");
        first_directs.set_hexpand(true);
        first_directs.set_halign(gtk::Align::Start);
        let first_logout = gtk::Button::with_label("Log out");
        first_logout.add_css_class("flat");
        first_logout.add_css_class("first-logout");
        first_logout.set_halign(gtk::Align::End);
        first_footer.append(&first_directs);
        first_footer.append(&first_logout);
        first.append(&first_footer);
        let first_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&first)
            .build();
        pages.add_named(&first_scroll, Some("first-space"));

        // Chat: rail, sidebar, conversation, then members or a thread.
        let chat = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        // Hosts popovers (`app::popup`): it outlives the rows they point at.
        chat.add_css_class("popover-host");
        let rail: gtk::Box = crate::app::named("GtkBox", "Spaces");
        rail.set_orientation(gtk::Orientation::Vertical);
        rail.set_spacing(0);
        rail.add_css_class("rail");
        let rail_spaces = gtk::Box::new(gtk::Orientation::Vertical, 8);
        rail_spaces.add_css_class("rail-spaces");
        rail_spaces.set_vexpand(true);
        rail.append(&rail_spaces);
        let rail_footer = gtk::Box::new(gtk::Orientation::Vertical, 6);
        rail_footer.add_css_class("rail-footer");
        rail_footer.set_halign(gtk::Align::Center);
        let rail_footer_divider = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        rail_footer_divider.add_css_class("rail-footer-divider");
        rail_footer_divider.set_halign(gtk::Align::Center);
        rail_footer.append(&rail_footer_divider);
        let inbox: gtk::Button = crate::app::named("GtkButton", "Notifications");
        inbox.add_css_class("rail-utility");
        inbox.set_child(Some(&images.icon_image(Icon::Bell, "#b9bcbe", 18)));
        inbox.set_tooltip_text(Some("Notifications"));
        let inbox_count = label("", &["rail-badge"]);
        inbox_count.set_halign(gtk::Align::End);
        inbox_count.set_valign(gtk::Align::Start);
        inbox_count.set_can_target(false);
        inbox_count.set_visible(false);
        let inbox_item = gtk::Overlay::new();
        inbox_item.add_css_class("rail-utility-item");
        inbox_item.set_child(Some(&inbox));
        inbox_item.add_overlay(&inbox_count);
        rail_footer.append(&inbox_item);
        // The Caper team's inbox, for team members only (`app::feedback`).
        let feedback: gtk::Button = crate::app::named("GtkButton", "Feedback");
        feedback.add_css_class("rail-utility");
        feedback.set_child(Some(&images.icon_image(Icon::LifeBuoy, "#b9bcbe", 18)));
        feedback.set_tooltip_text(Some("Feedback"));
        let feedback_waiting = label("", &["rail-badge", "muted"]);
        feedback_waiting.set_halign(gtk::Align::End);
        feedback_waiting.set_valign(gtk::Align::Start);
        feedback_waiting.set_can_target(false);
        feedback_waiting.set_visible(false);
        let feedback_item = gtk::Overlay::new();
        feedback_item.add_css_class("rail-utility-item");
        feedback_item.set_child(Some(&feedback));
        feedback_item.add_overlay(&feedback_waiting);
        feedback_item.set_visible(false);
        rail_footer.append(&feedback_item);
        rail.append(&rail_footer);

        let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar.add_css_class("sidebar");
        sidebar.set_size_request(220, -1);
        // Expanding children (the account name) must not widen it.
        sidebar.set_hexpand(false);
        // The space's name opens its menu: invite, settings, leave.
        let space_header: gtk::Button = crate::app::named("GtkButton", "Space options");
        space_header.add_css_class("flat");
        space_header.add_css_class("space-header");
        let header_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let space_name = label("", &["space-name"]);
        space_name.set_ellipsize(pango::EllipsizeMode::End);
        space_name.set_hexpand(true);
        header_line.append(&space_name);
        // Named, unlike other icons: it says something the name doesn't.
        let space_official: gtk::Image = crate::app::named("GtkImage", "Official");
        if let Some(texture) = images.icon(Icon::BadgeCheck, "#77a659") {
            space_official.set_paintable(Some(&texture));
        }
        space_official.set_pixel_size(16);
        space_official.set_tooltip_text(Some("Official Caper space"));
        space_official.set_visible(false);
        header_line.append(&space_official);
        header_line.append(&images.icon_image(Icon::ChevronDown, "#b9bcbe", 16));
        space_header.set_child(Some(&header_line));
        space_header.set_hexpand(true);
        // Narrow windows: back to the conversation (`app::narrow`).
        let browse_close: gtk::Button = crate::app::named("GtkButton", "Close navigation");
        browse_close.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 18)));
        browse_close.set_tooltip_text(Some("Close navigation"));
        browse_close.add_css_class("flat");
        browse_close.set_valign(gtk::Align::Center);
        browse_close.set_visible(false);
        let space_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        space_row.append(&space_header);
        space_row.append(&browse_close);
        sidebar.append(&space_row);
        let lists = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let channel_header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let channels_toggle: gtk::Button = crate::app::named("GtkButton", "Toggle channels");
        channels_toggle.add_css_class("flat");
        channels_toggle.add_css_class("section-toggle");
        channels_toggle.set_valign(gtk::Align::End);
        let channels_title = label("Channels", &[]);
        let channels_count = label("", &["section-count"]);
        let toggle_line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        toggle_line.append(&images.icon_image(Icon::ChevronDown, "#b9bcbe", 12));
        toggle_line.append(&channels_title);
        toggle_line.append(&channels_count);
        channels_toggle.set_child(Some(&toggle_line));
        channels_toggle.set_tooltip_text(Some("Toggle channels"));
        let toggle_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        toggle_box.add_css_class("section");
        toggle_box.set_hexpand(true);
        toggle_box.append(&channels_toggle);
        channel_header.append(&toggle_box);
        let new_channel: gtk::Button = crate::app::named("GtkButton", "Create channel");
        new_channel.set_child(Some(&images.icon_image(Icon::Plus, "#b9bcbe", 16)));
        new_channel.set_tooltip_text(Some("Create channel"));
        new_channel.add_css_class("flat");
        new_channel.add_css_class("section-action");
        new_channel.set_valign(gtk::Align::End);
        channel_header.append(&new_channel);
        let channel_options: gtk::Button = crate::app::named("GtkButton", "Channel options");
        channel_options.set_child(Some(&images.icon_image(Icon::More, "#b9bcbe", 16)));
        channel_options.set_tooltip_text(Some("Channel options"));
        channel_options.add_css_class("flat");
        channel_options.add_css_class("section-action");
        channel_options.set_valign(gtk::Align::End);
        channel_header.append(&channel_options);
        lists.append(&channel_header);
        let channels: gtk::ListBox = crate::app::named("GtkListBox", "Channels");
        channels.add_css_class("channels");
        lists.append(&channels);
        // Pending private channel invitations, with Accept and Decline.
        let channel_invites = gtk::Box::new(gtk::Orientation::Vertical, 6);
        channel_invites.add_css_class("channel-invites");
        lists.append(&channel_invites);
        // As desktop: Direct messages get their own list below a line that
        // resizes the two (`panes`).
        let direct_lists = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let direct_header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let direct_title = label("Direct messages", &["section"]);
        direct_title.set_hexpand(true);
        direct_header.append(&direct_title);
        let new_direct: gtk::Button = crate::app::named("GtkButton", "New direct message");
        new_direct.set_child(Some(&images.icon_image(Icon::Plus, "#b9bcbe", 16)));
        new_direct.set_tooltip_text(Some("New direct message"));
        new_direct.add_css_class("flat");
        new_direct.add_css_class("section-action");
        new_direct.set_valign(gtk::Align::End);
        direct_header.append(&new_direct);
        direct_lists.append(&direct_header);
        let requests: gtk::ListBox = crate::app::named("GtkListBox", "Message requests");
        requests.add_css_class("channels");
        requests.set_visible(false);
        direct_lists.append(&requests);
        let directs: gtk::ListBox = crate::app::named("GtkListBox", "Direct messages");
        directs.add_css_class("channels");
        direct_lists.append(&directs);
        let scroller = |child: &gtk::Box| {
            gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(child)
                .build()
        };
        let channels_scroll = scroller(&lists);
        let directs_scroll = scroller(&direct_lists);
        let sidebar_lists: gtk::Paned =
            crate::app::named("GtkPaned", "Channel and direct message list height");
        sidebar_lists.set_orientation(gtk::Orientation::Vertical);
        sidebar_lists.add_css_class("caper-split");
        sidebar_lists.set_start_child(Some(&channels_scroll));
        sidebar_lists.set_end_child(Some(&directs_scroll));
        sidebar_lists.set_shrink_start_child(false);
        sidebar_lists.set_shrink_end_child(false);
        sidebar_lists.set_vexpand(true);
        sidebar.append(&sidebar_lists);
        // The account panel: the attached voice drawer (when in a call)
        // stacked directly over the account dock inside one raised card.
        let account_panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        account_panel.add_css_class("account-panel");
        account_panel.set_overflow(gtk::Overflow::Hidden);
        let call_card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        call_card.add_css_class("call-card");
        call_card.set_visible(false);
        account_panel.append(&call_card);
        let dock = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        dock.add_css_class("dock");
        let account_avatar = AvatarView::new(30, true);
        account_avatar.set_presence("online");
        account_avatar.quiet_presence();
        let account_name = label("", &["author"]);
        account_name.set_hexpand(true);
        account_name.set_ellipsize(pango::EllipsizeMode::End);
        // The voice toggles must not widen the sidebar.
        account_name.set_max_width_chars(10);
        account_name.set_xalign(0.0);
        let account_status = label("Do Not Disturb", &["muted", "small", "account-status"]);
        account_status.set_xalign(0.0);
        account_status.set_ellipsize(pango::EllipsizeMode::End);
        account_status.set_max_width_chars(10);
        account_status.set_visible(false);
        let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
        names.set_hexpand(true);
        names.set_valign(gtk::Align::Center);
        names.append(&account_name);
        names.append(&account_status);
        // Over the presence dot while Do Not Disturb is on.
        let account_moon = images.moon_badge();
        account_avatar.root.add_overlay(&account_moon);
        // Your avatar and name open the Profile & Status popover (status + Edit profile).
        let profile_row = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        profile_row.append(&account_avatar.root);
        profile_row.append(&names);
        let account_profile: gtk::Button = crate::app::named("GtkButton", "Profile and status");
        account_profile.set_child(Some(&profile_row));
        account_profile.set_tooltip_text(Some("Set status or edit profile"));
        account_profile.add_css_class("flat");
        account_profile.add_css_class("account-profile");
        account_profile.set_hexpand(true);
        account_profile.set_valign(gtk::Align::Center);
        let settings: gtk::Button = crate::app::named("GtkButton", "User Settings");
        settings.set_child(Some(&images.icon_image(Icon::Settings, "#b9bcbe", 18)));
        settings.set_tooltip_text(Some("User Settings"));
        settings.add_css_class("flat");
        settings.add_css_class("account-settings");
        let mic: gtk::Button = crate::app::named("GtkButton", "Mute");
        mic.set_child(Some(&images.icon_image(Icon::Mic, "#b9bcbe", 18)));
        mic.set_tooltip_text(Some("Mute"));
        mic.add_css_class("flat");
        let deafen: gtk::Button = crate::app::named("GtkButton", "Deafen");
        deafen.set_child(Some(&images.icon_image(Icon::Headphones, "#b9bcbe", 18)));
        deafen.set_tooltip_text(Some("Deafen"));
        deafen.add_css_class("flat");
        let options = |name: &str| {
            let button: gtk::Button = crate::app::named("GtkButton", name);
            let image = images.icon_image(Icon::ChevronDown, "#b9bcbe", 12);
            image.set_halign(gtk::Align::Center);
            image.set_valign(gtk::Align::Center);
            button.set_child(Some(&image));
            button.set_tooltip_text(Some(name));
            button.add_css_class("flat");
            button.add_css_class("device-options");
            button
        };
        let input_options = options("Input Options");
        let output_options = options("Output Options");
        dock.append(&account_profile);
        let audio = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        audio.append(&split(&mic, &input_options));
        audio.append(&split(&deafen, &output_options));
        dock.append(&audio);
        dock.append(&settings);
        // A known update, above the account panel: opens its review.
        let update_dock = gtk::Button::with_label("Update available");
        update_dock.add_css_class("update-dock");
        update_dock.set_visible(false);
        sidebar.append(&crate::update_shine::shine(&update_dock));
        account_panel.append(&dock);
        sidebar.append(&account_panel);
        let rail_glow = crate::glow::RailGlow::new(
            &rail,
            &sidebar,
            &space_row,
            &channels_scroll,
            &directs_scroll,
            &sidebar_lists,
        );
        chat.append(&rail_glow.host);

        let conversation = gtk::Box::new(gtk::Orientation::Vertical, 0);
        conversation.add_css_class("conversation");
        conversation.set_hexpand(true);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        header.add_css_class("header");
        // Narrow windows: Browse opens the spaces and channels.
        let browse: gtk::Button = crate::app::named("GtkButton", "Browse");
        browse.set_child(Some(&images.icon_image(Icon::Menu, "#b9bcbe", 18)));
        browse.set_tooltip_text(Some("Browse"));
        browse.add_css_class("flat");
        browse.set_valign(gtk::Align::Center);
        browse.set_visible(false);
        header.append(&browse);
        let channel_avatar = AvatarView::new(28, false);
        channel_avatar.root.set_valign(gtk::Align::Center);
        channel_avatar.root.set_visible(false);
        header.append(&channel_avatar.root);
        let channel_group = GroupAvatarView::new(28);
        channel_group.root.set_valign(gtk::Align::Center);
        channel_group.root.set_visible(false);
        header.append(&channel_group.root);
        let channel_title = label("", &["channel-title"]);
        header.append(&channel_title);
        let channel_title_button: gtk::Button =
            crate::app::named("GtkButton", "Conversation options");
        channel_title_button.add_css_class("flat");
        channel_title_button.add_css_class("dm-title-button");
        channel_title_button.set_valign(gtk::Align::Center);
        let channel_title_menu_label = label("", &["channel-title"]);
        let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        title_row.append(&channel_title_menu_label);
        title_row.append(&images.icon_image(Icon::ChevronDown, "#b9bcbe", 14));
        channel_title_button.set_child(Some(&title_row));
        channel_title_button.set_visible(false);
        header.append(&channel_title_button);
        let status = label("", &["muted", "status"]);
        header.append(&status);
        let search_button: gtk::Button = crate::app::named("GtkButton", "Search");
        let search_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        search_box.append(&images.icon_image(Icon::Search, "#b9bcbe", 15));
        let search_placeholder = label("Search", &["muted", "header-search-placeholder"]);
        search_placeholder.set_hexpand(true);
        search_placeholder.set_xalign(0.0);
        search_placeholder.set_ellipsize(gtk::pango::EllipsizeMode::End);
        search_box.append(&search_placeholder);
        let search_kbd = label("Ctrl+F", &["muted", "header-search-kbd"]);
        search_box.append(&search_kbd);
        search_button.set_child(Some(&search_box));
        search_button.set_tooltip_text(Some("Search (Ctrl+F)"));
        search_button.set_valign(gtk::Align::Center);
        search_button.set_hexpand(true);
        search_button.add_css_class("header-search-bar");
        header.append(&search_button);
        // A feedback visit's way back: "Back to feedback" or "Close".
        let visit_back = gtk::Button::with_label("Back to feedback");
        visit_back.set_valign(gtk::Align::Center);
        visit_back.set_visible(false);
        header.append(&visit_back);
        let voice_join: gtk::Button = crate::app::named("GtkButton", "Join voice");
        crate::app::show_text(&voice_join, "Join voice");
        voice_join.add_css_class("primary");
        voice_join.add_css_class("voice-join");
        voice_join.set_valign(gtk::Align::Center);
        voice_join.set_visible(false);
        header.append(&voice_join);
        // A callable DM's Call, or "2 in call · Join" (`app::call`).
        let direct_call: gtk::Button = crate::app::named("GtkButton", "Call");
        direct_call.add_css_class("direct-call");
        direct_call.set_valign(gtk::Align::Center);
        direct_call.set_visible(false);
        header.append(&direct_call);
        let pins_button: gtk::Button = crate::app::named("GtkButton", "Pins");
        pins_button.set_child(Some(&images.icon_image(Icon::Pin, "#f3f4f5", 18)));
        pins_button.set_tooltip_text(Some("Pins"));
        pins_button.set_valign(gtk::Align::Center);
        pins_button.add_css_class("flat");
        header.append(&pins_button);
        let group_settings: gtk::Button = crate::app::named("GtkButton", "Group settings");
        group_settings.set_child(Some(&images.icon_image(Icon::Settings, "#f3f4f5", 18)));
        group_settings.set_tooltip_text(Some("Group settings"));
        group_settings.set_valign(gtk::Align::Center);
        group_settings.add_css_class("flat");
        group_settings.set_visible(false);
        header.append(&group_settings);
        let members_toggle: gtk::ToggleButton = crate::app::named("GtkToggleButton", "Members");
        members_toggle.set_child(Some(&images.icon_image(Icon::Users, "#f3f4f5", 18)));
        members_toggle.set_tooltip_text(Some("Members"));
        members_toggle.set_active(true);
        members_toggle.set_valign(gtk::Align::Center);
        members_toggle.add_css_class("flat");
        header.append(&members_toggle);
        conversation.append(&header);

        let error = label("", &["error", "banner"]);
        error.set_wrap(true);
        error.set_hexpand(true);
        error.set_xalign(0.0);
        let error_retry = gtk::Button::with_label("Retry");
        error_retry.add_css_class("inline");
        error_retry.set_valign(gtk::Align::Center);
        error_retry.set_visible(false);
        let error_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        error_bar.add_css_class("error-bar");
        error_bar.append(&error);
        error_bar.append(&error_retry);
        error
            .bind_property("visible", &error_bar, "visible")
            .sync_create()
            .build();
        conversation.append(&error_bar);
        let screen_shares = gtk::Box::new(gtk::Orientation::Vertical, 10);
        screen_shares.add_css_class("screen-shares");
        screen_shares.set_visible(false);
        conversation.append(&screen_shares);
        let list = List::new("Messages", images, main_rows, 64);
        // As desktop: a short conversation sits by the composer.
        list.view.set_valign(gtk::Align::End);
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 8);
        empty.add_css_class("empty-state");
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        empty.set_visible(false);
        let empty_caper = crate::squishy::build_squishy_area(144, on_report_squishes);
        empty_caper.set_visible(false);
        let empty_icon = images.icon_image(Icon::Hash, "#db6849", 32);
        empty_icon.set_visible(false);
        let empty_title = label("", &["empty-title"]);
        empty_title.set_justify(gtk::Justification::Center);
        empty_title.set_xalign(0.5);
        let empty_note = label("", &["empty-note"]);
        empty_note.set_wrap(true);
        empty_note.set_justify(gtk::Justification::Center);
        empty_note.set_xalign(0.5);
        empty_note.set_max_width_chars(48);
        let empty_action: gtk::Button = crate::app::named("GtkButton", "Create channel");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&images.icon_image(Icon::Plus, "#090a0c", 16));
        line.append(&label("Create channel", &[]));
        empty_action.set_child(Some(&line));
        empty_action.add_css_class("primary");
        empty_action.set_halign(gtk::Align::Center);
        empty_action.set_visible(false);
        let empty_message: gtk::Button = crate::app::named("GtkButton", "Message the space owner");
        let empty_message_label = label("", &[]);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&images.icon_image(Icon::MessageCircle, "#090a0c", 16));
        line.append(&empty_message_label);
        empty_message.set_child(Some(&line));
        empty_message.add_css_class("primary");
        empty_message.set_halign(gtk::Align::Center);
        empty_message.set_visible(false);
        let empty_invite: gtk::Button = crate::app::named("GtkButton", "Invite people");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&images.icon_image(Icon::UserPlus, "#090a0c", 16));
        line.append(&label("Invite people", &[]));
        empty_invite.set_child(Some(&line));
        empty_invite.add_css_class("primary");
        empty_invite.set_halign(gtk::Align::Center);
        empty_invite.set_visible(false);
        empty.append(&empty_caper);
        empty.append(&empty_icon);
        empty.append(&empty_title);
        empty.append(&empty_note);
        empty.append(&empty_action);
        empty.append(&empty_message);
        empty.append(&empty_invite);
        let list_overlay = gtk::Overlay::new();
        list_overlay.set_child(Some(&list.scroller));
        crate::autoscroll::attach(&list.scroller, &list_overlay);
        list_overlay.add_overlay(&empty);
        let unread = UnreadBanner::new();
        list_overlay.add_overlay(&unread.strip);
        // The list runs on under the typing row and composer, which float
        // over its end (`float_composer`).
        let jump_overlay = gtk::Overlay::new();
        jump_overlay.set_child(Some(&list_overlay));
        conversation.append(&jump_overlay);
        let dock = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        backdrop.add_css_class("composer-backdrop");
        let newer_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        newer_bar.add_css_class("newer-bar");
        newer_bar.set_halign(gtk::Align::Center);
        newer_bar.set_visible(false);
        let load_newer = gtk::Button::with_label("Load newer messages");
        newer_bar.append(&load_newer);
        dock.append(&newer_bar);
        dock.append(&backdrop);
        // Who is typing: a lone typist's status emoji (`app::render_typing`),
        // then the words.
        let typing_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        typing_row.add_css_class("typing-row");
        let typing_emojis = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        typing_emojis.add_css_class("typing-emojis");
        typing_emojis.set_valign(gtk::Align::Center);
        typing_emojis.set_visible(false);
        let typing = label("", &["typing"]);
        typing.set_ellipsize(pango::EllipsizeMode::End);
        typing.set_hexpand(true);
        typing_row.append(&typing_emojis);
        typing_row.append(&typing);
        let composer_error = label("", &["error", "composer-error"]);
        composer_error.set_wrap(true);
        backdrop.append(&composer_error);
        let schedule_note = label("", &["muted", "small", "schedule-note"]);
        schedule_note.set_wrap(true);
        schedule_note.set_visible(false);
        backdrop.append(&schedule_note);
        let scheduled_bar: gtk::Button = crate::app::named("GtkButton", "Scheduled messages");
        scheduled_bar.add_css_class("scheduled-bar");
        let scheduled_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        scheduled_line.append(&images.icon_image(Icon::Clock, "#b9bcbe", 14));
        let scheduled_label = label("", &[]);
        scheduled_label.set_ellipsize(pango::EllipsizeMode::End);
        scheduled_label.set_xalign(0.0);
        scheduled_label.set_hexpand(true);
        scheduled_line.append(&scheduled_label);
        let scheduled_chevron = images.icon_image(Icon::ChevronDown, "#b9bcbe", 14);
        scheduled_chevron.add_css_class("scheduled-chevron");
        scheduled_line.append(&scheduled_chevron);
        scheduled_bar.set_child(Some(&scheduled_line));
        scheduled_bar.set_visible(false);
        backdrop.append(&scheduled_bar);
        let scheduled_list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let scheduled_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(280)
            .child(&scheduled_list)
            .visible(false)
            .build();
        scheduled_scroller.add_css_class("scheduled-list");
        backdrop.append(&scheduled_scroller);
        let compose_bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        compose_bar.add_css_class("compose-bar");
        let compose_card = gtk::Box::new(gtk::Orientation::Vertical, 2);
        compose_card.add_css_class("compose-card");
        let compose_head = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        let compose_arrow = images.icon_image(Icon::ReplyBold, "#77a659", 14);
        let (compose_column, compose_label, compose_excerpt) = compose_text();
        let compose_cancel: gtk::Button = crate::app::named("GtkButton", "Cancel");
        compose_cancel.set_tooltip_text(Some("Cancel"));
        compose_cancel.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 14)));
        compose_cancel.add_css_class("flat");
        compose_cancel.add_css_class("compose-cancel");
        compose_cancel.set_valign(gtk::Align::Center);
        let compose_reload = gtk::Button::with_label("Discard draft and load latest");
        compose_reload.add_css_class("flat");
        compose_reload.set_visible(false);
        compose_column.remove(&compose_label);
        compose_column.remove(&compose_excerpt);
        compose_label.set_hexpand(true);
        compose_head.append(&compose_arrow);
        compose_head.append(&compose_label);
        compose_head.append(&compose_reload);
        compose_head.append(&compose_cancel);
        let compose_shelf = gtk::Box::new(gtk::Orientation::Vertical, 0);
        compose_shelf.set_visible(false);
        compose_card.append(&compose_head);
        compose_card.append(&compose_excerpt);
        compose_card.append(&compose_shelf);
        compose_bar.append(&compose_card);
        backdrop.append(&compose_bar);
        let request = RequestBar::new();
        backdrop.append(&request.waiting);
        let composer = Composer::new(images, false);
        backdrop.append(&composer.outer);
        let join_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        join_bar.add_css_class("join-bar");
        let join_label = label("", &["muted"]);
        join_label.set_hexpand(true);
        join_label.set_wrap(true);
        let join = gtk::Button::with_label("Join channel");
        join.add_css_class("primary");
        join_bar.append(&join_label);
        join_bar.append(&join);
        backdrop.append(&join_bar);
        backdrop.append(&request.root);
        float_composer(
            &jump_overlay,
            &list,
            &dock,
            &backdrop,
            Some((&typing_row, &typing)),
            Some(&empty),
        );
        // Files dragged over the conversation: the shared drop text.
        // The feedback inbox takes the conversation's place (`app::feedback`).
        let feedback_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        feedback_page.add_css_class("conversation");
        feedback_page.set_hexpand(true);
        feedback_page.set_visible(false);
        let stage_body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        stage_body.append(&conversation);
        stage_body.append(&feedback_page);
        let stage = gtk::Overlay::new();
        stage.set_hexpand(true);
        stage.set_child(Some(&stage_body));
        let drop = crate::file_drop::Overlay::new();
        stage.add_overlay(&drop.root);
        // Narrow windows: the member list slides over the conversation below
        // its header, over a backdrop that closes it (`app::narrow`).
        let members_backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        members_backdrop.add_css_class("drawer-backdrop");
        members_backdrop.set_margin_top(54);
        members_backdrop.set_visible(false);
        stage.add_overlay(&members_backdrop);
        let members_drawer = gtk::Revealer::new();
        members_drawer.set_transition_type(gtk::RevealerTransitionType::SlideLeft);
        members_drawer.set_halign(gtk::Align::End);
        members_drawer.set_margin_top(54);
        members_drawer.add_css_class("members-drawer");
        stage.add_overlay(&members_drawer);

        let members_panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        members_panel.add_css_class("members");
        members_panel.set_size_request(220, -1);
        members_panel.set_hexpand(false);
        let members_header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        members_header.add_css_class("members-header");
        let members_title = label("Members", &["members-title"]);
        members_header.append(&members_title);
        let members_count = label("", &["muted", "small"]);
        members_count.set_hexpand(true);
        members_count.set_xalign(0.0);
        members_header.append(&members_count);
        let member_search_button: gtk::Button = crate::app::named("GtkButton", "Search members");
        member_search_button.set_child(Some(&images.icon_image(Icon::Search, "#b9bcbe", 16)));
        member_search_button.set_tooltip_text(Some("Search members"));
        member_search_button.add_css_class("flat");
        members_header.append(&member_search_button);
        let members_close: gtk::Button = crate::app::named("GtkButton", "Close member list");
        members_close.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 16)));
        members_close.set_tooltip_text(Some("Close member list"));
        members_close.add_css_class("flat");
        members_header.append(&members_close);
        members_panel.append(&members_header);
        let member_search: gtk::SearchEntry = crate::app::named("GtkSearchEntry", "Search members");
        member_search.set_placeholder_text(Some("Search members"));
        member_search.add_css_class("member-search");
        member_search.set_visible(false);
        members_panel.append(&member_search);
        let members: gtk::ListBox = crate::app::named("GtkListBox", "Members");
        members.set_selection_mode(gtk::SelectionMode::None);
        members.add_css_class("member-list");
        let members_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&members)
            .build();
        members_panel.append(&members_scroll);
        let thread_panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thread_panel.add_css_class("thread");
        thread_panel.set_size_request(300, -1);
        thread_panel.set_hexpand(false);
        let thread_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        thread_header.add_css_class("header");
        // As desktop: "Thread", and "in #channel" or "with Name" under it.
        let thread_heading = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thread_heading.set_hexpand(true);
        thread_heading.set_valign(gtk::Align::Center);
        let thread_title = label("Thread", &["thread-title"]);
        thread_title.set_xalign(0.0);
        let thread_place = label("", &["thread-place"]);
        thread_place.set_xalign(0.0);
        thread_place.set_ellipsize(pango::EllipsizeMode::End);
        thread_heading.append(&thread_title);
        thread_heading.append(&thread_place);
        let thread_sub: gtk::Button = crate::app::named("GtkButton", "Follow thread");
        thread_sub.set_tooltip_text(Some("Follow thread"));
        thread_sub.set_child(Some(&images.icon_image(Icon::Bell, "#b9bcbe", 18)));
        thread_sub.set_valign(gtk::Align::Center);
        thread_sub.add_css_class("flat");
        thread_sub.set_visible(false);
        let thread_close: gtk::Button = crate::app::named("GtkButton", "Close thread");
        thread_close.set_tooltip_text(Some("Close thread"));
        thread_close.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 18)));
        thread_close.set_valign(gtk::Align::Center);
        thread_close.add_css_class("flat");
        let thread_back = ["Back to channel", "Back to conversation"].map(|name| {
            let button: gtk::Button = crate::app::named("GtkButton", name);
            button.set_child(Some(&images.icon_image(Icon::ArrowLeft, "#b9bcbe", 18)));
            button.set_tooltip_text(Some(name));
            button.set_valign(gtk::Align::Center);
            button.add_css_class("flat");
            button.set_visible(false);
            thread_header.append(&button);
            button
        });
        thread_header.append(&thread_heading);
        thread_header.append(&thread_sub);
        thread_header.append(&thread_close);
        thread_panel.append(&thread_header);
        let thread_list = List::new("Thread", images, thread_rows, 0);
        let thread_overlay = gtk::Overlay::new();
        thread_overlay.set_child(Some(&thread_list.scroller));
        crate::autoscroll::attach(&thread_list.scroller, &thread_overlay);
        thread_panel.append(&thread_overlay);
        // As in the channel, replies run on under the composer.
        let thread_backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thread_backdrop.add_css_class("composer-backdrop");
        let thread_error = label("", &["error", "composer-error"]);
        thread_error.set_wrap(true);
        thread_backdrop.append(&thread_error);
        let thread_reply_bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thread_reply_bar.add_css_class("compose-bar");
        let thread_reply_card = gtk::Box::new(gtk::Orientation::Vertical, 2);
        thread_reply_card.add_css_class("compose-card");
        let thread_reply_head = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        let thread_reply_arrow = images.icon_image(Icon::ReplyBold, "#77a659", 14);
        let (thread_reply_column, thread_reply_label, thread_reply_excerpt) = compose_text();
        let thread_reply_cancel: gtk::Button = crate::app::named("GtkButton", "Cancel reply");
        thread_reply_cancel.set_tooltip_text(Some("Cancel reply"));
        thread_reply_cancel.set_child(Some(&images.icon_image(Icon::Close, "#b9bcbe", 14)));
        thread_reply_cancel.add_css_class("flat");
        thread_reply_cancel.add_css_class("compose-cancel");
        thread_reply_cancel.set_valign(gtk::Align::Center);
        thread_reply_column.remove(&thread_reply_label);
        thread_reply_column.remove(&thread_reply_excerpt);
        thread_reply_label.set_hexpand(true);
        thread_reply_head.append(&thread_reply_arrow);
        thread_reply_head.append(&thread_reply_label);
        thread_reply_head.append(&thread_reply_cancel);
        let thread_reply_shelf = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thread_reply_shelf.set_visible(false);
        thread_reply_card.append(&thread_reply_head);
        thread_reply_card.append(&thread_reply_excerpt);
        thread_reply_card.append(&thread_reply_shelf);
        thread_reply_bar.append(&thread_reply_card);
        thread_reply_bar.set_visible(false);
        thread_backdrop.append(&thread_reply_bar);
        let thread_composer = Composer::new(images, true);
        thread_backdrop.append(&thread_composer.outer);
        float_composer(
            &thread_overlay,
            &thread_list,
            &thread_backdrop,
            &thread_backdrop,
            None,
            None,
        );
        thread_panel.set_visible(false);
        arrive(&thread_panel);
        // As desktop: the thread opens between the conversation and the
        // member list, on a line of its own (`app::panes`).
        let thread_split: gtk::Paned = crate::app::named("GtkPaned", "Thread width");
        thread_split.add_css_class("caper-split");
        thread_split.set_start_child(Some(&stage));
        // Files dragged over the thread attach to its composer.
        let thread_drop = crate::file_drop::Overlay::new();
        let thread_host = gtk::Overlay::new();
        thread_host.set_child(Some(&thread_panel));
        thread_host.add_overlay(&thread_drop.root);
        thread_panel
            .bind_property("visible", &thread_host, "visible")
            .sync_create()
            .build();
        thread_split.set_end_child(Some(&thread_host));
        thread_split.set_resize_start_child(true);
        thread_split.set_shrink_start_child(false);
        thread_split.set_resize_end_child(false);
        thread_split.set_shrink_end_child(false);
        // Sidebar | conversation | members, split by draggable lines
        // (`app::panes`). The conversation takes a window's resizing.
        let content_split: gtk::Paned = crate::app::named("GtkPaned", "Member list width");
        content_split.set_start_child(Some(&thread_split));
        content_split.set_end_child(Some(&members_panel));
        content_split.set_resize_start_child(true);
        content_split.set_shrink_start_child(false);
        content_split.set_resize_end_child(false);
        content_split.set_shrink_end_child(false);
        let split: gtk::Paned = crate::app::named("GtkPaned", "Channel sidebar width");
        split.add_css_class("caper-split");
        content_split.add_css_class("caper-split");
        split.set_start_child(Some(&rail_glow.sidebar_host));
        split.set_end_child(Some(&content_split));
        split.set_resize_start_child(false);
        split.set_shrink_start_child(false);
        split.set_resize_end_child(true);
        split.set_shrink_end_child(false);
        split.set_hexpand(true);
        chat.append(&split);

        // The wide layout must not set the window's minimum width, or a
        // window could never shrink to the narrow one (`crate::narrow`).
        let chat_viewport = gtk::Viewport::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        chat_viewport.set_scroll_to_focus(false);
        chat_viewport.set_child(Some(&chat));
        let chat_width = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&chat_viewport)
            .build();
        pages.add_named(&chat_width, Some("chat"));
        let root = gtk::Overlay::new();
        root.set_child(Some(&pages));
        let zoom_notice = label("", &["zoom-notice"]);
        zoom_notice.set_halign(gtk::Align::End);
        zoom_notice.set_valign(gtk::Align::Start);
        zoom_notice.set_can_target(false);
        zoom_notice.set_visible(false);
        root.add_overlay(&zoom_notice);
        let incoming_call = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        incoming_call.add_css_class("incoming-call");
        incoming_call.set_halign(gtk::Align::Center);
        incoming_call.set_valign(gtk::Align::Start);
        incoming_call.set_margin_top(64);
        incoming_call.set_visible(false);
        arrive(&incoming_call);
        root.add_overlay(&incoming_call);
        window.set_child(Some(&root));

        Self {
            window,
            zoom_notice,
            pages,
            steps,
            signin_actions: actions,
            email,
            email_button,
            code,
            code_button,
            last_attempt,
            spam_hint,
            resend,
            other_email,
            code_hint,
            signin_status,
            signin_error,
            first_name,
            first_create,
            first_join,
            first_directs,
            first_limit,
            first_error,
            first_logout,
            first_inbox,
            rail,
            rail_spaces,
            rail_glow,
            browse,
            browse_close,
            members_drawer,
            members_backdrop,
            space_name,
            space_official,
            space_header,
            new_channel,
            channel_options,
            channels_toggle,
            channels_count,
            channel_invites,
            channels,
            requests,
            inbox,
            inbox_count,
            directs,
            account_panel,
            account_profile,
            account_avatar,
            account_name,
            account_status,
            account_moon,
            settings,
            new_direct,
            call_card,
            update_dock,
            mic,
            deafen,
            input_options,
            output_options,
            voice_join,
            direct_call,
            incoming_call,
            visit_back,
            feedback,
            feedback_item,
            feedback_waiting,
            feedback_page,
            channel_avatar,
            channel_group,
            group_settings,
            channel_title,
            channel_title_button,
            channel_title_menu_label,
            status,
            search_button,
            search_placeholder,
            pins_button,
            members_toggle,
            members_panel,
            split,
            sidebar_lists,
            content_split,
            members_title,
            members_count,
            member_search_button,
            members_close,
            member_search,
            members,
            members_scroll,
            list,
            unread,
            error,
            error_retry,
            empty,
            empty_caper,
            empty_icon,
            empty_title,
            empty_note,
            empty_action,
            empty_message,
            empty_message_label,
            empty_invite,
            compose_bar,
            compose_arrow,
            compose_label,
            compose_excerpt,
            compose_shelf,
            compose_cancel,
            compose_reload,
            composer,
            composer_error,
            schedule_note,
            scheduled_bar,
            scheduled_label,
            scheduled_scroller,
            scheduled_list,
            typing,
            typing_emojis,
            newer_bar,
            load_newer,
            join_bar,
            join_label,
            join,
            request,
            thread_panel,
            thread_split,
            stage,
            thread_place,
            conversation,
            screen_shares,
            drop,
            thread_drop,
            thread_sub,
            thread_close,
            thread_back,
            thread_list,
            thread_composer,
            thread_error,
            thread_reply_bar,
            thread_reply_arrow,
            thread_reply_label,
            thread_reply_excerpt,
            thread_reply_shelf,
            thread_reply_cancel,
        }
    }
}

/// What replaces the composer in a DM you can't write to yet: an incoming
/// request ("Name (@user) wants to message you…" with Accept, Decline and
/// Block), someone you blocked ("You blocked @user." with Unblock), or a
/// note over the composer while your own request waits.
pub struct RequestBar {
    pub root: gtk::Box,
    pub text: gtk::Label,
    pub accept: gtk::Button,
    pub decline: gtk::Button,
    pub block: gtk::Button,
    pub unblock: gtk::Button,
    pub error: gtk::Label,
    pub waiting: gtk::Label,
}

impl RequestBar {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("join-bar");
        root.add_css_class("request-bar");
        root.set_visible(false);
        let text = label("", &["muted"]);
        text.set_wrap(true);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let accept = gtk::Button::with_label("Accept");
        accept.add_css_class("primary");
        let decline = gtk::Button::with_label("Decline");
        let block = gtk::Button::with_label("Block");
        let unblock = gtk::Button::with_label("Unblock");
        for button in [&accept, &decline, &block, &unblock] {
            actions.append(button);
        }
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_visible(false);
        root.append(&text);
        root.append(&actions);
        root.append(&error);
        let waiting = label("", &["muted", "request-waiting"]);
        waiting.set_wrap(true);
        waiting.set_visible(false);
        Self {
            root,
            text,
            accept,
            decline,
            block,
            unblock,
            error,
            waiting,
        }
    }
}

/// Desktop's sign-in action: eggshell with its label and an arrow, 58px
/// tall, neutral chrome (and a muted arrow) until it can be used. A compact
/// one keeps desktop's 200px minimum.
pub struct LoginAction {
    pub button: gtk::Button,
    label: gtk::Label,
    /// Holds the idle label's width while busy, so the button keeps its size.
    sizer: gtk::Label,
    labels: gtk::Stack,
    ready: gtk::Image,
    idle: gtk::Image,
}

impl LoginAction {
    fn new(images: &Images, text: &str, compact: bool) -> Self {
        let button: gtk::Button = crate::app::named("GtkButton", text);
        button.add_css_class("primary");
        button.add_css_class("login-action");
        if compact {
            button.add_css_class("compact");
        }
        button.set_halign(gtk::Align::End);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 32);
        let label = label(text, &[]);
        label.set_xalign(0.0);
        let sizer = crate::ui::label(text, &[]);
        let labels = gtk::Stack::new();
        labels.set_hhomogeneous(true);
        labels.set_hexpand(true);
        labels.add_child(&sizer);
        labels.add_child(&label);
        line.append(&labels);
        let ready = images.icon_image(Icon::ArrowRight, "#0c0d0f", 16);
        let idle = images.icon_image(Icon::ArrowRight, "#b9bcbe", 16);
        line.append(&ready);
        line.append(&idle);
        button.set_child(Some(&line));
        let action = Self {
            button,
            label,
            sizer,
            labels,
            ready,
            idle,
        };
        action.set(text, None, false);
        action
    }

    /// Shows `busy` while a request runs, sized for `idle` throughout.
    pub fn set(&self, idle: &str, busy: Option<&str>, enabled: bool) {
        self.sizer.set_label(idle);
        self.label.set_label(busy.unwrap_or(idle));
        self.labels.set_visible_child(&self.label);
        self.button.set_sensitive(enabled);
        self.ready.set_visible(enabled);
        self.idle.set_visible(!enabled);
    }
}
