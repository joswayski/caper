//! Persistent pane widths; window clamping never overwrites the preference.
use crate::overlay::Rect;
use crate::settings::preferences::Preferences;
use crate::{App, Dirty, EV_FOCUS, EV_SCREEN};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const HELP: &str = "Drag to resize. Arrow keys to adjust. Double-click to reset.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    Members,
    Thread,
}

impl Pane {
    pub const ALL: [Self; 3] = [Self::Sidebar, Self::Members, Self::Thread];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sidebar => "Channel sidebar width",
            Self::Members => "Member list width",
            Self::Thread => "Thread width",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar-width-v1",
            Self::Members => "members-width-v1",
            Self::Thread => "thread-width-v1",
        }
    }

    pub fn min(self) -> f32 {
        if self == Self::Thread { 300.0 } else { 220.0 }
    }

    fn max(self) -> f32 {
        if self == Self::Thread { 480.0 } else { 440.0 }
    }

    fn default(self) -> f32 {
        match self {
            Self::Sidebar => crate::theme::SIDEBAR_W,
            Self::Members => crate::theme::MEMBERS_W,
            Self::Thread => crate::thread::THREAD_W,
        }
    }

    fn direction(self) -> f32 {
        if self == Self::Sidebar { 1.0 } else { -1.0 }
    }
}

pub struct State {
    widths: [f32; 3],
    pub focus: Option<Pane>,
    /// Whether the keyboard gave `focus`: a click's focus leaves the line unlit.
    keyed: bool,
    drag: Option<(Pane, f32, f32)>,
    hover: Option<Pane>,
    /// The lit line (DIPs), the scale and colour it was filled at.
    drawn: Option<(Rect, f32, u32)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            widths: Pane::ALL.map(Pane::default),
            focus: None,
            keyed: false,
            drag: None,
            hover: None,
            drawn: None,
        }
    }
}

impl State {
    pub fn restore(&mut self, prefs: &Preferences) {
        for p in Pane::ALL {
            if let Some(width) = prefs.get(p.key()).and_then(|s| s.parse().ok()) {
                self.set(p, width);
            }
        }
    }

    pub fn width(&self, p: Pane) -> f32 {
        self.widths[p as usize]
    }

    fn set(&mut self, p: Pane, width: f32) {
        if width.is_finite() {
            self.widths[p as usize] = width.clamp(p.min(), p.max());
        }
    }

    fn save(&self, prefs: &mut Preferences) {
        for p in Pane::ALL {
            prefs.set(p.key(), self.width(p).to_string());
        }
    }
}

impl App {
    pub fn sidebar_w(&self) -> f32 {
        if self.is_narrow() {
            return (self.w - crate::theme::RAIL_W).max(0.0);
        }
        self.panes
            .width(Pane::Sidebar)
            .min(self.pane_max(Pane::Sidebar))
    }

    pub fn member_width(&self) -> f32 {
        if self.is_narrow() {
            return (self.w - 64.0).clamp(0.0, 280.0);
        }
        self.panes
            .width(Pane::Members)
            .min(self.pane_max(Pane::Members))
    }

    pub fn pane_max(&self, p: Pane) -> f32 {
        match p {
            Pane::Sidebar => (self.w - 380.0).clamp(220.0, 440.0),
            Pane::Members => {
                let stage = self.w - crate::theme::RAIL_W - self.sidebar_w();
                (stage - if stage >= 540.0 { 320.0 } else { 64.0 }).clamp(220.0, 440.0)
            }
            Pane::Thread => 480.0,
        }
    }

    pub fn pane_value(&self, p: Pane) -> f32 {
        match p {
            Pane::Sidebar => self.sidebar_w(),
            Pane::Members => self.member_width(),
            Pane::Thread => self.thread_w(),
        }
    }

