//! Rearranging the spaces rail, as web's `SpaceRail`: drag a tile (it
//! lifts once the press moves `rail_drag::LIFT`, the tiles it passes step
//! aside, release drops it, Escape or lost capture puts it back), or
//! Alt+Up/Alt+Down on a focused tile. The rail takes the new order at once
//! and the account saves it (`live::Live::order_spaces`); invitation tiles
//! are not spaces yet and don't move.
use crate::rail_drag::{self, Drag};
use crate::theme::RAIL_PITCH;
use crate::{App, Side, files, motion, uia};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Narrator's help on a space that can be moved.
pub const HELP: &str = "Drag, or press Alt+Up or Alt+Down, to move this space.";

/// How long passed tiles take to step aside: none with animations off.
fn seconds() -> f64 {
    if files::motion() { motion::FAST } else { 0.0 }
}

impl App {
    /// Whether rail tile `i` can be moved: a signed-in account's space
    /// (not the demo); every listed space in the local mock.
    pub(crate) fn space_orderable(&self, i: usize) -> bool {
        let Some(id) = self.ids.spaces.get(i) else {
            return self.live.is_none() && i < self.c.spaces.len();
        };
        self.live.as_ref().is_none_or(|l| l.can_order_space(id))
    }

    /// Each tile's offset from its place while one is dragged; empty
    /// otherwise.
    pub(crate) fn space_offsets(&self) -> Vec<f32> {
        let Some(d) = self.rail_drag.as_ref().filter(|d| d.lifted) else {
            return Vec::new();
        };
        let now = Instant::now();
        (0..self.c.spaces.len())
            .map(|i| d.offset(i, now, seconds(), motion::ease))
            .collect()
    }

    /// Whether tiles are still stepping aside for a dragged one.
    pub(crate) fn space_drag_animating(&self) -> bool {
        self.rail_drag
            .as_ref()
            .is_some_and(|d| d.animating(Instant::now(), seconds()))
    }

    /// A pointer press on tile `i` at `y`: an orderable space waits to see
    /// whether it is a click (opened on release) or a drag; others open now.
    pub(crate) fn press_space(&mut self, i: usize, y: f32) {
        if !self.space_orderable(i) {
            return self.pick_space(i);
        }
        let id = self.ids.spaces.get(i).cloned().unwrap_or_default();
        self.rail_drag = Some(Drag::new(i, id, y, self.c.spaces.len()));
    }

    /// A click, Enter or Space on tile `i`: it opens and keeps the keyboard.
    pub(crate) fn pick_space(&mut self, i: usize) {
        self.select_space(i);
        self.focus_side(Side::Space(i));
    }

    /// Whether the pressed tile is still the space it was (the list may
    /// have changed under the press).
    fn drag_current(&self, d: &Drag) -> bool {
        self.c.spaces.len() == d.count()
            && (self.live.is_none() || self.ids.spaces.get(d.index) == Some(&d.id))
    }

    /// Puts a dragged tile back where it was.
    fn cancel_space_drag(&mut self) {
        if self.rail_drag.take().is_some_and(|d| d.lifted) {
            self.dirty.rail = true;
            self.need = true;
        }
    }

    /// Input while a tile is pressed or lifted: the pointer moves it,
    /// release drops it (or opens the space after a plain click), Escape
    /// and lost capture cancel. None leaves the message to everything else.
    pub(crate) fn space_drag_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
    ) -> Option<LRESULT> {
        let d = self.rail_drag.as_ref()?;
        if !self.drag_current(d) {
            self.cancel_space_drag();
            return None;
        }
        let lifted = d.lifted;
        match msg {
            WM_MOUSEMOVE => {
                let now = Instant::now();
                let d = self.rail_drag.as_mut()?;
                let was = d.lifted;
                if d.moved(y, RAIL_PITCH, now, seconds(), motion::ease) {
                    if !was {
                        // As web, a menu the same press opened closes.
                        if self.dm_menu.as_ref().is_some_and(|m| m.rail.is_some()) {
                            self.close_dm_menu();
                        }
                    }
                    self.dirty.rail = true;
                    self.need = true;
                }
                self.track_pointer(x, y);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let d = self.rail_drag.take()?;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if d.lifted {
                    self.dirty.rail = true;
                    self.need = true;
                    let to = d.target.min(self.c.spaces.len().saturating_sub(1));
                    if to != d.index {
                        self.reorder_spaces(d.index, to);
                    }
                    self.update_hover();
                } else {
                    // A click: the space opens, as before dragging existed.
                    self.pick_space(d.index);
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN if lifted && VIRTUAL_KEY(wp.0 as u16) == VK_ESCAPE => {
                self.cancel_space_drag();
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.update_hover();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
                self.cancel_space_drag();
                None
            }
            // A lifted tile isn't right-clicked or scrolled away from.
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_CONTEXTMENU | WM_MOUSEWHEEL if lifted => {
                Some(LRESULT(0))
            }
            WM_SETCURSOR if lifted => {
                unsafe {
                    SetCursor(LoadCursorW(None, IDC_HAND).ok());
                }
                Some(LRESULT(1))
            }
            _ => None,
        }
    }

    /// Alt+Up or Alt+Down on a focused space tile moves it one place; true
    /// when a tile had the keyboard (at an end it stays).
    pub(crate) fn move_focused_space(&mut self, down: bool) -> bool {
        let Some(Side::Space(i)) = self.side_focus else {
            return false;
        };
        if uia::focused(self) != Some(uia::Id::Space(i)) || !self.space_orderable(i) {
            return false;
        }
        let to = if down { i + 1 } else { i.wrapping_sub(1) };
        if to < self.c.spaces.len() && self.space_orderable(to) {
            self.reorder_spaces(i, to);
            self.side_ring = true;
            self.events |= crate::EV_FOCUS;
        }
        true
    }

    /// Moves space `from` to `to`: the rail shows it at once, every index
    /// that named a tile follows its space, and the order is saved.
    fn reorder_spaces(&mut self, from: usize, to: usize) {
        if from == to || from >= self.c.spaces.len() || to >= self.c.spaces.len() {
            return;
        }
        rail_drag::moved(&mut self.c.spaces, from, to);
        if self.ids.spaces.len() == self.c.spaces.len() {
            rail_drag::moved(&mut self.ids.spaces, from, to);
        }
        let follow = |i: usize| rail_drag::follow(i, from, to);
        if self.c.space < self.c.spaces.len() {
            self.c.space = follow(self.c.space);
        }
        self.hover_space = self.hover_space.map(follow);
        if let Some(Side::Space(i)) = self.side_focus {
            self.side_focus = Some(Side::Space(follow(i)));
        }
        // A rail menu sits beside its tile, which has moved.
        if self.dm_menu.as_ref().is_some_and(|m| m.rail.is_some()) {
            self.close_dm_menu();
        }
        // The glow stays on the open space, travelling with it, without a
        // new selection's sweep.
        let selected = self.glow_space();
        self.glow.reindex(selected);
        if let Some(live) = &mut self.live {
            live.order_spaces(&self.ids.spaces);
        }
        self.dirty.rail = true;
        self.events |= crate::EV_RAIL;
        self.need = true;
    }
}
