//! A private profile draft. Uploading starts only on Save; failed saves retain
//! the uploaded asset for retry. Requests belong to this editor and sign-in.
use crate::avatars::{self, Face};
use crate::composer::Composer;
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::overlay::{Dialog, Kind, Part, Rect, height, layout, width};
use crate::{App, EV_FOCUS, EV_SCREEN, theme::*};
use caper_client::{
    api::Api, model::Account, names, pictures, profile_edit::Draft, uploads::Scratch,
};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

type Answer<T> = mpsc::Receiver<std::result::Result<T, String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// The picture itself, with its pencil badge: opens the picture menu.
    Picture,
    Choose,
    Edit,
    Remove,
    Regenerate,
    /// Back and Forward through the mascots shown this visit.
    PreviousMascot,
    NextMascot,
    Gallery,
    CloseGallery,
    Previous(usize),
    More,
}

impl Control {
    pub fn index(self) -> usize {
        match self {
            Self::Choose => 0,
            Self::Edit => 1,
            Self::Remove => 2,
            Self::Regenerate => 3,
            Self::Gallery => 4,
            Self::More => 5,
            Self::Picture => 6,
            Self::PreviousMascot => 7,
            Self::NextMascot => 8,
            Self::CloseGallery => 9,
            Self::Previous(k) => 10 + k,
        }
    }
}

pub struct Editor {
    epoch: u64,
    api: Api,
    token: String,
    /// Mandatory first-run profile setup: non-dismissible, Cancel logs out.
    pub setup: bool,
    pub draft: Option<Draft>,
    pub name: Composer,
    pub focus: Part,
    /// Only draw button/picture focus rings during keyboard navigation.
    keyboard_focus: bool,
    loading: Option<Answer<Account>>,
    saving: Option<Answer<Account>>,
    picking: Option<mpsc::Receiver<Vec<PathBuf>>>,
    editing: Option<Answer<Arc<Scratch>>>,
    history: Vec<pictures::PreviousPicture>,
    history_open: bool,
    history_card: Option<Rect>,
    /// The picture menu under the picture: Edit, Choose, Previous, Remove.
    menu_open: bool,
    history_loading: Option<Answer<pictures::History>>,
    cursor: Option<String>,
    history_error: Option<String>,
    local: Option<String>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(key) = &self.local {
            avatars::forget_local(key);
        }
    }
}

fn request<T: Send + 'static>(
    hwnd: HWND,
    run: impl FnOnce() -> std::result::Result<T, String> + Send + 'static,
) -> Answer<T> {
    let (tx, rx) = mpsc::channel();
    let window = hwnd.0 as isize;
    std::thread::spawn(move || {
        let _ = tx.send(run());
        wake(window);
    });
    rx
}

fn wake(window: isize) {
    unsafe {
        let _ = PostMessageW(
            Some(HWND(window as _)),
            crate::live::WM_LIVE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn take<T>(pending: &mut Option<Answer<T>>) -> Option<std::result::Result<T, String>> {
    let result = match pending.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(_) => Err("The request stopped. Try again.".into()),
    };
    *pending = None;
    Some(result)
}

const USERNAME_HINT: &str =
    "Must be unique across Caper. 3–32 lowercase letters, numbers, or underscores.";
/// The picture's side, and the control around it with room for the badge
/// that overhangs its bottom-right corner.
const PICTURE: f32 = 112.0;
const PICTURE_CONTROL: f32 = PICTURE + 6.0;
const BADGE: f32 = 34.0;
const MENU_ITEM: f32 = 34.0;

/// The picture menu's items, in its order.
fn menu_item(c: Control) -> bool {
    matches!(
        c,
        Control::Edit | Control::Choose | Control::Gallery | Control::Remove
    )
}

fn body_part(p: Part) -> bool {
    !matches!(p, Part::Title | Part::Close | Part::Cancel | Part::Primary)
}

pub fn focusable(p: Part) -> bool {
    matches!(
        p,
        Part::Field
            | Part::Number(0)
            | Part::Close
            | Part::Cancel
            | Part::Primary
            | Part::Retry
            | Part::Profile(_)
    )
}

fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

impl Editor {
    fn new(epoch: u64, api: Api, token: String) -> Self {
        Self {
            epoch,
            api,
            token,
            setup: false,
            draft: None,
            name: Composer::default(),
            focus: Part::Close,
            keyboard_focus: false,
            loading: None,
            saving: None,
            picking: None,
            editing: None,
            history: Vec::new(),
            history_open: false,
            history_card: None,
            menu_open: false,
            history_loading: None,
            cursor: None,
            history_error: None,
            local: None,
        }
    }

    fn protected(&self) -> bool {
        self.saving.is_some() || self.picking.is_some()
    }

    fn pending(&self) -> bool {
        self.loading.is_some()
            || self.saving.is_some()
            || self.picking.is_some()
            || self.editing.is_some()
            || self.draft.as_ref().is_some_and(|d| d.preparing.is_some())
    }

    fn dirty(&self, username: &str) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.dirty(username, &String::from_utf16_lossy(&self.name.text)))
    }

    fn confirm(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.confirm_discard)
    }
}