    pub fn pane_rect(&self, p: Pane) -> Option<Rect> {
        if self.is_narrow()
            || self.signin.is_some()
            || self.dialog.is_some()
            || self.settings.is_some()
            || self.viewer.is_some()
            || self.attachment_editor.is_some()
            || self.pins.is_some()
            || self.share_picker.is_some()
            || self.dm_menu.is_some()
            || self.account_menu.is_some()
            || self.menu.is_some()
            || self.picker.is_some()
            || self.gifs.is_some()
            || self.profile.is_some()
        {
            return None;
        }
        let x = match p {
            Pane::Sidebar => self.list_x(),
            Pane::Members if self.members_w() > 0.0 => self.members_x(),
            Pane::Thread if self.thread.is_some() => self.thread_x(),
            _ => return None,
        };
        let y = if p == Pane::Members {
            self.members_y()
        } else {
            0.0
        };
        Some((x - 4.0, y, 8.0, self.h - y))
    }

    pub fn pane_at(&self, x: f32, y: f32) -> Option<Pane> {
        Pane::ALL.into_iter().find(|&p| {
            self.pane_rect(p)
                .is_some_and(|(l, t, w, h)| x >= l && x < l + w && y >= t && y < t + h)
        })
    }

    pub fn focus_pane(&mut self, p: Pane) {
        self.panes.keyed = true;
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        self.set_member_search_focus(false);
        self.set_kb(None);
        if self.panes.focus != Some(p) {
            self.panes.focus = Some(p);
            self.dirty.sidebar = true;
            self.dirty.members = true;
            self.dirty.thread = true;
            self.events |= EV_FOCUS;
            self.need = true;
        }
    }

    pub fn clear_pane_focus(&mut self) {
        if self.panes.focus.take().is_some() {
            self.dirty.sidebar = true;
            self.dirty.members = true;
            self.dirty.thread = true;
            self.events |= EV_FOCUS;
            self.need = true;
        }
    }

    fn panes_changed(&mut self) {
        self.dirty = Dirty::all();
        self.events |= EV_SCREEN;
        self.need = true;
    }

    fn save_panes(&mut self) {
        if let Some(live) = &mut self.live {
            self.panes.save(&mut live.preferences);
        }
    }

    pub fn set_pane_width(&mut self, p: Pane, width: f32, save: bool) {
        let before = self.panes.width(p);
        self.panes.set(p, width.min(self.pane_max(p)));
        if (self.panes.width(p) - before).abs() > f32::EPSILON {
            self.panes_changed();
        }
        if save {
            self.save_panes();
        }
    }

    /// The handle whose line shows: dragged, under the pointer, or keyboard-focused.
    fn lit_pane(&self) -> Option<(Pane, Rect)> {
        let p = self
            .panes
            .drag
            .map(|d| d.0)
            .or(self.panes.hover)
            .or(self.panes.focus.filter(|_| self.panes.keyed))?;
        Some((p, self.pane_rect(p)?))
    }

    /// Lays the lit handle's line over the border it moves, the window's
    /// full height, above every pane (the account card included). It fades
    /// in over 100 ms and goes at once.
    pub fn draw_split(&mut self) -> windows::core::Result<()> {
        use windows::Win32::Graphics::DirectComposition::IDCompositionVisual3;
        use windows::core::Interface;
        let Some((p, (x, y, _, h))) = self.lit_pane() else {
            if self.panes.drawn.take().is_some() {
                unsafe {
                    self.split_p
                        .visual
                        .cast::<IDCompositionVisual3>()?
                        .SetOpacity2(0.0)?;
                }
            }
            return Ok(());
        };
        // The sidebar's border is its last 2 DIPs; the others' their first.
        let line = (
            if p == Pane::Sidebar { x + 2.0 } else { x + 4.0 },
            y,
            2.0,
            h,
        );
        let (s, color) = (self.scale, crate::theme::resize_highlight());
        let was = self.panes.drawn.replace((line, s, color));
        if was == Some((line, s, color)) {
            return Ok(());
        }
        self.split_p.fill(
            &self.g,
            s,
            (
                (line.0 * s).round(),
                (line.1 * s).round(),
                (line.2 * s).round().max(1.0) as u32,
                (line.3 * s).ceil().max(1.0) as u32,
            ),
            crate::gfx::color(color, 1.0),
        )?;
        if was.is_none() {
            let v = self.split_p.visual.cast::<IDCompositionVisual3>()?;
            unsafe {
                if crate::files::motion() {
                    v.SetOpacity(&crate::motion::animation_with(
                        &self.g.dcomp,
                        0.0,
                        1.0,
                        0.1,
                        crate::motion::ease_in_out,
                    )?)?;
                } else {
                    v.SetOpacity2(1.0)?;
                }
            }
        }
        Ok(())
    }

