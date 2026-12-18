//! The inbox's Reply and React (web's `NotificationActions`, Linux's inline
//! reply): a row you can answer opens this dialog over the closed inbox. It
//! names where the reply goes ("Reply in #general", "Reply in thread",
//! "Reply in DM"), quotes the notification, and holds the reply's field,
//! Send and Add reaction. Neither opens the conversation, accepts a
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
        }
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
                        || self.inbox.as_ref().is_some_and(|v| v.uncertain))
            }
            Part::Emoji => !self.inbox.as_ref().is_some_and(|v| v.reacting),
            Part::Field => !self.busy,
            _ => true,
        }
    }

    /// Accessible names of the dialog's own parts.
    pub fn inbox_part_name(&self, part: Part) -> Option<String> {
        Some(match part {
            Part::Field => self.inbox_placeholder()?.to_owned(),
            Part::Emoji => REACT.into(),
            Part::Hint => self.inbox_status()?.to_owned(),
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
        let w = crate::overlay::width(&layout(g, REACT, &g.formats.button, 1e6)?)
            + 24.0
            + crate::overlay::BUTTON_ICON_W;
        parts.push((Part::Emoji, (0.0, y, w, BUTTON_H)));
        y += BUTTON_H;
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
        let kept = self
            .live
            .as_mut()
            .and_then(|l| l.activity_reply.take())
            .is_some();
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
                    live.send_activity_reply(text);
                }
                return self.inbox_reply_changed(false);
            }
            Part::Field => {
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            _ => {}
        }
        self.dialog_changed();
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
