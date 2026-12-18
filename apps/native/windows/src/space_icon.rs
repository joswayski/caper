//! Manage space's Space icon, as web's `SpaceIconSettings` and Linux's icon
//! row: the space's icon (or its initial) in its tile, Upload icon (Change
//! icon once it has one), Remove icon while it has one, and the change's
//! progress or why it failed. It shows to those who may manage the space.
//! The upload and removal run through the shared worker's
//! `Command::Picture` with `Target::SpaceIcon`; `Live::space_icon` keeps
//! the change's state and the dialog shows a copy of it.
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::Icon;
use crate::invite_people::InvitePeople;
use crate::overlay::{Dialog, Part, Rect, Tone, height, layout, width};
use crate::space_settings::Manage;
use crate::{App, avatars, text};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

/// `Part::SpaceIcon`s: the heading, the tile, Upload or Change icon,
/// Remove icon and the status line.
pub const HEAD: u8 = 0;
pub const TILE: u8 = 1;
pub const CHOOSE: u8 = 2;
pub const REMOVE: u8 = 3;
pub const STATUS: u8 = 4;

const SIDE: f32 = 72.0;
const BUTTON_H: f32 = 36.0;

/// A space icon change, kept in `Live`: the space it is for, whether one is
/// in flight (`Some(true)`: a removal), why the last one failed, whether
/// the server stores no pictures, and the file dialog while it is open.
#[derive(Default)]
pub struct IconState {
    pub space: Option<String>,
    pub busy: Option<bool>,
    pub error: Option<String>,
    pub unavailable: bool,
    pub picking: Option<Receiver<Vec<PathBuf>>>,
}

/// What Manage space shows of it.
#[derive(Default)]
pub struct Shown {
    pub icon: Option<avatars::Avatar>,
    pub custom: bool,
    pub initial: String,
    pub busy: Option<bool>,
    pub error: Option<String>,
    pub unavailable: bool,
    pub picking: bool,
}

impl Dialog {
    fn icon_shown(&self) -> Option<&Shown> {
        self.inviting
            .as_deref()
            .filter(|ip| matches!(ip.manage, Some(Manage::Space)))
            .and_then(|ip| ip.icon.as_ref())
    }

    pub fn space_icon_text(&self, k: u8) -> String {
        let Some(s) = self.icon_shown() else {
            return String::new();
        };
        match k {
            HEAD => "Space icon".into(),
            TILE => "Space icon preview".into(),
            CHOOSE if s.custom => "Change icon".into(),
            CHOOSE => "Upload icon".into(),
            REMOVE => "Remove icon".into(),
            _ => match (s.busy, &s.error) {
                (Some(true), _) => "Removing\u{2026}".into(),
                (Some(false), _) => "Uploading\u{2026}".into(),
                (None, Some(e)) => e.clone(),
                (None, None) if s.unavailable => caper_client::pictures::UNAVAILABLE.into(),
                (None, None) => String::new(),
            },
        }
    }

    pub(crate) fn space_icon_enabled(&self, k: u8) -> bool {
        let Some(s) = self.icon_shown() else {
            return false;
        };
        let idle = s.busy.is_none() && !s.picking;
        match k {
            TILE | CHOOSE => idle && !s.unavailable,
            REMOVE => idle && s.custom,
            _ => true,
        }
    }

    /// Clickable: the tile, Upload or Change icon, and Remove icon.
    pub(crate) fn space_icon_button(k: u8) -> bool {
        matches!(k, TILE | CHOOSE | REMOVE)
    }

    /// The heading, then the tile beside its buttons, then the status
    /// line, from `y`.
    pub(crate) fn relayout_space_icon(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let Some(s) = self.icon_shown() else {
            return Ok(y);
        };
        let h = height(&layout(g, "Space icon", &g.formats.direct_name, inner)?);
        parts.push((Part::SpaceIcon(HEAD), (0.0, y, inner, h)));
        y += h + 8.0;
        parts.push((Part::SpaceIcon(TILE), (0.0, y, SIDE, SIDE)));
        let by = y + (SIDE - BUTTON_H) / 2.0;
        let mut x = SIDE + 16.0;
        let button_w = |label: &str| -> Result<f32> {
            Ok(width(&layout(g, label, &g.formats.button, 1e6)?)
                + 24.0
                + crate::overlay::BUTTON_ICON_W)
        };
        let w = button_w(&self.space_icon_text(CHOOSE))?;
        parts.push((Part::SpaceIcon(CHOOSE), (x, by, w, BUTTON_H)));
        x += w + 8.0;
        if s.custom {
            let w = button_w("Remove icon")?;
            parts.push((Part::SpaceIcon(REMOVE), (x, by, w, BUTTON_H)));
        }
        y += SIDE;
        let status = self.space_icon_text(STATUS);
        if !status.is_empty() {
            y += 8.0;
            let format = if s.error.is_some() && s.busy.is_none() {
                &g.formats.error
            } else {
                &g.formats.direct_note
            };
            let h = height(&layout(g, &status, format, inner)?);
            parts.push((Part::SpaceIcon(STATUS), (0.0, y, inner, h)));
            y += h;
        }
        Ok(y)
    }

