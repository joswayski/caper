//! Settings' Typing status (web's `TypingStatusSettings`), a dialog opened
//! from Settings: a live preview, up to three emoji (each removes itself
//! when clicked) with Add emoji from the reaction picker, the word that
//! replaces "typing", Save (only while the draft differs from what is
//! saved) and Reset. `Live` keeps the saved status; the dialog keeps the
//! draft's emoji, and its field the word. Closing it returns to Settings.
use crate::App;
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{DIRECT_FIELD_H, Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, height, layout};
use crate::theme::*;
use crate::{EV_FOCUS, gfx};
use caper_client::model::TypingStatus;
use caper_client::typing_status::{self, EMOJI_MAX};
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

pub const NOTE: &str =
    "Add emoji and swap \u{201c}is typing\u{2026}\u{201d} for a word of your own.";
const EMOJI_LABEL: &str = "Emoji (up to 3)";
const VERB_LABEL: &str = "Instead of \u{201c}typing\u{201d}";
/// An emoji chip and the Add emoji button.
const CHIP: f32 = 40.0;
const BUTTON_H: f32 = 36.0;

/// The dialog's draft beyond its word: the saved status it started from
/// (None until loaded), its emoji, which saved value it took
/// (`Live::typing_status_loaded`), and whether the last save succeeded.
#[derive(Default)]
pub struct Draft {
    pub saved: Option<TypingStatus>,
    pub emojis: Vec<String>,
    pub loaded: u64,
    pub notice: bool,
}

