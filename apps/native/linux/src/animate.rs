//! Plays animated pictures (avatars, GIF tiles) on one main-loop timer that
//! fires only when some animation's frame changes.
//!
//! A tick callback per picture kept GTK's frame clock running every refresh
//! (60 frames a second for a 12 fps GIF), each one a full update cycle.
//! The timer moves every picture whose frame changed in one go, so they all
//! redraw in one frame, and the frame clock idles between frames.
//!
//! Only drawable pictures (shown, in a mapped window that is not minimized)
//! are moved. While none are, the timer checks again every
//! [`HIDDEN_CHECK`], so a picture scrolled back into view moves again.

use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// An animation's frames and how long each shows.
pub type Frames = Vec<(gdk::Texture, Duration)>;

/// How often to look again while no playing picture can be seen.
const HIDDEN_CHECK: Duration = Duration::from_millis(500);
/// The shortest wait, so a malformed animation cannot spin the loop.
const MIN_WAIT: Duration = Duration::from_millis(10);

type Setter = Rc<dyn Fn(&gtk::Widget, &gdk::Texture)>;

struct Target {
    widget: glib::WeakRef<gtk::Widget>,
    set: Setter,
    shown: Cell<usize>,
}

struct Animation {
    frames: Rc<Frames>,
    /// Total duration of one full loop in microseconds, cached once.
    total_us: i64,
    /// Where its timeline starts, in monotonic microseconds.
    start: i64,
    targets: Vec<Target>,
}

#[derive(Default)]
struct Player {
    animations: Vec<Animation>,
    timer: Option<glib::SourceId>,
    watched_windows: Vec<glib::WeakRef<gtk::Window>>,
    watched_toplevels: Vec<glib::WeakRef<gdk::Toplevel>>,
    watched_adjustments: Vec<glib::WeakRef<gtk::Adjustment>>,
}

thread_local! {
    static PLAYER: RefCell<Player> = RefCell::default();
}

/// Plays `frames` in `widget` from `start` (monotonic microseconds; 0 puts
/// every caller on one shared timeline), through `set`. Replaces whatever
/// `widget` played before. Returns the frame showing now.
pub fn play(
    widget: &impl IsA<gtk::Widget>,
    frames: &Rc<Frames>,
    start: i64,
    set: impl Fn(&gtk::Widget, &gdk::Texture) + 'static,
) -> gdk::Texture {
    let widget = widget.as_ref();
    let now = glib::monotonic_time();
    let total_us = total_length(frames);
    let index = frame_at_with_total(frames, total_us, now - start);
    PLAYER.with_borrow_mut(|player| {
        player.remove(widget);
        player.watch(widget);
        let target = Target {
            widget: widget.downgrade(),
            set: Rc::new(set),
            shown: Cell::new(index),
        };
        match player
            .animations
            .iter_mut()
            .find(|animation| Rc::ptr_eq(&animation.frames, frames) && animation.start == start)
        {
            Some(animation) => animation.targets.push(target),
            None => player.animations.push(Animation {
                frames: frames.clone(),
                total_us,
                start,
                targets: vec![target],
            }),
        }
    });
    schedule();
    frames[index].0.clone()
}

/// Stops whatever `widget` played.
pub fn stop(widget: &impl IsA<gtk::Widget>) {
    PLAYER.with_borrow_mut(|player| {
        player.remove(widget.as_ref());
        if player.animations.is_empty()
            && let Some(timer) = player.timer.take()
        {
            timer.remove();
        }
    });
}

impl Player {
    fn remove(&mut self, widget: &gtk::Widget) {
        for animation in &mut self.animations {
            animation.targets.retain(|target| {
                target
                    .widget
                    .upgrade()
                    .is_some_and(|shown| shown != *widget)
            });
        }
        self.animations
            .retain(|animation| !animation.targets.is_empty());
    }