    pub(crate) fn draw_space_icon_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: u8,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(s) = self.icon_shown() else {
            return Ok(());
        };
        let part = Part::SpaceIcon(k);
        match k {
            HEAD => {
                let l = layout(g, "Space icon", &g.formats.direct_name, w.max(1.0))?;
                text::draw(dc, &l, x, y, &g.brushes.text);
            }
            TILE => {
                let tile = rect(x, y, x + w, y + h);
                let drawn = s
                    .icon
                    .as_ref()
                    .is_some_and(|icon| avatars::draw(dc, icon, tile, 16.0));
                if !drawn {
                    fill_round(dc, tile, 16.0, &g.brushes.raised);
                    let l = layout(g, &s.initial, &g.formats.dialog_title, w)?;
                    text::draw(
                        dc,
                        &l,
                        x + (w - width(&l)) / 2.0,
                        y + (h - height(&l)) / 2.0,
                        &g.brushes.text,
                    );
                }
                let lit = self.hover == Some(part) && self.enabled(part);
                stroke_round(
                    dc,
                    tile,
                    16.0,
                    if lit {
                        &g.brushes.text
                    } else {
                        &g.brushes.border
                    },
                );
            }
            CHOOSE => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Images),
                &self.space_icon_text(k),
                (x, y, w, h),
                Tone::Secondary,
            )?,
            REMOVE => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Trash),
                &self.space_icon_text(k),
                (x, y, w, h),
                Tone::Secondary,
            )?,
            _ => {
                let failed = s.error.is_some() && s.busy.is_none();
                let format = if failed {
                    &g.formats.error
                } else {
                    &g.formats.direct_note
                };
                let l = layout(g, &self.space_icon_text(k), format, w.max(1.0))?;
                let brush = if failed {
                    &g.brushes.error
                } else {
                    &g.brushes.muted
                };
                text::draw(dc, &l, x, y, brush);
            }
        }
        Ok(())
    }
}

impl InvitePeople {
    pub fn managed_space(&self) -> Option<&str> {
        matches!(self.manage, Some(Manage::Space)).then_some(self.space.as_str())
    }
}

impl App {
    /// Manage space opened, or its icon changed: the section shows the
    /// space's icon and the change as `Live` has them, to those who may
    /// manage the space.
    pub fn space_icon_changed(&mut self) {
        let (Some(live), Some(d)) = (&self.live, self.dialog.as_mut()) else {
            return;
        };
        let may = d.may(caper_client::permissions::MANAGE_SPACE);
        let Some(ip) = d.inviting.as_deref_mut() else {
            return;
        };
        let Some(space) = ip.managed_space().map(str::to_owned) else {
            return;
        };
        ip.icon = may.then(|| {
            let icon = &live.space_icon;
            let current = live.space_icon_view(&space);
            let mine = icon.space.as_deref() == Some(space.as_str());
            Shown {
                custom: current.as_ref().is_some_and(|(_, custom, _)| *custom),
                initial: current
                    .as_ref()
                    .map_or_else(String::new, |(_, _, initial)| initial.clone()),
                icon: current.map(|(avatar, ..)| avatar),
                busy: icon.busy.filter(|_| mine),
                error: icon.error.clone().filter(|_| mine),
                unavailable: icon.unavailable,
                picking: mine && icon.picking.is_some(),
            }
        });
        self.dialog_changed();
    }

    /// Manage space opened: a change for another space is forgotten.
    pub(crate) fn load_space_icon(&mut self) {
        let space = self
            .dialog
            .as_ref()
            .and_then(|d| d.inviting.as_deref())
            .and_then(InvitePeople::managed_space)
            .map(str::to_owned);
        if let (Some(live), Some(space)) = (&mut self.live, space) {
            let icon = &mut live.space_icon;
            if icon.space.as_deref() != Some(space.as_str()) {
                icon.space = Some(space);
                icon.busy = None;
                icon.error = None;
                icon.picking = None;
            }
        }
        self.space_icon_changed();
    }

    /// Clicks and UIA Invoke: the tile and Upload or Change icon choose a
    /// picture; Remove icon removes it at once, as on web.
    pub(crate) fn space_icon_activate(&mut self, k: u8) {
        let hwnd = self.hwnd;
        if !self
            .dialog
            .as_ref()
            .is_some_and(|d| d.space_icon_enabled(k))
        {
            return;
        }
        let space = self
            .dialog
            .as_ref()
            .and_then(|d| d.inviting.as_deref())
            .and_then(InvitePeople::managed_space)
            .map(str::to_owned);
        let (Some(live), Some(space)) = (&mut self.live, space) else {
            return;
        };
        let icon = &mut live.space_icon;
        icon.space = Some(space.clone());
        icon.error = None;
        match k {
            TILE | CHOOSE => {
                icon.picking = Some(crate::uploads::pick_picture_titled(
                    hwnd,
                    "Choose space icon",
                ));
            }
            REMOVE => {
                if live.change_space_icon(space, None) {
                    live.space_icon.busy = Some(true);
                }
            }
            _ => {}
        }
        self.space_icon_changed();
    }

    /// The file dialog answered: the picture uploads now, as on web.
    pub(crate) fn poll_space_icon(&mut self) {
        let Some(live) = &mut self.live else { return };
        let icon = &mut live.space_icon;
        let paths = match icon.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(paths)) => paths,
            Some(Err(TryRecvError::Disconnected)) => Vec::new(),
            _ => return,
        };
        icon.picking = None;
        if let (Some(path), Some(space)) = (paths.into_iter().next(), icon.space.clone())
            && live.change_space_icon(space, Some(path))
        {
            live.space_icon.busy = Some(false);
        }
        self.space_icon_changed();
    }
}
