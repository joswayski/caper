//! The inbox's Reply and React (web's `NotificationActions`, Linux's inline
//! reply): a row you can answer opens this dialog over the closed inbox. It
//! names where the reply goes ("Reply in #general", "Reply in thread",
//! "Reply in DM"), quotes the notification, and holds the reply's field,
//! Send, Add reaction, Attach files (pasted files too) with each file's
//! upload and Remove, and GIF, which sends one on its own, as Linux's
//! inline reply. Files upload as soon as they are staged. Neither opens the conversation, accepts a
//! request or marks the row read. `Live::activity_reply` keeps the row and
//! the send's state; closing the dialog returns to the inbox.
use crate::App;
use crate::gfx::Gfx;
use crate::icons::Icon;
use crate::overlay::{DIRECT_FIELD_H, Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, height, layout};
use crate::{EV_FOCUS, actions::InsertTarget};
use caper_client::activity::Item;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

const REACT: &str = "Add reaction";
const UNCERTAIN: &str = "Your message may not have sent. Send again to make sure it arrives.";
const BUTTON_H: f32 = 32.0;
/// `Part::LinkAction`s: Attach files and GIF, then file `k`'s Remove at
/// `REMOVE + k`; `Part::Line(FILE + k)` is file `k`'s name and upload.
pub const ATTACH: u8 = 40;
pub const GIF: u8 = 41;
pub const REMOVE: u8 = 50;
pub const FILE: u8 = 50;

/// The row being answered and its send, kept in `Live`.
pub struct Reply {
    pub item: Item,
    pub sending: bool,
    pub reacting: bool,
    /// "Sending…", "Reply sent" or "Reaction added".
    pub status: Option<String>,
    pub error: Option<String>,
    /// An uncertain failed send retries with the same message id.
    pub retry_id: Option<String>,
    /// The client message id of the currently in-flight send, if any.
    pub active_client_id: Option<String>,
    /// Files staged on the reply, each uploading at once.
    pub files: Vec<caper_client::profile_dm::File>,
    /// A GIF on its way, and what to tell KLIPY once it is sent.
    pub share: Option<caper_client::klipy::Share>,
}

impl Reply {
    pub fn new(item: Item) -> Self {
        Self {
            item,
            sending: false,
            reacting: false,
            status: None,
            error: None,
            retry_id: None,
            active_client_id: None,
            files: Vec::new(),
            share: None,
        }
    }

    /// The draft can change: nothing sends and no retry waits.
    pub fn editable(&self) -> bool {
        !self.sending && self.retry_id.is_none()
    }
}

/// What the dialog shows beyond its field, copied from `Reply`.
#[derive(Default)]
pub struct View {
    pub title: String,
    pub note: String,
    pub placeholder: String,
    pub status: Option<String>,
    pub uncertain: bool,
    pub reacting: bool,
    /// Each staged file's name, upload status and whether it failed.
    pub files: Vec<(String, String, bool)>,
    /// Attach files and GIF show (uploads and KLIPY are ready).
    pub can_attach: bool,
    pub can_gif: bool,
    /// The draft can change (`Reply::editable`).
    pub editable: bool,
    /// The file dialog, while it is open.
    pub picking: Option<std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>>,
}

