//! Manage space's Space icon, as web's `SpaceIconSettings` and Linux's icon
//! row: the space's icon (or its initial) in its tile, Edit icon while it
//! has one, Upload icon (Change icon once it has one), Remove icon, and the
//! change's progress or why it failed. It shows to those who may manage the
//! space. A chosen picture opens the attachment editor to crop and mark it
//! up, as the profile picture does; an animated one first asks whether to
//! keep its animation or edit a still frame, as on web. The upload and
//! removal run through the shared worker's `Command::Picture` with
//! `Target::SpaceIcon`; `Live::space_icon` keeps the change's state and the
//! dialog shows a copy of it.
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::Icon;
use crate::invite_people::InvitePeople;
use crate::overlay::{Dialog, Part, Rect, Tone, height, layout, width};
use crate::space_settings::Manage;
use crate::{App, avatars, text};
use caper_client::attachment_edit::Edit;
use caper_client::pictures;
use caper_client::uploads::Scratch;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

/// `Part::SpaceIcon`s: the heading, the tile, Upload or Change icon,
/// Remove icon, the status line, Edit icon, and the animated picture's
/// question (its text, Keep original animation, Edit still image, Cancel).
pub const HEAD: u8 = 0;
pub const TILE: u8 = 1;
pub const CHOOSE: u8 = 2;
pub const REMOVE: u8 = 3;
pub const STATUS: u8 = 4;
pub const EDIT: u8 = 5;
pub const ASK: u8 = 6;
pub const KEEP: u8 = 7;
pub const STILL: u8 = 8;
pub const CANCEL: u8 = 9;

const SIDE: f32 = 72.0;
const BUTTON_H: f32 = 36.0;
const STILL_NOTE: &str = "Editing saves a still frame and removes animation.";

/// A picture on its way to becoming the icon: its file, the editor's crop
/// and markup, and the scratch copy it lives in (a downloaded icon).
#[derive(Clone)]
pub struct Picked {
    pub path: PathBuf,
    pub edit: Option<Edit>,
    pub scratch: Option<Arc<Scratch>>,
}

