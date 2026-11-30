//! Rearranging the spaces rail, as web's `SpaceRail`: press a space tile
//! and drag it up or down (a mouse lifts it after 5 px; a finger holds it
//! first, the same hold that opens its menu), the other tiles step aside,
//! and releasing drops it in its new place. Alt+Up and Alt+Down move the
//! focused tile. Invitations and the rail's buttons stay put.
//!
//! The tiles move by CSS transforms on their own style providers, so the
//! rail's box keeps its layout until the drop rearranges the spaces
//! (`order_spaces`); `style.css` eases the tiles stepping aside, which GTK
//! skips when animations are off. While a tile is lifted the rail isn't
//! rebuilt (`rail_drag_defers`). A child of `app`.

use super::App;
use gtk::{gdk, glib, prelude::*};
use std::rc::Rc;
use std::time::Duration;

/// How far a mouse moves a pressed tile before it lifts.
const MOUSE_SLOP: f64 = 5.0;
/// The same for a held finger, and how far one moves before the hold
/// without dragging (it was a scroll or a slip).
const TOUCH_SLOP: f64 = 8.0;
/// A finger's hold before it can drag: a little before the tile's own
/// long press (500 ms), which this one then replaces.
const HOLD: Duration = Duration::from_millis(400);

/// A press on a space tile that may become a drag.
#[derive(Default)]
pub(super) struct RailDrag {
    press: Option<Press>,
}

struct Press {
    id: String,
    touch: bool,
    /// A mouse drags at once; a finger after its hold.
    armed: bool,
    timer: Option<glib::SourceId>,
    lift: Option<Lift>,
}

/// The lifted tile, where every tile was then, and each tile's offset.
struct Lift {
    index: usize,
    target: usize,
    tops: Vec<f64>,
    tiles: Vec<(gtk::Widget, gtk::CssProvider, f64)>,
}

/// The slot a tile lifted from `index` and moved by `delta` would drop in:
/// the one whose place is nearest.
fn slot(tops: &[f64], index: usize, delta: f64) -> usize {
    let at = tops[index] + delta;
    (0..tops.len())
        .min_by(|&a, &b| (tops[a] - at).abs().total_cmp(&(tops[b] - at).abs()))
        .unwrap_or(index)
}

/// How far tile `i` moves while the tile from `index` heads for `target`:
/// the lifted one follows the pointer and the ones between step into its gap.
fn shift(tops: &[f64], index: usize, target: usize, delta: f64, i: usize) -> f64 {
    if i == index {
        delta
    } else if index < i && i <= target {
        tops[i - 1] - tops[i]
    } else if target <= i && i < index {
        tops[i + 1] - tops[i]
    } else {
        0.0
    }
}

/// `ids` with the one at `from` moved to `to`.
fn moved(mut ids: Vec<String>, from: usize, to: usize) -> Vec<String> {
    let id = ids.remove(from);
    ids.insert(to, id);
    ids
}