impl Dialog {
    pub fn typing_status() -> Self {
        let field = crate::composer::Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::TypingStatus, None, field);
        d.typing = Some(Box::default());
        d
    }

    /// What Save would send.
    pub(crate) fn typing_draft(&self) -> TypingStatus {
        let emojis = self.typing.as_ref().map_or(&[][..], |t| &t.emojis[..]);
        typing_status::draft(emojis, &self.draft())
    }

    pub(crate) fn typing_changed(&self) -> bool {
        let saved = self.typing.as_ref().and_then(|t| t.saved.as_ref());
        typing_status::changed(saved, &self.typing_draft())
    }

    fn typing_loaded(&self) -> bool {
        self.typing.as_ref().is_some_and(|t| t.saved.is_some())
    }

    pub(crate) fn typing_part_enabled(&self, part: Part) -> bool {
        match part {
            Part::Primary => !self.busy && self.typing_changed(),
            Part::Emoji | Part::TypingEmoji(_) | Part::Reset | Part::Field => {
                !self.busy && self.typing_loaded()
            }
            _ => true,
        }
    }

    /// The word keeps the server's 24 characters.
    pub(crate) fn limit_typing_verb(&mut self) {
        if self.draft().chars().count() > typing_status::VERB_MAX {
            let verb = typing_status::clamp_verb(&self.draft());
            self.field.text = gfx::wide(&verb);
            self.field.caret = self.field.caret.min(self.field.text.len());
            self.field.anchor = self.field.anchor.min(self.field.text.len());
        }
    }

    /// The preview, as the conversation would show you typing.
    fn typing_preview(&self) -> typing_status::Indicator {
        let name = self.me.as_deref().unwrap_or("You");
        typing_status::indicator(&[(name, Some(&self.typing_draft()))])
    }

    /// Accessible names of the dialog's own parts.
    pub fn typing_part_name(&self, part: Part) -> Option<String> {
        Some(match part {
            Part::Preview => format!("Preview: {}", self.typing_preview().label),
            Part::Heading(0) => EMOJI_LABEL.into(),
            Part::Heading(_) | Part::Field => VERB_LABEL.into(),
            Part::Emoji => "Add a typing emoji".into(),
            Part::TypingEmoji(k) => format!(
                "Remove {}",
                self.typing
                    .as_ref()
                    .and_then(|t| t.emojis.get(k as usize))
                    .map_or("", String::as_str)
            ),
            Part::Reset => "Reset".into(),
            Part::Hint => "Saved.".into(),
            Part::Loading => "Loading\u{2026}".into(),
            _ => return None,
        })
    }

    /// The preview, the emoji row and the word's field, from `y`.
    pub(crate) fn relayout_typing(
        &mut self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        y += 12.0;
        parts.push((Part::Preview, (0.0, y, inner, 36.0)));
        y += 36.0 + 14.0;
        let h = height(&layout(g, EMOJI_LABEL, &g.formats.dialog_note, inner)?);
        parts.push((Part::Heading(0), (0.0, y, inner, h)));
        y += h + 6.0;
        let count = self.typing.as_ref().map_or(0, |t| t.emojis.len());
        let mut x = 0.0;
        for k in 0..count {
            parts.push((Part::TypingEmoji(k as u8), (x, y, CHIP, CHIP)));
            x += CHIP + 6.0;
        }
        if count < EMOJI_MAX {
            parts.push((Part::Emoji, (x, y, CHIP, CHIP)));
        }
        y += CHIP + 14.0;
        let h = height(&layout(g, VERB_LABEL, &g.formats.dialog_note, inner)?);
        parts.push((Part::Heading(1), (0.0, y, inner, h)));
        y += h + 6.0;
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, inner - 2.0 * FIELD_PAD_X)?;
        parts.push((Part::Field, (0.0, y, inner, DIRECT_FIELD_H)));
        y += DIRECT_FIELD_H;
        if self.typing.as_ref().is_some_and(|t| t.notice) && !self.typing_changed() {
            y += 8.0;
            let h = height(&layout(g, "Saved.", &g.formats.dialog_note, inner)?);
            parts.push((Part::Hint, (0.0, y, inner, h)));
            y += h;
        }
        if !self.typing_loaded() && self.error.is_none() {
            y += 8.0;
            let h = height(&layout(
                g,
                "Loading\u{2026}",
                &g.formats.dialog_note,
                inner,
            )?);
            parts.push((Part::Loading, (0.0, y, inner, h)));
            y += h;
        }
        Ok(y)
    }

    /// Reset, left of Cancel and Save, while a status is saved.
    pub(crate) fn relayout_typing_reset(
        &self,
        g: &Gfx,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<()> {
        let saved = self.typing.as_ref().and_then(|t| t.saved.as_ref());
        if !typing_status::resettable(saved) {
            return Ok(());
        }
        let Some(&(_, (_, y, _, _))) = parts.iter().find(|(p, _)| *p == Part::Primary) else {
            return Ok(());
        };
        let w = crate::overlay::width(&layout(g, "Reset", &g.formats.button, 1e6)?) + 24.0;
        parts.push((Part::Reset, (0.0, y, w, BUTTON_H)));
        Ok(())
    }

    /// Draws the dialog's own parts; false for the shared ones.
    pub(crate) fn draw_typing_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        (x, y, w, h): Rect,
    ) -> Result<bool> {
        let lit = self.hover == Some(part) && self.enabled(part);
        match part {
            Part::Preview => {
                let body = rect(x, y, x + w, y + h);
                stroke_round(dc, body, RADIUS, &g.brushes.border);
                let shown = self.typing_preview();
                let mut tx = x + 12.0;
                for emoji in &shown.emojis {
                    if let Some(entry) = crate::emoji::find(emoji) {
                        let top = y + (h - 16.0) / 2.0;
                        crate::emoji::draw(dc, entry, rect(tx, top, tx + 16.0, top + 16.0));
                        tx += 18.0;
                    }
                }
                if shown.emojis.is_empty() {
                    // The plain dots, still.
                    for i in 0..3 {
                        let cx = tx + 2.0 + i as f32 * 7.0;
                        let cy = y + h / 2.0;
                        fill_round(
                            dc,
                            rect(cx - 2.0, cy - 2.0, cx + 2.0, cy + 2.0),
                            2.0,
                            &g.brushes.muted,
                        );
                    }
                    tx += 18.0;
                }
                tx += 6.0;
                let l = layout(
                    g,
                    &shown.label,
                    &g.formats.dialog_note,
                    (x + w - tx).max(1.0),
                )?;
                crate::text::draw(dc, &l, tx, y + (h - height(&l)) / 2.0, &g.brushes.muted);
            }
            Part::Heading(k) => {
                let label = if k == 0 { EMOJI_LABEL } else { VERB_LABEL };
                let l = layout(g, label, &g.formats.dialog_note, w.max(1.0))?;
                crate::text::draw(dc, &l, x, y, &g.brushes.text);
            }
            Part::Hint => {
                let l = layout(g, "Saved.", &g.formats.dialog_note, w.max(1.0))?;
                crate::text::draw(dc, &l, x, y, &g.brushes.muted);
            }
            Part::Loading => {
                let l = layout(g, "Loading\u{2026}", &g.formats.dialog_note, w.max(1.0))?;
                crate::text::draw(dc, &l, x, y, &g.brushes.muted);
            }
            Part::Emoji | Part::TypingEmoji(_) => {
                let body = rect(x, y, x + w, y + h);
                let fill = if lit {
                    &g.brushes.raised
                } else {
                    &g.brushes.composer
                };
                fill_round(dc, body, RADIUS, fill);
                stroke_round(dc, body, RADIUS, &g.brushes.border);
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                let alpha = if self.enabled(part) { 1.0 } else { 0.5 };
                if let Part::TypingEmoji(k) = part {
                    let emoji = self.typing.as_ref().and_then(|t| t.emojis.get(k as usize));
                    if let Some(entry) = emoji.and_then(|e| crate::emoji::find(e)) {
                        crate::emoji::draw_with(
                            dc,
                            entry,
                            rect(cx - 10.0, cy - 10.0, cx + 10.0, cy + 10.0),
                            alpha,
                        );
                    }
                    if lit {
                        icons::draw(
                            dc,
                            Icon::Close,
                            rect(x + w - 15.0, y + 3.0, x + w - 3.0, y + 15.0),
                            text(),
                            1.0,
                        );
                    }
                } else {
                    icons::draw(
                        dc,
                        Icon::SmilePlus,
                        rect(cx - 9.0, cy - 9.0, cx + 9.0, cy + 9.0),
                        if lit { text() } else { text_muted() },
                        alpha,
                    );
                }
            }
            Part::Reset => {
                self.button(g, dc, part, "Reset", (x, y, w, h), Tone::Secondary)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl App {
    /// Settings' Edit typing status: the dialog over a closed Settings.
    pub fn open_typing_status(&mut self) {
        let Some(live) = &mut self.live else { return };
        live.load_typing_status();
        let me = live.account_name.clone();
        self.close_settings();
        let mut d = Dialog::typing_status();
        d.me = (!me.is_empty()).then_some(me);
        self.open_dialog(d);
        self.typing_status_changed();
    }

    /// The saved status, a save's progress or an error changed in `Live`:
    /// the open dialog follows it, taking a newly saved value as its draft.
    pub fn typing_status_changed(&mut self) {
        let (Some(live), Some(d)) = (
            &self.live,
            self.dialog
                .as_mut()
                .filter(|d| d.kind == Kind::TypingStatus),
        ) else {
            return;
        };
        let Some(t) = d.typing.as_mut() else { return };
        if t.loaded != live.typing_status_loaded {
            t.loaded = live.typing_status_loaded;
            t.saved.clone_from(&live.typing_status);
            let saved = live.typing_status.clone().unwrap_or_default();
            t.emojis = saved.emojis;
            d.field.text = gfx::wide(saved.verb.as_deref().unwrap_or_default());
            d.field.caret = d.field.text.len();
            d.field.anchor = d.field.caret;
        }
        t.notice = live.typing_status_notice;
        d.busy = live.typing_status_saving;
        d.error.clone_from(&live.typing_status_error);
        self.dialog_changed();
    }

    /// Clicks, Enter and UIA Invoke on the dialog's parts.
    pub fn typing_status_activate(&mut self, part: Part) {
        let Some(d) = &mut self.dialog else { return };
        match part {
            Part::Cancel | Part::Close => return self.dismiss_dialog(),
            Part::Emoji => return self.toggle_typing_emoji(),
            Part::TypingEmoji(k) => {
                if let Some(t) = d.typing.as_mut()
                    && (k as usize) < t.emojis.len()
                {
                    t.emojis.remove(k as usize);
                    t.notice = false;
                }
            }
            Part::Primary => {
                let draft = d.typing_draft();
                if let Some(live) = &mut self.live {
                    live.save_typing_status(draft);
                }
                return self.typing_status_changed();
            }
            Part::Reset => {
                if let Some(live) = &mut self.live {
                    live.save_typing_status(TypingStatus::default());
                }
                return self.typing_status_changed();
            }
            Part::Field => {
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            _ => {}
        }
        self.dialog_changed();
    }

    pub fn typing_emoji_open(&self) -> bool {
        self.picker
            .as_ref()
            .and_then(|p| p.insert.as_ref())
            .is_some_and(|(t, ..)| *t == crate::actions::InsertTarget::TypingStatus)
    }

    /// True when the emoji picker is floating over a modal dialog (category
    /// editor or typing status editor), so input/focus/UIA route to the picker first.
    pub fn dialog_emoji_open(&self) -> bool {
        self.category_emoji_open() || self.typing_emoji_open()
    }

    /// Add emoji: the reaction picker under it; a second press closes it.
    fn toggle_typing_emoji(&mut self) {
        if self.typing_emoji_open() {
            self.close_picker();
            return self.focus_typing_field();
        }
        let Some((x, y, _, h)) = self.dialog.as_ref().and_then(|d| d.part_rect(Part::Emoji)) else {
            return;
        };
        if let Some(d) = &mut self.dialog {
            d.field.focused = false;
        }
        self.open_insert_picker(crate::actions::InsertTarget::TypingStatus, (x, y + h + 4.0));
    }

    pub fn focus_typing_field(&mut self) {
        if let Some(d) = self
            .dialog
            .as_mut()
            .filter(|d| d.kind == Kind::TypingStatus)
        {
            d.field.focused = true;
            self.events |= EV_FOCUS;
            self.dialog_changed();
        }
    }

    /// The picker chose `emoji`: it joins the draft, up to three.
    pub fn choose_typing_emoji(&mut self, emoji: &str) {
        if let Some(t) = self.dialog.as_mut().and_then(|d| d.typing.as_mut())
            && t.emojis.len() < EMOJI_MAX
        {
            t.emojis.push(emoji.to_owned());
            t.notice = false;
        }
        self.focus_typing_field();
    }
}