/// A space icon change, kept in `Live`: the space it is for, whether one is
/// in flight (`Some(true)`: a removal), why the last one failed, whether
/// the server stores no pictures, the file dialog or the current icon's
/// download while they run, and an animated picture awaiting its answer
/// (and whether its animation can be kept).
#[derive(Default)]
pub struct IconState {
    pub space: Option<String>,
    pub busy: Option<bool>,
    pub error: Option<String>,
    pub unavailable: bool,
    pub picking: Option<Receiver<Vec<PathBuf>>>,
    pub fetching: Option<Receiver<std::result::Result<Arc<Scratch>, String>>>,
    pub animated: Option<(Picked, bool)>,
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
    /// The file dialog or the icon's download is open.
    pub picking: bool,
    /// An animated picture's question, and whether Keep can.
    pub ask: Option<bool>,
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
            EDIT => "Edit icon".into(),
            CHOOSE if s.custom => "Change icon".into(),
            CHOOSE => "Upload icon".into(),
            REMOVE => "Remove icon".into(),
            ASK if s.ask == Some(false) => format!("{STILL_NOTE} {}", pictures::ANIMATION_LIMIT),
            ASK => STILL_NOTE.into(),
            KEEP => "Keep original animation".into(),
            STILL => "Edit still image".into(),
            CANCEL => "Cancel".into(),
            _ => match (s.busy, &s.error) {
                (Some(true), _) => "Removing\u{2026}".into(),
                (Some(false), _) => "Uploading\u{2026}".into(),
                (None, Some(e)) => e.clone(),
                (None, None) if s.picking => "Preparing\u{2026}".into(),
                (None, None) if s.unavailable => pictures::UNAVAILABLE.into(),
                (None, None) => String::new(),
            },
        }
    }

    pub(crate) fn space_icon_enabled(&self, k: u8) -> bool {
        let Some(s) = self.icon_shown() else {
            return false;
        };
        let idle = s.busy.is_none() && !s.picking && s.ask.is_none();
        match k {
            TILE | CHOOSE => idle && !s.unavailable,
            EDIT => idle && !s.unavailable && s.custom,
            REMOVE => idle && s.custom,
            KEEP => s.ask == Some(true),
            STILL | CANCEL => s.ask.is_some(),
            _ => true,
        }
    }

    /// Clickable: the tile and the buttons.
    pub(crate) fn space_icon_button(k: u8) -> bool {
        matches!(k, TILE | CHOOSE | REMOVE | EDIT | KEEP | STILL | CANCEL)
    }

    /// The heading, then the tile beside its buttons, then an animated
    /// picture's question and the status line, from `y`.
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
        let button_w = |label: &str, icon: bool| -> Result<f32> {
            let extra = if icon {
                crate::overlay::BUTTON_ICON_W
            } else {
                0.0
            };
            Ok(width(&layout(g, label, &g.formats.button, 1e6)?) + 24.0 + extra)
        };
        let mut row = Vec::new();
        if s.custom {
            row.push(EDIT);
        }
        row.push(CHOOSE);
        if s.custom {
            row.push(REMOVE);
        }
        let (x0, right) = (SIDE + 16.0, inner);
        let (mut x, mut by) = (x0, y);
        let mut rows = 1.0;
        for k in row {
            let w = button_w(&self.space_icon_text(k), true)?;
            if x > x0 && x + w > right {
                x = x0;
                by += BUTTON_H + 8.0;
                rows += 1.0;
            }
            parts.push((Part::SpaceIcon(k), (x, by, w, BUTTON_H)));
            x += w + 8.0;
        }
        // One row sits centred beside the tile; more start at its top.
        if rows == 1.0 {
            for (p, r) in parts
                .iter_mut()
                .rev()
                .take_while(|(p, _)| *p != Part::SpaceIcon(TILE))
            {
                if matches!(p, Part::SpaceIcon(_)) {
                    r.1 += (SIDE - BUTTON_H) / 2.0;
                }
            }
        }
        y += SIDE.max(rows * BUTTON_H + (rows - 1.0) * 8.0);
        if s.ask.is_some() {
            y += 10.0;
            let ask = self.space_icon_text(ASK);
            let h = height(&layout(g, &ask, &g.formats.direct_note, inner)?);
            parts.push((Part::SpaceIcon(ASK), (0.0, y, inner, h)));
            y += h + 8.0;
            let mut x = 0.0;
            for k in [CANCEL, STILL, KEEP] {
                let w = button_w(&self.space_icon_text(k), false)?;
                if x > 0.0 && x + w > inner {
                    x = 0.0;
                    y += BUTTON_H + 8.0;
                }
                parts.push((Part::SpaceIcon(k), (x, y, w, BUTTON_H)));
                x += w + 8.0;
            }
            y += BUTTON_H;
        }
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
        let button = |icon: Option<Icon>, tone: Tone| {
            self.icon_button(
                g,
                dc,
                part,
                icon,
                &self.space_icon_text(k),
                (x, y, w, h),
                tone,
            )
        };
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
            EDIT => button(Some(Icon::Pencil), Tone::Secondary)?,
            CHOOSE => button(Some(Icon::Images), Tone::Secondary)?,
            REMOVE => button(Some(Icon::Trash), Tone::Secondary)?,
            KEEP => button(None, Tone::Primary)?,
            STILL | CANCEL => button(None, Tone::Secondary)?,
            ASK => {
                let l = layout(
                    g,
                    &self.space_icon_text(k),
                    &g.formats.direct_note,
                    w.max(1.0),
                )?;
                text::draw(dc, &l, x, y, &g.brushes.text);
            }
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

/// Whether the picture at `path` is animated, and whether its animation can
/// upload unchanged (`pictures::keeps_animation`), as web and Linux decide.
fn animation(path: &std::path::Path) -> std::result::Result<Option<bool>, String> {
    use std::io::Read;
    let read = std::fs::File::open(path).and_then(|file| {
        let size = file.metadata()?.len();
        if size > pictures::MAX_SOURCE_BYTES {
            return Err(std::io::Error::other("too large"));
        }
        let mut head = Vec::new();
        file.take(64 * 1024).read_to_end(&mut head)?;
        Ok((head, size as usize))
    });
    let (head, size) = read.map_err(|_| "Could not read that picture, or it is too large.")?;
    let animated = pictures::is_gif(&head) || pictures::animated_format(&head).is_some();
    Ok(animated.then(|| pictures::keeps_animation(size, &head)))
}

