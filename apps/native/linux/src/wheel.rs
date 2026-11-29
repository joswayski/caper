//! Interpolated wheel scrolling for a message history
//! (`caper_client::wheel`). GTK 4 scrolls a notched mouse wheel a whole step
//! at once (only touchpads move smoothly), so whole notches are taken here
//! before the scroller sees them and glide on the frame clock instead, as
//! far as GTK would have moved. Touchpads, high-resolution wheels, Shift or
//! Ctrl scrolling and reduced motion keep GTK's own handling.

use caper_client::wheel::Wheel;
use gtk::{gdk, glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Default)]
struct State {
    wheel: Wheel,
    ticking: bool,
}

pub fn attach(scroller: &gtk::ScrolledWindow) {
    let state: Rc<RefCell<State>> = Rc::default();
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // Before the scroller's own controllers, added earlier, which run later.
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = scroller.downgrade();
    scroll.connect_scroll(move |controller, _, dy| {
        let Some(scroller) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let modified = controller
            .current_event_state()
            .intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK);
        if modified
            || controller.unit() != gdk::ScrollUnit::Wheel
            || dy.fract() != 0.0
            || !crate::images::motion()
        {
            state.borrow_mut().wheel.stop();
            return glib::Propagation::Proceed;
        }
        // GTK's distance for a notch (`get_wheel_detent_scroll_step`).
        let step = scroller.vadjustment().page_size().powf(2.0 / 3.0);
        let mut s = state.borrow_mut();
        s.wheel.wheel(dy, step, true);
        if !s.ticking {
            s.ticking = true;
            let state = state.clone();
            scroller.add_tick_callback(move |scroller, _| {
                let mut s = state.borrow_mut();
                let step = s.wheel.tick(Instant::now(), 1.0);
                let adjustment = scroller.vadjustment();
                let end = adjustment.upper() - adjustment.page_size();
                let to = (adjustment.value() + step).clamp(adjustment.lower(), end);
                // At either end the rest has nowhere to go.
                if to == adjustment.value() {
                    s.wheel.stop();
                }
                if !s.wheel.active() {
                    s.ticking = false;
                }
                let more = s.ticking;
                // value-changed handlers run with the state free.
                drop(s);
                adjustment.set_value(to);
                if more {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
        glib::Propagation::Stop
    });
    scroller.add_controller(scroll);
}