impl Dialog {
    pub fn profile_name(&self, part: Part) -> String {
        let Some(e) = &self.profile_edit else {
            return String::new();
        };
        match part {
            Part::Title => if e.setup {
                "Set up your profile"
            } else {
                "Edit profile"
            }
            .into(),
            Part::Close => "Close Edit profile".into(),
            Part::Field | Part::Line(0) => "Username".into(),
            Part::Number(0) | Part::Line(2) => "Display name".into(),
            Part::Line(1) => USERNAME_HINT.into(),
            Part::Line(6) => "This is what people see in conversations.".into(),
            Part::Line(3) => "Previous pictures".into(),
            Part::Line(4) => if e.history_loading.is_some() {
                "Loading pictures…"
            } else {
                "No previous pictures."
            }
            .into(),
            Part::Line(5) => e.history_error.clone().unwrap_or_default(),
            Part::Loading => if e.draft.as_ref().is_some_and(|d| d.preparing.is_some()) {
                "Preparing picture…"
            } else {
                "Loading profile…"
            }
            .into(),
            Part::Preview => "Profile picture preview".into(),
            Part::Error => self.error.clone().unwrap_or_default(),
            Part::Hint => "Discard your profile changes?".into(),
            Part::Retry => "Retry loading profile".into(),
            Part::Cancel => if e.confirm() {
                "Keep editing"
            } else if e.setup {
                "Log out"
            } else {
                "Cancel"
            }
            .into(),
            Part::Primary => if e.confirm() {
                "Discard changes"
            } else if self.busy {
                "Saving…"
            } else if e.setup {
                "Finish setup"
            } else {
                "Save profile"
            }
            .into(),
            Part::Profile(c) => match c {
                Control::Picture => "Change profile picture".into(),
                Control::Choose => "Choose a new picture".into(),
                Control::Edit => "Edit picture".into(),
                Control::Remove => "Remove picture".into(),
                Control::Regenerate => "Regenerate avatar".into(),
                Control::PreviousMascot => "Previous avatar".into(),
                Control::NextMascot => "Next avatar".into(),
                Control::Gallery => if e.history_open {
                    "Hide previous pictures"
                } else {
                    "Previous pictures"
                }
                .into(),
                Control::CloseGallery => "Close previous pictures".into(),
                Control::More => if e.history_error.is_some() {
                    "Retry pictures"
                } else {
                    "Show more pictures"
                }
                .into(),
                Control::Previous(k) => format!(
                    "Use previous picture {}{}",
                    k + 1,
                    if e.history
                        .get(k)
                        .is_some_and(|p| e.draft.as_ref().is_some_and(|d| d
                            .preview
                            .avatar_asset
                            .as_ref()
                            == Some(&p.avatar_asset)))
                    {
                        ", selected"
                    } else {
                        ""
                    }
                ),
            },
            _ => String::new(),
        }
    }

    pub fn profile_enabled(&self, p: Part) -> bool {
        let Some(e) = &self.profile_edit else {
            return false;
        };
        if !focusable(p) {
            return false;
        }
        if p == Part::Close {
            return !e.setup && !e.protected();
        }
        if p == Part::Cancel {
            return !e.protected();
        }
        if e.confirm() {
            return p == Part::Primary && !e.protected();
        }
        if matches!(p, Part::Field | Part::Number(0)) {
            return e.draft.is_some() && !e.protected();
        }
        if e.pending() {
            return false;
        }
        let Some(d) = &e.draft else {
            return p == Part::Retry;
        };
        match p {
            Part::Primary => {
                (e.setup || e.dirty(&self.draft()))
                    && !self.field.composing
                    && self.field.comp.is_empty()
                    && !e.name.composing
                    && e.name.comp.is_empty()
            }
            Part::Profile(Control::Edit | Control::Remove) => d.preview.avatar_asset.is_some(),
            Part::Profile(Control::Regenerate) => d.preview.avatar_asset.is_none(),
            Part::Profile(Control::PreviousMascot) => {
                d.preview.avatar_asset.is_none() && d.can_go_back()
            }
            Part::Profile(Control::NextMascot) => {
                d.preview.avatar_asset.is_none() && d.can_go_forward()
            }
            Part::Profile(Control::More) => e.history_loading.is_none(),
            Part::Profile(Control::Gallery) => e.history_open || e.history_loading.is_none(),
            _ => true,
        }
    }

    pub fn profile_field_origin(&self, p: Part) -> (f32, f32) {
        self.part_rect(p).map_or((0.0, 0.0), |r| {
            (r.0 + 10.0, r.1 + 9.0 - self.field_for(p).scroll())
        })
    }

    pub fn profile_hit(&self, x: f32, y: f32) -> Option<Part> {
        // Reversed, so the floating picture menu wins over the fields it covers.
        self.parts
            .iter()
            .rev()
            .find(|(p, r)| {
                focusable(*p) && contains(*r, x, y) && (!body_part(*p) || contains(self.body, x, y))
            })
            .map(|(p, _)| *p)
    }

    pub fn profile_bounds(&self, p: Part) -> Option<Rect> {
        let (x, y, w, h) = self.part_rect(p)?;
        if !body_part(p) {
            return Some((x, y, w, h));
        }
        let top = y.max(self.body.1);
        let bottom = (y + h).min(self.body.1 + self.body.3);
        Some((x, top, w, (bottom - top).max(0.0)))
    }

    pub fn profile_focus(&mut self, p: Part) {
        if !self.profile_enabled(p) {
            return;
        }
        self.field.focused = p == Part::Field;
        if let Some(e) = &mut self.profile_edit {
            e.focus = p;
            e.name.focused = p == Part::Number(0);
            e.name.caret_on = true;
        }
        if body_part(p)
            && let Some(r) = self.part_rect(p)
        {
            if r.1 < self.body.1 {
                self.scroll -= self.body.1 - r.1;
            } else if r.1 + r.3 > self.body.1 + self.body.3 {
                self.scroll += r.1 + r.3 - self.body.1 - self.body.3;
            }
        }
    }

    pub fn profile_changed(&mut self) {
        fn normalize(f: &mut Composer, username: bool) {
            // WM_CHAR delivers a supplementary character in two messages.
            // Keep the first UTF-16 unit until its partner arrives.
            if f.composing || char::decode_utf16(f.text.iter().copied()).any(|c| c.is_err()) {
                return;
            }
            let clean = |s: &[u16]| -> Vec<u16> {
                let text = String::from_utf16_lossy(s);
                if username {
                    names::normalize_username(&text).encode_utf16().collect()
                } else {
                    text.chars()
                        .filter(|c| !c.is_control())
                        .take(64)
                        .collect::<String>()
                        .encode_utf16()
                        .collect()
                }
            };
            let next = clean(&f.text);
            if next != f.text {
                f.caret = clean(&f.text[..f.caret.min(f.text.len())]).len();
                f.anchor = clean(&f.text[..f.anchor.min(f.text.len())]).len();
                f.text = next;
            }
        }
        normalize(&mut self.field, true);
        if let Some(e) = &mut self.profile_edit {
            normalize(&mut e.name, false);
            e.name.caret_on = true;
        }
    }