    fn watch(&mut self, widget: &gtk::Widget) {
        self.watched_windows.retain(|w| w.upgrade().is_some());
        self.watched_toplevels.retain(|t| t.upgrade().is_some());
        self.watched_adjustments.retain(|a| a.upgrade().is_some());
        if let Some(window) = widget
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok())
            && !self
                .watched_windows
                .iter()
                .any(|w| w.upgrade().is_some_and(|existing| existing == window))
        {
            self.watched_windows.push(window.downgrade());
            window.connect_is_active_notify(|_| wake());
        }
        if let Some(toplevel) = widget
            .native()
            .and_then(|native| native.surface())
            .and_then(|surface| surface.downcast::<gdk::Toplevel>().ok())
            && !self
                .watched_toplevels
                .iter()
                .any(|t| t.upgrade().is_some_and(|existing| existing == toplevel))
        {
            self.watched_toplevels.push(toplevel.downgrade());
            toplevel.connect_state_notify(|_| wake());
        }
        let mut ancestor = widget.parent();
        while let Some(parent) = ancestor {
            if let Ok(scrolled) = parent.clone().downcast::<gtk::ScrolledWindow>() {
                let adj = scrolled.vadjustment();
                if !self
                    .watched_adjustments
                    .iter()
                    .any(|a| a.upgrade().is_some_and(|existing| existing == adj))
                {
                    self.watched_adjustments.push(adj.downgrade());
                    adj.connect_value_changed(|_| wake());
                    adj.connect_page_size_notify(|_| wake());
                    adj.connect_upper_notify(|_| wake());
                }
                break;
            }
            ancestor = parent.parent();
        }
    }
}

fn wake() {
    let active = PLAYER.with_borrow(|player| !player.animations.is_empty());
    if active {
        advance();
    }
}

pub fn window_inactive_or_minimized(widget: &gtk::Widget) -> bool {
    let Some(root) = widget.root() else {
        return true;
    };
    let inactive = root
        .downcast::<gtk::Window>()
        .ok()
        .is_some_and(|window| !window.is_active());
    let minimized = widget
        .native()
        .and_then(|native| native.surface())
        .and_then(|surface| surface.downcast::<gdk::Toplevel>().ok())
        .is_some_and(|toplevel| toplevel.state().contains(gdk::ToplevelState::MINIMIZED));
    inactive || minimized
}

/// Stops every animated widget inside `root`'s subtree (used when recycling
/// pooled list rows whose `Picture`/`Image` children sit inside wrapper boxes).
pub fn stop_subtree(root: &impl IsA<gtk::Widget>) {
    let widget = root.as_ref();
    stop(widget);
    let mut child = widget.first_child();
    while let Some(next) = child {
        stop_subtree(&next);
        child = next.next_sibling();
    }
}

/// Whether `widget` is on screen: drawable, in an active window that is not
/// minimized, and intersecting its enclosing scrolled viewport (if any).
pub fn visible(widget: &gtk::Widget) -> bool {
    if !widget.is_drawable() || window_inactive_or_minimized(widget) {
        return false;
    }
    let mut ancestor = widget.parent();
    while let Some(parent) = ancestor {
        if parent.is::<gtk::ScrolledWindow>() {
            let Some(bounds) = widget.compute_bounds(&parent) else {
                return false;
            };
            let w = parent.width() as f32;
            let h = parent.height() as f32;
            return bounds.x() + bounds.width() > 0.0
                && bounds.x() < w
                && bounds.y() + bounds.height() > 0.0
                && bounds.y() < h;
        }
        ancestor = parent.parent();
    }
    true
}

fn in_scrolled_window(widget: &gtk::Widget) -> bool {
    let mut ancestor = widget.parent();
    while let Some(parent) = ancestor {
        if parent.is::<gtk::ScrolledWindow>() {
            return true;
        }
        ancestor = parent.parent();
    }
    false
}

/// Moves every visible picture whose frame changed, drops pictures that are
/// gone, and arms the timer for the next change.
fn advance() {
    let now = glib::monotonic_time();
    let mut changes: Vec<(gtk::Widget, gdk::Texture, Setter)> = Vec::new();
    PLAYER.with_borrow_mut(|player| {
        for animation in &mut player.animations {
            animation
                .targets
                .retain(|target| target.widget.upgrade().is_some());
            let index =
                frame_at_with_total(&animation.frames, animation.total_us, now - animation.start);
            for target in &animation.targets {
                let Some(widget) = target.widget.upgrade() else {
                    continue;
                };
                if target.shown.get() != index && visible(&widget) {
                    target.shown.set(index);
                    changes.push((
                        widget,
                        animation.frames[index].0.clone(),
                        target.set.clone(),
                    ));
                }
            }
        }
        player
            .animations
            .retain(|animation| !animation.targets.is_empty());
    });
    // Outside the borrow: a setter may cause another picture to play.
    for (widget, texture, set) in changes {
        set(&widget, &texture);
    }
    schedule();
}