    pub fn pane_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        shift: bool,
    ) -> Option<LRESULT> {
        if self
            .panes
            .focus
            .is_some_and(|p| self.pane_rect(p).is_none())
        {
            self.clear_pane_focus();
        }
        let hit = self.pane_at(x, y);
        if msg == crate::WM_MOUSELEAVE || (msg == WM_MOUSEMOVE && self.panes.drag.is_none()) {
            let hover = hit.filter(|_| msg == WM_MOUSEMOVE);
            if hover != self.panes.hover {
                self.panes.hover = hover;
                self.need = true;
            }
        }
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if hit.is_some() => {
                let p = hit?;
                self.stop_autoscroll();
                self.focus_pane(p);
                self.panes.keyed = false;
                if msg == WM_LBUTTONDBLCLK {
                    self.set_pane_width(p, p.default(), true);
                } else {
                    self.panes.drag = Some((p, x, self.pane_value(p)));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            WM_MOUSEMOVE if self.panes.drag.is_some() => {
                let (p, start, width) = self.panes.drag?;
                self.set_pane_width(p, width + (x - start) * p.direction(), false);
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE
                if self.panes.drag.is_some() =>
            {
                self.panes.drag = None;
                self.panes.hover = hit;
                self.need = true;
                self.save_panes();
                if msg != WM_CAPTURECHANGED {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                if msg != WM_LBUTTONUP {
                    return None;
                }
            }
            WM_SETCURSOR if hit.is_some() || self.panes.drag.is_some() => {
                unsafe {
                    SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
                }
                return Some(LRESULT(1));
            }
            WM_KEYDOWN if self.panes.focus.is_some() => {
                let p = self.panes.focus?;
                self.panes.keyed = true;
                self.need = true;
                let value = self.pane_value(p);
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_LEFT => self.set_pane_width(p, value - 10.0 * p.direction(), true),
                    VK_RIGHT => self.set_pane_width(p, value + 10.0 * p.direction(), true),
                    VK_HOME => self.set_pane_width(p, p.min(), true),
                    VK_END => self.set_pane_width(p, self.pane_max(p), true),
                    VK_TAB => {
                        let mut parts: Vec<_> = Pane::ALL
                            .into_iter()
                            .filter(|&p| self.pane_rect(p).is_some())
                            .collect();
                        if shift {
                            parts.reverse();
                        }
                        let next = parts
                            .iter()
                            .position(|q| *q == p)
                            .and_then(|i| parts.get(i + 1))
                            .copied();
                        // The splitters sit between the sidebar's open row
                        // and the composer: Shift+Tab from the first goes
                        // back to the row, Tab from the last on to the
                        // composer.
                        if let Some(p) = next {
                            self.focus_pane(p);
                        } else {
                            self.panes.focus = None;
                            if !shift || !self.tab_to_sidebar() {
                                self.set_composer_focus(true);
                            }
                            self.panes_changed();
                        }
                    }
                    VK_ESCAPE => {
                        self.panes.drag = None;
                        self.panes.focus = None;
                        self.save_panes();
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        self.set_composer_focus(true);
                        self.panes_changed();
                    }
                    _ => return None,
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.clear_pane_focus();
                return None;
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_widths_survive_relaunch_and_bad_saved_values_are_bounded() {
        let root = std::env::temp_dir().join(format!("caper-panes-{}", uuid::Uuid::new_v4()));
        let mut prefs = Preferences::load(Some(root.clone()));
        let mut state = State::default();
        for (p, width) in [
            (Pane::Sidebar, 327.5),
            (Pane::Members, 391.0),
            (Pane::Thread, 456.0),
        ] {
            state.set(p, width);
        }
        state.save(&mut prefs);
        let mut restored = State::default();
        restored.restore(&Preferences::load(Some(root.clone())));
        assert_eq!(restored.widths, [327.5, 391.0, 456.0]);
        prefs.set("sidebar-width-v1", "NaN".into());
        prefs.set("members-width-v1", "9999".into());
        prefs.set("thread-width-v1", "-1".into());
        restored.restore(&prefs);
        assert_eq!(restored.widths, [327.5, 440.0, 300.0]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