impl Dialog {
    pub fn inbox_reply(item: &Item) -> Self {
        let field = crate::composer::Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::InboxReply, None, field);
        d.inbox = Some(Box::new(View {
            title: item.reply_label(),
            note: format!("{}: {}", item.actor_name, item.body),
            placeholder: format!("Message {}", item.actor_name),
            ..Default::default()
        }));
        d
    }

    pub(crate) fn inbox_title(&self) -> String {
        self.inbox
            .as_ref()
            .map_or_else(String::new, |v| v.title.clone())
    }

    pub(crate) fn inbox_note(&self) -> String {
        self.inbox
            .as_ref()
            .map_or_else(String::new, |v| v.note.clone())
    }

    pub(crate) fn inbox_placeholder(&self) -> Option<&str> {
        self.inbox.as_ref().map(|v| v.placeholder.as_str())
    }

    /// What the line under the field says, if anything.
    fn inbox_status(&self) -> Option<&str> {
        let v = self.inbox.as_ref()?;
        if v.uncertain && !self.busy {
            return Some(UNCERTAIN);
        }
        v.status.as_deref()
    }

    pub(crate) fn inbox_part_enabled(&self, part: Part) -> bool {
        match part {
            Part::Primary => {
                !self.busy
                    && (!self.draft().trim().is_empty()
                        || self
                            .inbox
                            .as_ref()
                            .is_some_and(|v| v.uncertain || !v.files.is_empty()))
            }
            Part::Emoji => !self.inbox.as_ref().is_some_and(|v| v.reacting),
            Part::Field => self.inbox.as_ref().is_some_and(|v| v.editable),
            Part::LinkAction(ATTACH) => self.inbox.as_ref().is_some_and(|v| {
                v.editable
                    && v.picking.is_none()
                    && v.files.len() < caper_client::uploads::MAX_ATTACHMENTS
            }),
            Part::LinkAction(GIF) => self
                .inbox
                .as_ref()
                .is_some_and(|v| !self.busy && !v.uncertain),
            Part::LinkAction(_) => self.inbox.as_ref().is_some_and(|v| v.editable),
            _ => true,
        }
    }

    /// Accessible names of the dialog's own parts.
    pub fn inbox_part_name(&self, part: Part) -> Option<String> {
        Some(match part {
            Part::Field => self.inbox_placeholder()?.to_owned(),
            Part::Emoji => REACT.into(),
            Part::Hint => self.inbox_status()?.to_owned(),
            Part::LinkAction(ATTACH) => "Attach files".into(),
            Part::LinkAction(GIF) => "GIF".into(),
            Part::LinkAction(k) => {
                let (name, ..) = self
                    .inbox
                    .as_ref()?
                    .files
                    .get(k.checked_sub(REMOVE)? as usize)?;
                format!("Remove {name}")
            }
            Part::Line(k) => {
                let (name, status, _) = self
                    .inbox
                    .as_ref()?
                    .files
                    .get(k.checked_sub(FILE)? as usize)?;
                format!("{name} {status}").trim_end().to_owned()
            }
            _ => return None,
        })
    }

    /// The field, Add reaction and the status line, from `y`.
    pub(crate) fn relayout_inbox_reply(
        &mut self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        y += 14.0;
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, inner - 2.0 * FIELD_PAD_X)?;
        parts.push((Part::Field, (0.0, y, inner, DIRECT_FIELD_H)));
        y += DIRECT_FIELD_H + 10.0;
        let button_w = |label: &str| -> Result<f32> {
            Ok(
                crate::overlay::width(&layout(g, label, &g.formats.button, 1e6)?)
                    + 24.0
                    + crate::overlay::BUTTON_ICON_W,
            )
        };
        let (can_attach, can_gif, files) = self.inbox.as_ref().map_or((false, false, 0), |v| {
            (v.can_attach, v.can_gif, v.files.len())
        });
        let mut x = 0.0;
        let mut buttons = vec![(Part::Emoji, REACT)];
        if can_attach {
            buttons.push((Part::LinkAction(ATTACH), "Attach files"));
        }
        if can_gif {
            buttons.push((Part::LinkAction(GIF), "GIF"));
        }
        for (part, label) in buttons {
            let w = button_w(label)?;
            if x > 0.0 && x + w > inner {
                x = 0.0;
                y += BUTTON_H + 8.0;
            }
            parts.push((part, (x, y, w, BUTTON_H)));
            x += w + 8.0;
        }
        y += BUTTON_H;
        let remove_w = crate::overlay::width(&layout(g, "Remove", &g.formats.button, 1e6)?) + 24.0;
        for k in 0..files.min((u8::MAX - FILE) as usize) {
            y += 8.0;
            parts.push((
                Part::Line(FILE + k as u8),
                (0.0, y, (inner - remove_w - 8.0).max(40.0), BUTTON_H),
            ));
            parts.push((
                Part::LinkAction(REMOVE + k as u8),
                (inner - remove_w, y, remove_w, BUTTON_H),
            ));
            y += BUTTON_H;
        }
        if let Some(s) = self.inbox_status() {
            y += 8.0;
            let h = height(&layout(g, s, &g.formats.dialog_note, inner)?);
            parts.push((Part::Hint, (0.0, y, inner, h)));
            y += h;
        }
        Ok(y)
    }

    /// Draws the dialog's own parts; false for the shared ones.
    pub(crate) fn draw_inbox_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        (x, y, w, h): Rect,
    ) -> Result<bool> {
        match part {
            Part::Emoji => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::SmilePlus),
                REACT,
                (x, y, w, h),
                Tone::Secondary,
            )?,
            Part::LinkAction(ATTACH) => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Plus),
                "Attach files",
                (x, y, w, h),
                Tone::Secondary,
            )?,
            Part::LinkAction(GIF) => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Gif),
                "GIF",
                (x, y, w, h),
                Tone::Secondary,
            )?,
            Part::LinkAction(_) => {
                self.button(g, dc, part, "Remove", (x, y, w, h), Tone::Secondary)?
            }
            Part::Line(k) => {
                let Some((name, status, failed)) = self
                    .inbox
                    .as_ref()
                    .and_then(|v| v.files.get(k.checked_sub(FILE)? as usize))
                else {
                    return Ok(true);
                };
                let status = if status.is_empty() {
                    "Ready to send"
                } else {
                    status
                };
                let l = layout(g, name, &g.formats.direct_name, w.max(1.0))?;
                unsafe { l.SetMaxHeight(18.0)? };
                crate::text::draw(dc, &l, x, y, &g.brushes.text);
                let l = layout(g, status, &g.formats.direct_note, w.max(1.0))?;
                unsafe { l.SetMaxHeight(15.0)? };
                let brush = if *failed {
                    &g.brushes.error
                } else {
                    &g.brushes.muted
                };
                crate::text::draw(dc, &l, x, y + 17.0, brush);
            }
            Part::Hint => {
                let l = layout(
                    g,
                    self.inbox_status().unwrap_or_default(),
                    &g.formats.dialog_note,
                    w.max(1.0),
                )?;
                crate::text::draw(dc, &l, x, y, &g.brushes.muted);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl App {
    /// A row's Reply (`react`: its React): the dialog over the closed inbox,
    /// React opening the reaction picker at once.
    pub fn open_inbox_reply(&mut self, k: usize, react: bool) {
        let Some(live) = &mut self.live else { return };
        let Some(item) = live.activity_row_item(k) else {
            return;
        };
        let d = Dialog::inbox_reply(&item);
        live.activity_reply = Some(Reply::new(item));
        // The rows stay for the way back (`Live::close_activity`).
        self.close_settings();
        self.open_dialog(d);
        self.inbox_reply_changed(false);
        if react {
            self.toggle_inbox_react();
        }
    }

    /// Close, Cancel and Escape: back to the inbox, as it was.
    pub fn close_inbox_reply(&mut self) {
        if self.inbox_react_open() {
            self.close_picker();
        }
        if self.inbox_gifs_open() {
            self.close_gifs(false);
        }
        let kept = self.live.as_mut().is_some_and(|l| l.drop_activity_reply());
        self.close_dialog();
        if kept {
            self.open_inbox();
        }
    }

    /// The send or reaction moved on in `Live`: the dialog follows it, and
    /// a sent reply (`clear`) empties the field.
    pub fn inbox_reply_changed(&mut self, clear: bool) {
        let (Some(live), Some(d)) = (
            &self.live,
            self.dialog.as_mut().filter(|d| d.kind == Kind::InboxReply),
        ) else {
            return;
        };
        let Some(r) = &live.activity_reply else {
            return;
        };
        if let Some(v) = d.inbox.as_mut() {
            v.status.clone_from(&r.status);
            v.uncertain = r.retry_id.is_some();
            v.reacting = r.reacting;
            v.editable = r.editable();
            v.can_attach = live.uploads.is_some();
            v.can_gif = live.can_profile_gif();
            v.files = inbox_files(r);
        }
        d.busy = r.sending;
        d.error.clone_from(&r.error);
        if clear {
            d.field.text.clear();
            d.field.caret = 0;
            d.field.anchor = 0;
            d.field.focused = true;
            self.events |= EV_FOCUS;
        }
        self.dialog_changed();
    }

    /// Clicks, Enter and UIA Invoke on the dialog's parts.
    pub fn inbox_reply_activate(&mut self, part: Part) {
        let Some(d) = &mut self.dialog else { return };
        match part {
            Part::Cancel | Part::Close => return self.close_inbox_reply(),
            Part::Emoji => return self.toggle_inbox_react(),
            Part::Primary => {
                let text = d.draft();
                if let Some(live) = &mut self.live {
                    live.send_activity_reply(text, None);
                }
                return self.inbox_reply_changed(false);
            }
            Part::Field => {
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            Part::LinkAction(ATTACH) => {
                if let Some(v) = d.inbox.as_mut() {
                    v.picking = Some(crate::uploads::pick(self.hwnd));
                }
            }
            Part::LinkAction(GIF) => return self.toggle_inbox_gifs(),
            Part::LinkAction(k) if k >= REMOVE => {
                if let Some(live) = &mut self.live {
                    live.remove_activity_file((k - REMOVE) as usize);
                }
                return self.inbox_reply_changed(false);
            }
            _ => {}
        }
        self.dialog_changed();
    }

    /// Ctrl+V in the reply: copied files join it, as on Linux; false when
    /// the clipboard holds none, so the text pastes.
    pub fn paste_inbox_files(&mut self) -> bool {
        if !self
            .dialog
            .as_ref()
            .is_some_and(|d| d.inbox_part_enabled(Part::LinkAction(ATTACH)))
        {
            return false;
        }
        let files = crate::uploads::clipboard_files(self.hwnd);
        if files.is_empty() {
            return false;
        }
        if let Some(live) = &mut self.live {
            live.add_activity_files(
                files
                    .into_iter()
                    .map(|(path, scratch)| caper_client::profile_dm::File::staged(path, scratch))
                    .collect(),
            );
        }
        self.inbox_reply_changed(false);
        true
    }

    /// The worker woke: the file dialog's answer joins the reply, and the
    /// files' uploads show their progress.
    pub fn poll_inbox_reply(&mut self) {
        let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::InboxReply) else {
            return;
        };
        let Some(v) = d.inbox.as_mut() else { return };
        let paths = match v.picking.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(paths)) => Some(paths),
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Some(Vec::new()),
            _ => None,
        };
        let picked_answered = paths.is_some();
        if picked_answered {
            v.picking = None;
        }
        let shown = v.files.clone();
        if let (Some(paths), Some(live)) = (paths.filter(|p| !p.is_empty()), &mut self.live) {
            live.add_activity_files(
                paths
                    .into_iter()
                    .map(caper_client::profile_dm::File::picked)
                    .collect(),
            );
        }
        let now = self
            .live
            .as_ref()
            .and_then(|l| l.activity_reply.as_ref())
            .map(inbox_files)
            .unwrap_or_default();
        if picked_answered || now != shown {
            self.inbox_reply_changed(false);
        }
    }

    pub fn inbox_react_open(&self) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.insert.as_ref())
            .is_some_and(|(t, ..)| *t == InsertTarget::InboxReact)
    }

    /// Add reaction: the reaction picker, with your spaces' emoji, under
    /// it; a second press closes it.
    fn toggle_inbox_react(&mut self) {
        if self.inbox_react_open() {
            self.close_picker();
            return self.focus_inbox_field();
        }
        if self.inbox_gifs_open() {
            self.close_gifs(false);
        }
        let Some((x, y, _, h)) = self.dialog.as_ref().and_then(|d| d.part_rect(Part::Emoji)) else {
            return;
        };
        let space = self
            .live
            .as_ref()
            .and_then(|l| l.activity_reply.as_ref())
            .and_then(|r| r.item.space_id.clone());
        if let Some(d) = &mut self.dialog {
            d.field.focused = false;
        }
        self.open_insert_picker(InsertTarget::InboxReact, (x, y + h + 4.0));
        if let Some(p) = &mut self.picker {
            p.custom = true;
            p.space_id = space;
            p.refresh();
        }
        if let Some(live) = &mut self.live {
            live.emoji(caper_client::custom_emoji::Operation::Catalog);
        }
        self.picker_changed(true);
    }

    pub fn focus_inbox_field(&mut self) {
        if let Some(d) = self.dialog.as_mut().filter(|d| d.kind == Kind::InboxReply) {
            d.field.focused = true;
            self.events |= EV_FOCUS;
            self.dialog_changed();
        }
    }

    /// The picker chose `emoji`: the row gets it as a reaction.
    pub fn choose_inbox_react(&mut self, emoji: &str) {
        if let Some(live) = &mut self.live {
            live.react_activity_reply(emoji.to_owned());
        }
        self.inbox_reply_changed(false);
        self.focus_inbox_field();
    }
}

/// The reply's files as the dialog lists them.
fn inbox_files(r: &Reply) -> Vec<(String, String, bool)> {
    r.files
        .iter()
        .map(|f| {
            let (status, failed) = f.upload_status();
            (f.name(), status.to_owned(), failed)
        })
        .collect()
}