/// Arms the timer for the soonest frame change among visible pictures.
/// Parks completely (no timer) when every live target sits in an inactive or
/// minimized window, or is scrolled out of view in a watched ScrolledWindow.
fn schedule() {
    let now = glib::monotonic_time();
    PLAYER.with_borrow_mut(|player| {
        if let Some(timer) = player.timer.take() {
            timer.remove();
        }
        for animation in &mut player.animations {
            animation
                .targets
                .retain(|target| target.widget.upgrade().is_some());
        }
        player
            .animations
            .retain(|animation| !animation.targets.is_empty());
        if player.animations.is_empty() {
            return;
        }
        let mut next_visible: Option<i64> = None;
        let mut any_unwatched_hidden = false;
        let mut to_watch: Vec<gtk::Widget> = Vec::new();
        for animation in &player.animations {
            let mut animation_visible = false;
            for target in &animation.targets {
                let Some(widget) = target.widget.upgrade() else {
                    continue;
                };
                if visible(&widget) {
                    animation_visible = true;
                } else if !window_inactive_or_minimized(&widget) {
                    if widget.is_drawable() && in_scrolled_window(&widget) {
                        to_watch.push(widget);
                    } else {
                        any_unwatched_hidden = true;
                    }
                }
            }
            if animation_visible {
                let wait = next_change_with_total(
                    &animation.frames,
                    animation.total_us,
                    now - animation.start,
                );
                next_visible = Some(next_visible.map_or(wait, |prev| prev.min(wait)));
            }
        }
        for widget in &to_watch {
            player.watch(widget);
        }
        let wait = match next_visible {
            Some(micros) => Duration::from_micros(micros.max(0) as u64).max(MIN_WAIT),
            None => {
                // Only poll if a widget is unmapped/hidden outside a watched
                // ScrolledWindow in an active window. Widgets scrolled out of
                // view wake via their ScrolledWindow vadjustment signals, and
                // inactive/minimized windows wake via window/toplevel signals.
                if !any_unwatched_hidden {
                    return;
                }
                HIDDEN_CHECK
            }
        };
        player.timer = Some(glib::timeout_add_local_once(wait, || {
            PLAYER.with_borrow_mut(|player| player.timer = None);
            advance();
        }));
    });
}

fn length(delay: &Duration) -> i64 {
    delay.as_micros() as i64
}

fn total_length<T>(frames: &[(T, Duration)]) -> i64 {
    frames
        .iter()
        .map(|(_, delay)| length(delay))
        .sum::<i64>()
        .max(1)
}

fn frame_at_with_total<T>(frames: &[(T, Duration)], total: i64, time: i64) -> usize {
    let mut time = time.rem_euclid(total.max(1));
    for (index, (_, delay)) in frames.iter().enumerate() {
        if time < length(delay) {
            return index;
        }
        time -= length(delay);
    }
    0
}

fn next_change_with_total<T>(frames: &[(T, Duration)], total: i64, time: i64) -> i64 {
    let mut time = time.rem_euclid(total.max(1));
    for (_, delay) in frames {
        if time < length(delay) {
            return length(delay) - time;
        }
        time -= length(delay);
    }
    0
}

/// The frame of `frames` (never empty) showing at `time` microseconds into
/// its timeline, which loops. Avatars all share one timeline, as a browser
/// plays one image: a picture moves in step wherever it shows.
#[cfg(test)]
pub fn frame_at<T>(frames: &[(T, Duration)], time: i64) -> usize {
    frame_at_with_total(frames, total_length(frames), time)
}

#[cfg(test)]
fn next_change<T>(frames: &[(T, Duration)], time: i64) -> i64 {
    next_change_with_total(frames, total_length(frames), time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatars_share_one_animation_timeline() {
        let millis = Duration::from_millis;
        let frames = [((), millis(100)), ((), millis(50)), ((), millis(250))];
        assert_eq!(frame_at(&frames, 0), 0);
        assert_eq!(frame_at(&frames, 99_999), 0);
        assert_eq!(frame_at(&frames, 100_000), 1);
        assert_eq!(frame_at(&frames, 150_000), 2);
        // The loop is 400 ms: the clock decides the frame, not when a view
        // started showing it.
        assert_eq!(frame_at(&frames, 7 * 400_000 + 120_000), 1);
    }

    #[test]
    fn the_timer_waits_for_the_showing_frame_to_end() {
        let millis = Duration::from_millis;
        let frames = [((), millis(100)), ((), millis(50)), ((), millis(250))];
        assert_eq!(next_change(&frames, 0), 100_000);
        assert_eq!(next_change(&frames, 99_999), 1);
        assert_eq!(next_change(&frames, 120_000), 30_000);
        // Into the next loop, the last frame's end is the loop's.
        assert_eq!(next_change(&frames, 400_000 + 200_000), 200_000);
        // Never a negative wait before a timeline starts.
        assert_eq!(next_change(&frames, -50_000), 50_000);
    }
}