    pub fn relayout_profile(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let cw = (w - 32.0).clamp(200.0, 500.0);
        let inner = cw - 40.0;
        let mut parts = Vec::new();
        let mut y = 0.0;
        let e = self.profile_edit.as_mut().unwrap();
        if let Some(draft) = &e.draft {
            // The picture is the control, as on web: its pencil badge
            // overhangs the bottom-right corner, and Regenerate sits beneath
            // it only for a generated avatar.
            let has_picture = draft.preview.avatar_asset.is_some();
            parts.push((
                Part::Profile(Control::Picture),
                (0.0, y, PICTURE_CONTROL, PICTURE_CONTROL),
            ));
            // The picture menu floats over the fields below; its parts follow
            // them, so they draw on top and take clicks first.
            let mut menu = Vec::new();
            if e.menu_open {
                let mut my = y + PICTURE_CONTROL + 4.0 + 4.0;
                for control in [
                    Control::Edit,
                    Control::Choose,
                    Control::Gallery,
                    Control::Remove,
                ] {
                    if matches!(control, Control::Edit | Control::Remove) && !has_picture {
                        continue;
                    }
                    menu.push((Part::Profile(control), (4.0, my, 212.0, MENU_ITEM)));
                    my += MENU_ITEM;
                }
            }
            y += PICTURE_CONTROL;
            if !has_picture {
                y += 12.0;
                parts.push((Part::Profile(Control::Regenerate), (0.0, y, 168.0, 36.0)));
                // The arrows show after Regenerate once there's another
                // mascot to go to, so Regenerate never moves.
                if draft.can_go_back() || draft.can_go_forward() {
                    parts.push((
                        Part::Profile(Control::PreviousMascot),
                        (176.0, y, 36.0, 36.0),
                    ));
                    parts.push((Part::Profile(Control::NextMascot), (220.0, y, 36.0, 36.0)));
                }
                y += 36.0;
            }
            y += 24.0;
            if e.history_open {
                const TRAY_PAD: f32 = 12.0;
                const CLOSE_W: f32 = 60.0;
                const CLOSE_H: f32 = 26.0;
                let card_top = y;
                let tray_w = (inner - 2.0 * TRAY_PAD).max(64.0);
                y += TRAY_PAD;
                parts.push((
                    Part::Line(3),
                    (TRAY_PAD, y + 2.0, (tray_w - CLOSE_W - 8.0).max(40.0), 22.0),
                ));
                parts.push((
                    Part::Profile(Control::CloseGallery),
                    (inner - TRAY_PAD - CLOSE_W, y, CLOSE_W, CLOSE_H),
                ));
                y += CLOSE_H + 10.0;
                let columns = ((tray_w + 8.0) / 64.0).floor().max(1.0) as usize;
                for k in 0..e.history.len() {
                    parts.push((
                        Part::Profile(Control::Previous(k)),
                        (
                            TRAY_PAD + (k % columns) as f32 * 64.0,
                            y + (k / columns) as f32 * 64.0,
                            56.0,
                            56.0,
                        ),
                    ));
                }
                if !e.history.is_empty() {
                    y += e.history.len().div_ceil(columns) as f32 * 64.0 - 8.0;
                }
                if e.history_loading.is_some()
                    || (e.history.is_empty() && e.history_error.is_none())
                {
                    if !e.history.is_empty() {
                        y += 8.0;
                    }
                    parts.push((Part::Line(4), (TRAY_PAD, y, tray_w, 22.0)));
                    y += 22.0;
                }
                if let Some(error) = &e.history_error {
                    if !e.history.is_empty() {
                        y += 8.0;
                    }
                    let eh = height(&layout(g, error, &g.formats.error, tray_w)?);
                    parts.push((Part::Line(5), (TRAY_PAD, y, tray_w, eh)));
                    y += eh;
                }
                if e.cursor.is_some() || e.history_error.is_some() {
                    y += 10.0;
                    parts.push((Part::Profile(Control::More), (TRAY_PAD, y, tray_w, 34.0)));
                    y += 34.0;
                }
                y += TRAY_PAD;
                e.history_card = Some((0.0, card_top, inner, y - card_top));
                y += 18.0;
            } else {
                e.history_card = None;
            }
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, inner - 20.0)?;
            e.name
                .relayout_with(g, &g.formats.composer, 15.0, inner - 20.0)?;
            // Each field reads label, field, then its muted hint, 8 DIPs
            // apart; a wider gap separates the two fields.
            parts.push((Part::Line(0), (0.0, y, inner, 22.0)));
            y += 30.0;
            parts.push((Part::Field, (0.0, y, inner, 42.0)));
            y += 50.0;
            let hh = height(&layout(g, USERNAME_HINT, &g.formats.dialog_note, inner)?);
            parts.push((Part::Line(1), (0.0, y, inner, hh)));
            y += hh + 22.0;
            parts.push((Part::Line(2), (0.0, y, inner, 22.0)));
            y += 30.0;
            parts.push((Part::Number(0), (0.0, y, inner, 42.0)));
            y += 50.0;
            let nh = height(&layout(
                g,
                "This is what people see in conversations.",
                &g.formats.dialog_note,
                inner,
            )?);
            parts.push((Part::Line(6), (0.0, y, inner, nh)));
            y += nh + 14.0;
            parts.extend(menu);
        } else if e.loading.is_none() {
            e.history_card = None;
            parts.push((Part::Retry, (0.0, y, inner, 36.0)));
            y += 44.0;
        } else {
            e.history_card = None;
        }
        if e.loading.is_some() || e.draft.as_ref().is_some_and(|d| d.preparing.is_some()) {
            parts.push((Part::Loading, (0.0, y, inner, 24.0)));
            y += 32.0;
        }
        if e.confirm() {
            parts.push((Part::Hint, (0.0, y, inner, 24.0)));
            y += 32.0;
        }
        if let Some(error) = &self.error {
            let eh = height(&layout(g, error, &g.formats.error, inner)?);
            parts.push((Part::Error, (0.0, y, inner, eh)));
            y += eh + 8.0;
        }
        let ch = (y + 132.0).max(520.0).min(h - 32.0).max(160.0);
        let (cx, cy) = (
            ((w - cw) / 2.0).round(),
            crate::overlay::stable_top(&mut self.top, w, h, ch, 16.0),
        );
        self.card = (cx, cy, cw, ch);
        self.body = (cx + 20.0, cy + 60.0, inner, ch - 124.0);
        self.scroll = self.scroll.clamp(0.0, (y - self.body.3).max(0.0));
        for (_, r) in &mut parts {
            r.0 += self.body.0;
            r.1 += self.body.1 - self.scroll;
        }
        if let Some(card) = &mut e.history_card {
            card.0 += self.body.0;
            card.1 += self.body.1 - self.scroll;
        }
        parts.insert(0, (Part::Title, (cx + 20.0, cy + 16.0, inner - 40.0, 28.0)));
        let bw = (inner - 8.0) / 2.0;
        parts.push((Part::Cancel, (cx + 20.0, cy + ch - 52.0, bw, 36.0)));
        parts.push((Part::Primary, (cx + 28.0 + bw, cy + ch - 52.0, bw, 36.0)));
        // Last in Tab order, so Tab from Display name reaches Cancel and
        // Save rather than the button that discards the edit.
        parts.push((Part::Close, (cx + cw - 20.0 - 32.0, cy + 14.0, 32.0, 32.0)));
        self.parts = parts;
        self.field_origin = self.profile_field_origin(Part::Field);
        Ok(())
    }

    pub fn draw_profile(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let e = self.profile_edit.as_ref().unwrap();
        // The picture menu's panel, behind its first item.
        let menu = self
            .parts
            .iter()
            .filter(|(p, _)| matches!(p, Part::Profile(c) if menu_item(*c)))
            .map(|(_, r)| *r)
            .reduce(|a, b| (a.0, a.1, a.2, b.1 + b.3 - a.1));
        let first_menu_item = self
            .parts
            .iter()
            .find(|(p, _)| matches!(p, Part::Profile(c) if menu_item(*c)))
            .map(|(p, _)| *p);
        for &(p, (x, y, w, h)) in &self.parts {
            let r = rect(x, y, x + w, y + h);
            unsafe {
                if body_part(p) {
                    dc.PushAxisAlignedClip(
                        &rect(
                            self.body.0,
                            self.body.1,
                            self.body.0 + self.body.2,
                            self.body.1 + self.body.3,
                        ),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
                if p == Part::Line(3)
                    && let Some((hx, hy, hw, hh)) = e.history_card
                {
                    let tray = rect(hx, hy, hx + hw, hy + hh);
                    fill_round(dc, tray, RADIUS_POPOVER, &g.brushes.raised);
                    stroke_round(dc, tray, RADIUS_POPOVER, &g.brushes.border);
                }
                if matches!(p, Part::Field | Part::Number(0)) {
                    fill_round(dc, r, RADIUS, &g.brushes.composer);
                    stroke_round(
                        dc,
                        r,
                        RADIUS,
                        if e.focus == p {
                            &g.brushes.terracotta
                        } else {
                            &g.brushes.border
                        },
                    );
                    dc.PushAxisAlignedClip(
                        &rect(x + 1.0, y + 1.0, x + w - 1.0, y + h - 1.0),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                    let (ox, oy) = self.profile_field_origin(p);
                    self.field_for(p).draw_text(g, dc, ox, oy, None);
                    dc.PopAxisAlignedClip();
                } else if p == Part::Profile(Control::Picture) {
                    let enabled = self.profile_enabled(p);
                    let picture = rect(x, y, x + PICTURE, y + PICTURE);
                    if let Some(d) = &e.draft {
                        avatars::draw(dc, &d.preview.avatar(), picture, PICTURE * 0.3);
                    }
                    if e.keyboard_focus && e.focus == p {
                        let ring = rect(x + 1.0, y + 1.0, x + PICTURE - 1.0, y + PICTURE - 1.0);
                        stroke_round(dc, ring, PICTURE * 0.3 - 1.0, &g.brushes.terracotta);
                    } else if enabled && self.hover == Some(p) {
                        let ring = rect(x + 0.5, y + 0.5, x + PICTURE - 0.5, y + PICTURE - 0.5);
                        stroke_round(
                            dc,
                            ring,
                            PICTURE * 0.3,
                            &g.solid(crate::theme::text_muted())?,
                        );
                    }
                    // The badge, cut out from the card by a 3-DIP ring of its surface.
                    let (bx, by) = (x + w - BADGE, y + h - BADGE);
                    fill_round(
                        dc,
                        rect(bx, by, bx + BADGE, by + BADGE),
                        RADIUS + 3.0,
                        &g.brushes.surface,
                    );
                    let fill = if !enabled {
                        crate::theme::border()
                    } else if self.hover == Some(p) {
                        crate::theme::action_hover()
                    } else {
                        crate::theme::action()
                    };
                    let inner = rect(bx + 3.0, by + 3.0, bx + BADGE - 3.0, by + BADGE - 3.0);
                    fill_round(dc, inner, RADIUS, &g.solid(fill)?);
                    let icon = BADGE / 2.0 - 7.5;
                    crate::icons::draw(
                        dc,
                        crate::icons::Icon::Pencil,
                        rect(bx + icon, by + icon, bx + icon + 15.0, by + icon + 15.0),
                        if enabled {
                            crate::theme::on_action()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                } else if let Part::Profile(c) = p
                    && menu_item(c)
                {
                    if Some(p) == first_menu_item
                        && let Some((mx, my, mw, mh)) = menu
                    {
                        let panel = rect(mx - 4.0, my - 4.0, mx + mw + 4.0, my + mh + 4.0);
                        fill_round(dc, panel, RADIUS_POPOVER, &g.brushes.raised);
                        stroke_round(dc, panel, RADIUS_POPOVER, &g.brushes.border);
                    }
                    let enabled = self.profile_enabled(p);
                    if enabled && (self.hover == Some(p) || (e.keyboard_focus && e.focus == p)) {
                        fill_round(dc, r, RADIUS_ITEM, &g.brushes.hover);
                    }
                    let l = layout(g, &self.profile_name(p), &g.formats.button, w - 24.0)?;
                    let color = if !enabled {
                        crate::theme::text_muted()
                    } else if c == Control::Remove {
                        crate::theme::error()
                    } else {
                        crate::theme::text()
                    };
                    crate::text::draw(
                        dc,
                        &l,
                        x + 12.0,
                        y + (h - height(&l)) / 2.0,
                        &g.solid(color)?,
                    );
                } else if let Part::Profile(Control::Previous(k)) = p {
                    let photo = &e.history[k];
                    avatars::draw(
                        dc,
                        &avatars::Avatar::new(
                            None,
                            &Some(photo.avatar_asset.clone()),
                            &Some(photo.avatar_url.clone()),
                        ),
                        r,
                        (r.right - r.left) * 0.3,
                    );
                    if (e.keyboard_focus && e.focus == p)
                        || e.draft.as_ref().is_some_and(|d| {
                            d.preview.avatar_asset.as_ref() == Some(&photo.avatar_asset)
                        })
                    {
                        stroke_round(dc, r, (r.right - r.left) * 0.3, &g.brushes.terracotta);
                    }
                } else {
                    let enabled = self.profile_enabled(p);
                    let action = focusable(p);
                    let primary = p == Part::Primary && enabled;
                    if action {
                        let surface_bg = p == Part::Profile(Control::CloseGallery);
                        fill_round(
                            dc,
                            r,
                            RADIUS,
                            if primary {
                                &g.brushes.eggshell
                            } else if self.hover == Some(p) {
                                &g.brushes.hover
                            } else if surface_bg {
                                &g.brushes.surface
                            } else {
                                &g.brushes.raised
                            },
                        );
                        stroke_round(
                            dc,
                            r,
                            RADIUS,
                            if e.keyboard_focus && e.focus == p {
                                &g.brushes.terracotta
                            } else {
                                &g.brushes.border
                            },
                        );
                    }
                    let icon = match p {
                        Part::Close => Some((crate::icons::Icon::Close, 7.0)),
                        Part::Profile(Control::PreviousMascot) => {
                            Some((crate::icons::Icon::ChevronLeft, 9.0))
                        }
                        Part::Profile(Control::NextMascot) => {
                            Some((crate::icons::Icon::ChevronRight, 9.0))
                        }
                        _ => None,
                    };
                    if let Some((icon, pad)) = icon {
                        let color = if !enabled || (p == Part::Close && self.hover != Some(p)) {
                            crate::theme::text_muted()
                        } else {
                            crate::theme::text()
                        };
                        crate::icons::draw(
                            dc,
                            icon,
                            rect(x + pad, y + pad, x + w - pad, y + h - pad),
                            color,
                            1.0,
                        );
                    } else {
                        let label = if p == Part::Profile(Control::CloseGallery) {
                            "Close".into()
                        } else {
                            self.profile_name(p)
                        };
                        let format = if p == Part::Title {
                            &g.formats.dialog_title
                        } else if action {
                            &g.formats.button
                        } else {
                            &g.formats.dialog_note
                        };
                        let l = layout(g, &label, format, if action { w - 12.0 } else { w })?;
                        let brush = if primary {
                            g.solid(crate::theme::on_action())?
                        } else if matches!(p, Part::Error | Part::Line(5)) {
                            g.solid(crate::theme::error())?
                        } else if matches!(p, Part::Line(1) | Part::Line(6)) || (action && !enabled)
                        {
                            g.solid(crate::theme::text_muted())?
                        } else {
                            g.solid(crate::theme::text())?
                        };
                        crate::text::draw(
                            dc,
                            &l,
                            if action { x + (w - width(&l)) / 2.0 } else { x },
                            y + if action { (h - height(&l)) / 2.0 } else { 0.0 },
                            &brush,
                        );
                    }
                }
                if body_part(p) {
                    dc.PopAxisAlignedClip();
                }
            }
        }
        Ok(())
    }
}

impl App {
    pub fn open_profile_editor(&mut self) {
        self.open_profile_dialog(false);
    }

    pub fn open_profile_setup(&mut self) {
        self.open_profile_dialog(true);
    }

    fn open_profile_dialog(&mut self, setup: bool) {
        let Some((epoch, api, token)) = self.live.as_ref().and_then(|l| l.profile_session()) else {
            return;
        };
        self.close_profile();
        self.close_settings();
        let (a, t) = (api.clone(), token.clone());
        let loading = Some(request(self.hwnd, move || a.me(&t).map_err(|e| e.message)));
        let mut d = Dialog::new(Kind::Profile, None, Composer::default());
        let mut editor = Editor::new(epoch, api, token);
        editor.setup = setup;
        editor.loading = loading;
        d.profile_edit = Some(Box::new(editor));
        self.open_dialog(d);
    }

    pub fn close_profile_editor(&mut self) {
        let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Profile) else {
            return;
        };
        let username = d.draft();
        let e = d.profile_edit.as_mut().unwrap();
        if e.setup || e.protected() {
            return;
        }
        if e.dirty(&username) {
            if let Some(draft) = &mut e.draft {
                draft.confirm_discard = true;
            }
            d.profile_focus(Part::Cancel);
            d.scroll = f32::MAX / 2.0;
            self.dialog_changed();
        } else {
            self.dismiss_dialog();
        }
    }

    pub fn profile_edit_activate(&mut self, p: Part) {
        let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Profile) else {
            return;
        };
        if !d.profile_enabled(p) {
            return;
        }
        d.profile_focus(p);
        let username = d.draft();
        let e = d.profile_edit.as_mut().unwrap();
        let (api, token) = (e.api.clone(), e.token.clone());
        // The picture toggles its menu; anything else, including a menu
        // item, closes it, and a menu item hands focus back to the picture.
        e.menu_open = p == Part::Profile(Control::Picture) && !e.menu_open;
        if matches!(p, Part::Profile(c) if menu_item(c)) {
            e.focus = Part::Profile(Control::Picture);
        }
        match p {
            Part::Close => return self.close_profile_editor(),
            Part::Cancel if e.confirm() => {
                e.draft.as_mut().unwrap().confirm_discard = false;
            }
            Part::Cancel if e.setup => return self.logout(),
            Part::Cancel => return self.close_profile_editor(),
            Part::Primary if e.confirm() => {
                self.dismiss_dialog();
                return;
            }
            Part::Primary => {
                let draft = e.draft.as_ref().unwrap();
                let name = String::from_utf16_lossy(&e.name.text).trim().to_owned();
                let invalid = if username.len() < 3 {
                    Some("Username must be at least 3 characters.")
                } else if name.is_empty() {
                    Some("Enter a display name.")
                } else {
                    names::display_name_error(&name, draft.baseline.display_name.as_deref())
                };
                if let Some(error) = invalid {
                    d.error = Some(error.into());
                } else {
                    let avatar = draft.save();
                    e.saving = Some(request(self.hwnd, move || {
                        let payload = avatar.map(|v| v.payload(&api, &token)).transpose()?;
                        api.update_profile(&token, &username, &name, payload)
                            .map_err(|e| caper_client::worker::profile_error(&e))
                    }));
                    d.busy = true;
                    d.error = None;
                }
            }
            Part::Retry => {
                e.loading = Some(request(self.hwnd, move || {
                    api.me(&token).map_err(|e| e.message)
                }));
                d.error = None;
            }
            Part::Profile(Control::Choose) => {
                e.history_open = false;
                e.history_loading = None;
                e.picking = Some(crate::uploads::pick_picture(self.hwnd));
            }
            Part::Profile(Control::Remove) => {
                e.history_open = false;
                e.history_loading = None;
                e.draft.as_mut().unwrap().select(None, None);
            }
            Part::Profile(Control::Regenerate) => {
                e.draft.as_mut().unwrap().regenerate();
            }
            Part::Profile(Control::PreviousMascot) => {
                e.draft.as_mut().unwrap().previous_mascot();
            }
            Part::Profile(Control::NextMascot) => {
                e.draft.as_mut().unwrap().next_mascot();
            }
            Part::Profile(Control::CloseGallery) => {
                e.history_open = false;
                e.history_loading = None;
                e.history_error = None;
                e.focus = Part::Profile(Control::Picture);
            }
            Part::Profile(Control::Gallery) if e.history_open => {
                e.history_open = false;
                e.history_loading = None;
                e.history_error = None;
            }
            Part::Profile(Control::Gallery | Control::More) => {
                e.history_open = true;
                let cursor = if p == Part::Profile(Control::Gallery) {
                    e.history.clear();
                    e.cursor = None;
                    None
                } else {
                    e.cursor.clone()
                };
                e.history_error = None;
                e.history_loading = Some(request(self.hwnd, move || {
                    api.avatar_history(&token, cursor.as_deref())
                        .map_err(|e| e.message)
                }));
            }
            Part::Profile(Control::Previous(k)) => {
                if let Some(picture) = e.history.get(k) {
                    e.draft.as_mut().unwrap().select(
                        Some(picture.avatar_asset.clone()),
                        Some(picture.avatar_url.clone()),
                    );
                }
            }
            Part::Profile(Control::Edit) => {
                e.history_open = false;
                e.history_loading = None;
                let draft = e.draft.as_ref().unwrap();
                let (picture, url) = (draft.picture.clone(), draft.preview.avatar_url.clone());
                e.editing = Some(request(self.hwnd, move || {
                    let bytes = if let Some(picture) = picture {
                        picture.bytes.clone()
                    } else {
                        api.fetch_media(
                            url.as_deref()
                                .ok_or("This picture is unavailable. Choose it again.")?,
                        )
                        .map_err(|_| "Could not load this picture. Try again.")?
                    };
                    let scratch = Arc::new(Scratch::new(if pictures::is_gif(&bytes) {
                        "gif"
                    } else {
                        "png"
                    }));
                    std::fs::write(scratch.path(), bytes)
                        .map_err(|_| "Could not prepare this picture for editing.")?;
                    Ok(scratch)
                }));
            }
            _ => {}
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    pub fn poll_profile_editor(&mut self) {
        let session = self
            .live
            .as_ref()
            .and_then(|l| l.profile_session())
            .map(|(e, _, _)| e);
        let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::Profile) else {
            return;
        };
        let e = d.profile_edit.as_mut().unwrap();
        if session != Some(e.epoch) {
            self.close_attachment_editor();
            self.close_dialog();
            return;
        }
        let mut changed = false;
        let mut loaded = false;
        if let Some(result) = take(&mut e.loading) {
            match result {
                Ok(account) => {
                    d.field = crate::custom_links::number(
                        account.username.as_deref().unwrap_or_default(),
                    );
                    e.name = crate::custom_links::number(
                        account.display_name.as_deref().unwrap_or_default(),
                    );
                    e.draft = Some(Draft::new(&account));
                    e.focus = Part::Field;
                    d.field.focused = true;
                    loaded = true;
                }
                Err(error) => d.error = Some(error),
            }
            changed = true;
        }
        if let Some(result) = take(&mut e.history_loading) {
            match result {
                Ok(page) => {
                    for picture in page.pictures {
                        if !e
                            .history
                            .iter()
                            .any(|p| p.avatar_asset == picture.avatar_asset)
                        {
                            e.history.push(picture);
                        }
                    }
                    e.cursor = page.next_cursor;
                    e.history_error = None;
                }
                Err(error) => e.history_error = Some(error),
            }
            changed = true;
        }
        if let Some(rx) = &e.picking
            && let Ok(paths) = rx.try_recv()
        {
            e.picking = None;
            if let (Some(path), Some(draft)) = (paths.into_iter().next(), &mut e.draft) {
                let window = self.hwnd.0 as isize;
                draft.prepare(path, None, None, false, move || wake(window));
                d.error = None;
            }
            changed = true;
        }
        if let Some(result) = e.draft.as_mut().and_then(Draft::poll) {
            match result {
                Ok((key, frames)) => {
                    if let Some(old) = e.local.replace(key.clone()) {
                        avatars::forget_local(&old);
                    }
                    if let Some((image, _)) = frames.into_iter().next() {
                        avatars::local(key, image);
                    }
                }
                Err(error) => d.error = Some(error),
            }
            changed = true;
        }
        let edit = take(&mut e.editing);
        if let Some(result) = take(&mut e.saving) {
            d.busy = false;
            match result {
                Ok(account) => {
                    if let (Some(key), Some(asset)) = (&e.local, &account.avatar_asset)
                        && e.draft.as_ref().is_some_and(|d| d.picture.is_some())
                    {
                        avatars::save_local(key, asset);
                    }
                    if let Some(live) = &mut self.live {
                        live.profile_saved(&account);
                    }
                    self.dismiss_dialog();
                    self.refresh_saved_profile();
                    return;
                }
                Err(error) => d.error = Some(error),
            }
            changed = true;
        }
        if let Some(result) = edit {
            match result {
                Ok(scratch) => self.open_profile_picture_editor(scratch),
                Err(error) => {
                    self.dialog.as_mut().unwrap().error = Some(error);
                }
            }
            changed = true;
        }
        if changed {
            self.dialog_changed();
            if let Some(d) = &mut self.dialog {
                if loaded {
                    d.profile_focus(Part::Field);
                }
                if d.error.is_some() {
                    d.scroll = f32::MAX / 2.0;
                }
            }
            self.dialog_changed();
            self.events |= EV_SCREEN;
        }
    }

    pub fn profile_picture_edited(
        &mut self,
        scratch: Arc<Scratch>,
        edit: Option<caper_client::attachment_edit::Edit>,
    ) {
        if let Some(d) = &mut self.dialog
            && let Some(e) = &mut d.profile_edit
            && let Some(draft) = &mut e.draft
        {
            let window = self.hwnd.0 as isize;
            draft.prepare(
                scratch.path().to_owned(),
                edit,
                Some(scratch),
                false,
                move || wake(window),
            );
            d.error = None;
        }
        self.dialog_changed();
    }

    fn refresh_saved_profile(&mut self) {
        let Some(live) = &self.live else { return };
        // Rebuild displayed identities without navigating, resetting drafts or
        // replacing the timeline's cursors. Preserve message-local reveal state.
        if let Some((mut c, ids)) = live.profile_snapshot() {
            for message in &mut c.messages {
                if let Some(old) = self.c.messages.iter().find(|m| m.id == message.id) {
                    message.revealed.clone_from(&old.revealed);
                }
            }
            if let Err(error) = self.prepend_history(c, ids) {
                eprintln!("profile refresh failed: {error:?}");
            }
            for i in 0..self.c.messages.len() {
                if let Err(error) = self.rows.replace(&self.g, &self.c, i) {
                    eprintln!("profile row refresh failed: {error:?}");
                }
            }
            if let Ok((channels, members)) = crate::side_layouts(&self.g, &self.c) {
                self.channel_layouts = channels;
                self.member_layouts = members;
            }
        }
        if let Err(error) = self.thread_refresh() {
            eprintln!("profile thread refresh failed: {error:?}");
        }
        self.avatars_changed();
        self.direct_head_changed();
        self.profile_changed();
    }

    pub fn profile_edit_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        let d = self.dialog.as_mut()?;
        let done = Some(Some(LRESULT(0)));
        match msg {
            WM_MOUSEMOVE => {
                self.pointer = Some((x, y));
                if let Some(p @ (Part::Field | Part::Number(0))) = d.pressed {
                    let (ox, oy) = d.profile_field_origin(p);
                    let f = d.field_for_mut(p);
                    f.move_to(f.hit(x - ox, y - oy), true);
                }
                d.hover = d.profile_hit(x, y);
            }
            WM_LBUTTONDOWN => {
                let hit = d.profile_hit(x, y);
                let e = d.profile_edit.as_mut().unwrap();
                e.keyboard_focus = false;
                if e.menu_open
                    && !matches!(hit, Some(Part::Profile(c)) if c == Control::Picture || menu_item(c))
                {
                    e.menu_open = false;
                    if matches!(e.focus, Part::Profile(c) if menu_item(c)) {
                        e.focus = Part::Profile(Control::Picture);
                    }
                }
                if let Some(p) = hit.filter(|p| d.profile_enabled(*p)) {
                    d.profile_focus(p);
                    d.pressed = Some(p);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    if matches!(p, Part::Field | Part::Number(0)) {
                        let (ox, oy) = d.profile_field_origin(p);
                        let f = d.field_for_mut(p);
                        f.move_to(f.hit(x - ox, y - oy), shift);
                    }
                } else if !d.on_card(x, y) {
                    self.close_profile_editor();
                }
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let hit = d.profile_hit(x, y);
                if let Some(p) = d
                    .pressed
                    .take()
                    .filter(|p| hit == Some(*p) && !matches!(p, Part::Field | Part::Number(0)))
                {
                    self.profile_edit_activate(p);
                }
            }
            WM_MOUSEWHEEL => d.scroll -= (wp.0 >> 16) as u16 as i16 as f32 / 120.0 * 60.0,
            WM_SETCURSOR => {
                let cursor = match self.pointer.and_then(|(x, y)| d.profile_hit(x, y)) {
                    Some(Part::Field | Part::Number(0)) => IDC_IBEAM,
                    Some(p) if d.profile_enabled(p) => IDC_HAND,
                    _ => IDC_ARROW,
                };
                unsafe {
                    SetCursor(LoadCursorW(None, cursor).ok());
                }
                return Some(Some(LRESULT(1)));
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let focus = d.profile_edit.as_ref().unwrap().focus;
                if matches!(focus, Part::Field | Part::Number(0)) {
                    let field = d.field_for(focus);
                    // The IME owns Enter and Escape until its text is committed.
                    if field.composing || !field.comp.is_empty() {
                        return Some(None);
                    }
                }
                match vk {
                    // Escape closes the picture menu first, then Previous
                    // pictures, then the editor itself.
                    VK_ESCAPE if d.profile_edit.as_ref().unwrap().menu_open => {
                        d.profile_edit.as_mut().unwrap().menu_open = false;
                        d.profile_focus(Part::Profile(Control::Picture));
                    }
                    VK_ESCAPE if d.profile_edit.as_ref().unwrap().history_open => {
                        let e = d.profile_edit.as_mut().unwrap();
                        e.history_open = false;
                        e.history_loading = None;
                        e.history_error = None;
                        d.profile_focus(Part::Profile(Control::Picture));
                    }
                    VK_ESCAPE => self.close_profile_editor(),
                    VK_TAB => {
                        d.profile_edit.as_mut().unwrap().keyboard_focus = true;
                        let choices: Vec<_> = d.parts().filter(|p| d.profile_enabled(*p)).collect();
                        if !choices.is_empty() {
                            let i = choices.iter().position(|p| *p == focus).unwrap_or(0);
                            d.profile_focus(
                                choices[(i + if shift { choices.len() - 1 } else { 1 })
                                    % choices.len()],
                            );
                        }
                    }
                    VK_RETURN => self.profile_edit_activate(
                        if ctrl || matches!(focus, Part::Field | Part::Number(0)) {
                            Part::Primary
                        } else {
                            focus
                        },
                    ),
                    VK_SPACE if !matches!(focus, Part::Field | Part::Number(0)) => {
                        self.profile_edit_activate(focus)
                    }
                    VK_PRIOR | VK_NEXT if !matches!(focus, Part::Field | Part::Number(0)) => {
                        d.scroll += if vk == VK_PRIOR { -d.body.3 } else { d.body.3 };
                    }
                    _ if matches!(focus, Part::Field | Part::Number(0))
                        && d.profile_enabled(focus) =>
                    {
                        let field = d.field_for_mut(focus);
                        if ctrl && vk == VIRTUAL_KEY(b'C' as u16) {
                            let (a, b) = field.selection();
                            if b > a {
                                crate::set_clipboard(self.hwnd, &field.text[a..b]);
                            }
                        } else {
                            field.edit_key(self.hwnd, vk, ctrl, shift, false);
                        }
                    }
                    _ => {}
                }
            }
            WM_CHAR => {
                let p = d.profile_edit.as_ref().unwrap().focus;
                let c = wp.0 as u16;
                if !ctrl
                    && c >= 0x20
                    && c != 0x7f
                    && matches!(p, Part::Field | Part::Number(0))
                    && d.profile_enabled(p)
                {
                    d.field_for_mut(p).insert(&[c]);
                }
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click on a part arrives as one; it presses again.
            WM_LBUTTONDBLCLK if d.profile_hit(x, y).is_some() => {
                return self.profile_edit_input(WM_LBUTTONDOWN, wp, x, y, ctrl, shift);
            }
            _ => return None,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_fields_stay_private_and_cancel_is_protected_only_during_save_or_picker() {
        let account: Account = serde_json::from_value(serde_json::json!({
            "id":"self", "username":"alice", "displayName":"Alice", "avatarId":17
        }))
        .unwrap();
        let mut e = Editor::new(1, Api::new("https://example.test").unwrap(), "token".into());
        e.draft = Some(Draft::new(&account));
        e.name = crate::custom_links::number("Alice");
        let mut d = Dialog::new(Kind::Profile, None, crate::custom_links::number("alice"));
        d.profile_edit = Some(Box::new(e));
        assert!(!d.enabled(Part::Primary));
        d.profile_focus(Part::Number(0));
        assert_eq!(d.number_focus(), Some(0));
        d.field_for_mut(Part::Number(0))
            .set_text("José 🌱\nValerio".encode_utf16().collect());
        d.profile_changed();
        assert_eq!(d.draft(), "alice");
        assert_eq!(
            String::from_utf16_lossy(&d.field_for(Part::Number(0)).text),
            "José 🌱Valerio"
        );
        assert!(d.enabled(Part::Primary));
        assert!(d.enabled(Part::Cancel));
        d.field_for_mut(Part::Number(0)).composing = true;
        assert!(!d.enabled(Part::Primary));
        d.field_for_mut(Part::Number(0)).composing = false;
        assert!(d.enabled(Part::Primary));
        assert_eq!(
            d.profile_edit
                .as_ref()
                .unwrap()
                .draft
                .as_ref()
                .unwrap()
                .baseline
                .display_name
                .as_deref(),
            Some("Alice")
        );
        let (tx, rx) = mpsc::channel();
        d.profile_edit.as_mut().unwrap().saving = Some(rx);
        assert!(!d.enabled(Part::Cancel));
        assert!(!d.enabled(Part::Number(0)));
        tx.send(Err("offline".into())).unwrap();
        assert!(
            take(&mut d.profile_edit.as_mut().unwrap().saving)
                .unwrap()
                .is_err()
        );
        assert!(d.enabled(Part::Primary));
        assert_eq!(
            String::from_utf16_lossy(&d.field_for(Part::Number(0)).text),
            "José 🌱Valerio"
        );
        d.profile_edit
            .as_mut()
            .unwrap()
            .draft
            .as_mut()
            .unwrap()
            .confirm_discard = true;
        assert_eq!(d.profile_name(Part::Cancel), "Keep editing");
        assert_eq!(d.profile_name(Part::Primary), "Discard changes");
        assert!(!d.enabled(Part::Field));
        assert!(d.enabled(Part::Primary));
        assert!(d.enabled(Part::Cancel));
        d.profile_edit
            .as_mut()
            .unwrap()
            .draft
            .as_mut()
            .unwrap()
            .confirm_discard = false;
        let (picker, rx) = mpsc::channel();
        d.profile_edit.as_mut().unwrap().picking = Some(rx);
        assert!(!d.enabled(Part::Cancel));
        assert!(!d.enabled(Part::Primary));
        drop(picker);
        d.profile_edit.as_mut().unwrap().picking = None;

        d.field_for_mut(Part::Number(0)).set_text(vec![b'A' as u16]);
        d.field_for_mut(Part::Number(0)).insert(&[0xd83c]);
        d.profile_changed();
        assert_eq!(d.field_for(Part::Number(0)).text, [b'A' as u16, 0xd83c]);
        d.field_for_mut(Part::Number(0)).insert(&[0xdf31]);
        d.profile_changed();
        assert_eq!(
            String::from_utf16_lossy(&d.field_for(Part::Number(0)).text),
            "A🌱"
        );
    }
}