impl App {
    fn managed_space(&self) -> Option<String> {
        self.dialog
            .as_ref()
            .and_then(|d| d.inviting.as_deref())
            .and_then(InvitePeople::managed_space)
            .map(str::to_owned)
    }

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
                picking: mine && (icon.picking.is_some() || icon.fetching.is_some()),
                ask: icon
                    .animated
                    .as_ref()
                    .filter(|_| mine)
                    .map(|(_, keep)| *keep),
            }
        });
        self.dialog_changed();
    }

    /// Manage space opened: a change for another space is forgotten.
    pub(crate) fn load_space_icon(&mut self) {
        let space = self.managed_space();
        if let (Some(live), Some(space)) = (&mut self.live, space) {
            let icon = &mut live.space_icon;
            if icon.space.as_deref() != Some(space.as_str()) {
                icon.space = Some(space);
                icon.busy = None;
                icon.error = None;
                icon.picking = None;
                icon.fetching = None;
                icon.animated = None;
            }
        }
        self.space_icon_changed();
    }

    /// Clicks and UIA Invoke: the tile and Upload or Change icon choose a
    /// picture; Edit icon opens the current one in the editor; Remove icon
    /// removes it at once, as on web; an animated picture's question keeps
    /// its animation, edits a still or lets it go.
    pub(crate) fn space_icon_activate(&mut self, k: u8) {
        let hwnd = self.hwnd;
        if !self
            .dialog
            .as_ref()
            .is_some_and(|d| d.space_icon_enabled(k))
        {
            return;
        }
        let Some(space) = self.managed_space() else {
            return;
        };
        let Some(live) = &mut self.live else { return };
        let url = live.space_icon_url(&caper_client::notifications::Scope::Space(space.clone()));
        let session = live.profile_session();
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
            EDIT => {
                let (Some(url), Some((_, api, _))) = (url, session) else {
                    icon.error = Some("This icon is unavailable. Choose it again.".into());
                    return self.space_icon_changed();
                };
                let (tx, rx) = std::sync::mpsc::channel();
                let window = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let result = api
                        .fetch_media(&url)
                        .map_err(|_| "Could not download that picture. Try again.".to_string())
                        .and_then(|bytes| {
                            let ext = if pictures::is_gif(&bytes) {
                                "gif"
                            } else if bytes.len() >= 12
                                && &bytes[0..4] == b"RIFF"
                                && &bytes[8..12] == b"WEBP"
                            {
                                "webp"
                            } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                                "jpg"
                            } else {
                                "png"
                            };
                            let scratch = Arc::new(Scratch::new(ext));
                            std::fs::write(scratch.path(), bytes)
                                .map_err(|_| "Could not save that picture.".to_string())?;
                            Ok(scratch)
                        });
                    let _ = tx.send(result);
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            Some(windows::Win32::Foundation::HWND(window as _)),
                            crate::live::WM_LIVE,
                            windows::Win32::Foundation::WPARAM(0),
                            windows::Win32::Foundation::LPARAM(0),
                        );
                    }
                });
                icon.fetching = Some(rx);
            }
            REMOVE => {
                let sent = live.change_space_icon(space, None);
                live.space_icon.busy = sent.then_some(true);
            }
            KEEP => {
                if let Some((picked, _)) = icon.animated.take() {
                    let sent = live.change_space_icon(space, Some(picked));
                    live.space_icon.busy = sent.then_some(false);
                }
            }
            STILL => {
                if let Some((picked, _)) = icon.animated.take() {
                    self.open_space_icon_editor(space, picked);
                }
            }
            CANCEL => icon.animated = None,
            _ => {}
        }
        self.space_icon_changed();
    }

    /// A picture was chosen or downloaded: a still opens the editor; an
    /// animated one asks first.
    fn stage_space_icon(&mut self, space: String, picked: Picked) {
        let Some(live) = &mut self.live else { return };
        match animation(&picked.path) {
            Err(error) => live.space_icon.error = Some(error),
            Ok(Some(keep)) => live.space_icon.animated = Some((picked, keep)),
            Ok(None) => return self.open_space_icon_editor(space, picked),
        }
        self.space_icon_changed();
    }

    /// The editor's Done: the picture uploads with its crop and markup.
    pub fn space_icon_edited(&mut self, space: String, picked: Picked) {
        if let Some(live) = &mut self.live {
            let sent = live.change_space_icon(space, Some(picked));
            live.space_icon.busy = sent.then_some(false);
        }
        self.space_icon_changed();
    }

    /// The file dialog or the icon's download answered.
    pub(crate) fn poll_space_icon(&mut self) {
        let Some(live) = &mut self.live else { return };
        let icon = &mut live.space_icon;
        let space = icon.space.clone();
        let (mut staged, mut answered) = (None, false);
        match icon.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(paths)) => {
                icon.picking = None;
                answered = true;
                staged = paths.into_iter().next().map(|path| Picked {
                    path,
                    edit: None,
                    scratch: None,
                });
            }
            Some(Err(TryRecvError::Disconnected)) => {
                icon.picking = None;
                answered = true;
            }
            _ => {}
        }
        match icon.fetching.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                icon.fetching = None;
                answered = true;
                match result {
                    Ok(scratch) => {
                        staged = Some(Picked {
                            path: scratch.path().to_owned(),
                            edit: None,
                            scratch: Some(scratch),
                        })
                    }
                    Err(error) => icon.error = Some(error),
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                icon.fetching = None;
                answered = true;
            }
            _ => {}
        }
        if !answered {
            return;
        }
        match (staged, space) {
            (Some(picked), Some(space))
                if self.managed_space().as_deref() == Some(space.as_str()) =>
            {
                self.stage_space_icon(space, picked);
            }
            _ => self.space_icon_changed(),
        }
    }
}