impl App {
    pub(super) fn connect_rail_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        // Before the tiles' own click: the press stays theirs until it lifts.
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let app = Rc::downgrade(self);
        drag.connect_drag_begin(move |gesture, x, y| {
            if let Some(app) = app.upgrade() {
                app.rail_press(gesture, x, y);
            }
        });
        let app = Rc::downgrade(self);
        drag.connect_drag_update(move |gesture, _, dy| {
            if let Some(app) = app.upgrade() {
                app.rail_move(gesture, dy);
            }
        });
        let app = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(app) = app.upgrade() {
                app.rail_release();
            }
        });
        let app = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| {
            if let Some(app) = app.upgrade() {
                app.rail_end(false);
            }
        });
        self.ui.rail.add_controller(drag);
    }

    /// While a tile is lifted, the rail keeps its widgets.
    pub(super) fn rail_drag_defers(&self) -> bool {
        self.rail_drag.try_borrow().map_or(true, |drag| {
            drag.press
                .as_ref()
                .is_some_and(|press| press.lift.is_some())
        })
    }

    fn rail_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f64, y: f64) {
        self.rail_end(false);
        let rail = self.ui.rail.upcast_ref::<gtk::Widget>();
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let Some(id) = self
            .rail_buttons
            .borrow()
            .iter()
            .find(|(_, button)| {
                button
                    .parent()
                    .and_then(|tile| tile.compute_bounds(rail))
                    .is_some_and(|bounds| bounds.contains_point(&point))
            })
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        // Signed in, and not the demo.
        let movable = self.state.try_borrow().is_ok_and(|state| {
            state.token.is_some()
                && state
                    .spaces
                    .iter()
                    .any(|space| space.id == id && !space.demo)
        });
        if !movable {
            return;
        }
        let touch = gesture
            .current_event_device()
            .is_some_and(|device| device.source() == gdk::InputSource::Touchscreen);
        let timer = touch.then(|| {
            let (app, gesture) = (Rc::downgrade(self), gesture.clone());
            glib::timeout_add_local_once(HOLD, move || {
                let Some(app) = app.upgrade() else {
                    return;
                };
                {
                    let mut drag = app.rail_drag.borrow_mut();
                    let Some(press) = drag.press.as_mut() else {
                        return;
                    };
                    press.timer = None;
                    press.armed = true;
                }
                // The finger is the rail's now: the tile's own hold and
                // click step back, and a release opens the menu instead.
                gesture.set_state(gtk::EventSequenceState::Claimed);
            })
        });
        self.rail_drag.borrow_mut().press = Some(Press {
            id,
            touch,
            armed: !touch,
            timer,
            lift: None,
        });
    }

    fn rail_move(self: &Rc<Self>, gesture: &gtk::GestureDrag, dy: f64) {
        let lift = {
            let drag = self.rail_drag.borrow();
            let Some(press) = drag.press.as_ref() else {
                return;
            };
            match (&press.lift, press.armed) {
                (Some(_), _) => false,
                // Moving before the hold is a scroll, not a drag.
                (None, false) => {
                    let slipped = dy.abs() > TOUCH_SLOP;
                    drop(drag);
                    if slipped {
                        self.rail_end(false);
                    }
                    return;
                }
                (None, true) => {
                    if dy.abs() < if press.touch { TOUCH_SLOP } else { MOUSE_SLOP } {
                        return;
                    }
                    true
                }
            }
        };
        if lift && !self.rail_lift(gesture) {
            self.rail_end(false);
            return;
        }
        self.rail_follow(dy);
    }

    /// Lifts the pressed tile; false when its rail has changed under it.
    fn rail_lift(&self, gesture: &gtk::GestureDrag) -> bool {
        let rail = self.ui.rail.upcast_ref::<gtk::Widget>();
        let tiles: Vec<(String, gtk::Widget)> = self
            .rail_buttons
            .borrow()
            .iter()
            .filter_map(|(id, button)| Some((id.clone(), button.parent()?)))
            .collect();
        {
            let mut drag = self.rail_drag.borrow_mut();
            let Some(press) = drag.press.as_mut() else {
                return false;
            };
            let Some(index) = tiles.iter().position(|(id, _)| *id == press.id) else {
                return false;
            };
            let mut tops = Vec::with_capacity(tiles.len());
            for (_, tile) in &tiles {
                let Some(bounds) = tile.compute_bounds(rail) else {
                    return false;
                };
                tops.push(f64::from(bounds.y()));
            }
            let tiles: Vec<_> = tiles
                .into_iter()
                .map(|(_, tile)| {
                    let provider = gtk::CssProvider::new();
                    #[allow(deprecated)]
                    tile.style_context()
                        .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
                    (tile, provider, 0.0)
                })
                .collect();
            tiles[index].0.add_css_class("lifted");
            press.lift = Some(Lift {
                index,
                target: index,
                tops,
                tiles,
            });
        }
        self.ui.rail.add_css_class("dragging");
        // The press is the rail's now: the tile's click, which would open
        // the space, steps back.
        gesture.set_state(gtk::EventSequenceState::Claimed);
        true
    }

    /// The lifted tile follows the pointer, within the rail's spaces.
    fn rail_follow(&self, dy: f64) {
        {
            let mut drag = self.rail_drag.borrow_mut();
            let Some(lift) = drag.press.as_mut().and_then(|press| press.lift.as_mut()) else {
                return;
            };
            let (tops, index) = (&lift.tops, lift.index);
            let last = tops.len() - 1;
            let delta = dy.clamp(tops[0] - tops[index], tops[last] - tops[index]);
            lift.target = slot(tops, index, delta);
            for (i, (_, provider, shown)) in lift.tiles.iter_mut().enumerate() {
                let offset = shift(tops, index, lift.target, delta, i);
                if (offset - *shown).abs() >= 0.5 || (offset == 0.0) != (*shown == 0.0) {
                    *shown = offset;
                    provider.load_from_data(&format!(
                        "overlay {{ transform: translateY({offset:.1}px); }}"
                    ));
                }
            }
        }
        // The selected space's plate follows its tile.
        self.ui.rail_glow.kick();
    }

    fn rail_release(self: &Rc<Self>) {
        // A finger held and let go without dragging: the tile's menu, as
        // its own hold would have opened.
        let menu = self
            .rail_drag
            .borrow()
            .press
            .as_ref()
            .filter(|press| press.touch && press.armed && press.lift.is_none())
            .map(|press| press.id.clone());
        let Some(id) = menu else {
            self.rail_end(true);
            return;
        };
        self.rail_end(false);
        let space = self
            .state
            .borrow()
            .spaces
            .iter()
            .find(|space| space.id == id)
            .cloned();
        let anchor = self
            .rail_buttons
            .borrow()
            .iter()
            .find(|(item, _)| *item == id)
            .map(|(_, button)| button.clone().upcast::<gtk::Widget>());
        if let (Some(space), Some(anchor)) = (space, anchor) {
            self.rail_space_menu(&space, &anchor);
        }
    }

    /// Ends a press: a lifted tile drops into its slot when `commit`, or
    /// goes back.
    fn rail_end(self: &Rc<Self>, commit: bool) {
        let Some(press) = self.rail_drag.borrow_mut().press.take() else {
            return;
        };
        if let Some(timer) = press.timer {
            timer.remove();
        }
        let Some(lift) = press.lift else {
            return;
        };
        self.ui.rail.remove_css_class("dragging");
        for (tile, provider, _) in &lift.tiles {
            tile.remove_css_class("lifted");
            #[allow(deprecated)]
            tile.style_context().remove_provider(provider);
        }
        let ids: Vec<String> = self
            .rail_buttons
            .borrow()
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        if commit && lift.target != lift.index && ids.len() == lift.tops.len() {
            self.order_spaces(&moved(ids, lift.index, lift.target));
        } else {
            // What changed while the tile was lifted shows now.
            if let Ok(mut state) = self.state.try_borrow_mut() {
                state.layout += 1;
            }
            self.render();
        }
        self.ui.rail_glow.kick();
    }

    /// Alt+Up (`forward` false) or Alt+Down on a focused space tile moves
    /// it one place. False when no space tile has focus.
    pub(super) fn rail_step(self: &Rc<Self>, forward: bool) -> bool {
        let Some(focus) = gtk::prelude::GtkWindowExt::focus(&self.ui.window) else {
            return false;
        };
        let (ids, index) = {
            let buttons = self.rail_buttons.borrow();
            let Some(index) = buttons.iter().position(|(_, button)| {
                focus == *button.upcast_ref::<gtk::Widget>() || focus.is_ancestor(button)
            }) else {
                return false;
            };
            let ids: Vec<String> = buttons.iter().map(|(id, _)| id.clone()).collect();
            (ids, index)
        };
        if self.rail_drag_defers() {
            return true;
        }
        let movable = self.state.try_borrow().is_ok_and(|state| {
            state.token.is_some() && state.spaces.iter().all(|space| !space.demo)
        });
        let target = if forward {
            index + 1
        } else {
            index.wrapping_sub(1)
        };
        if !movable || target >= ids.len() {
            // Used up either way: the rail's ends don't step conversations.
            return true;
        }
        let id = ids[index].clone();
        self.order_spaces(&moved(ids, index, target));
        // The rail was rebuilt: focus follows the moved tile.
        if let Some((_, button)) = self
            .rail_buttons
            .borrow()
            .iter()
            .find(|(item, _)| *item == id)
        {
            button.grab_focus();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOPS: [f64; 4] = [12.0, 60.0, 108.0, 156.0];

    #[test]
    fn a_lifted_tile_drops_in_the_nearest_slot() {
        assert_eq!(slot(&TOPS, 0, 0.0), 0);
        assert_eq!(slot(&TOPS, 0, 23.0), 0);
        assert_eq!(slot(&TOPS, 0, 25.0), 1);
        assert_eq!(slot(&TOPS, 0, 144.0), 3);
        assert_eq!(slot(&TOPS, 3, -100.0), 1);
    }

    #[test]
    fn the_tiles_between_step_into_the_gap() {
        // The first tile heads for the third: the second and third step up.
        let shifts: Vec<f64> = (0..4).map(|i| shift(&TOPS, 0, 2, 96.0, i)).collect();
        assert_eq!(shifts, [96.0, -48.0, -48.0, 0.0]);
        // The last heads for the second: the second and third step down.
        let shifts: Vec<f64> = (0..4).map(|i| shift(&TOPS, 3, 1, -96.0, i)).collect();
        assert_eq!(shifts, [0.0, 48.0, 48.0, -96.0]);
    }

    #[test]
    fn a_drop_moves_one_space() {
        let ids = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(moved(ids.clone(), 0, 2), ["b", "c", "a", "d"]);
        assert_eq!(moved(ids, 3, 0), ["d", "a", "b", "c"]);
    }
}
