//! Custom emoji, as web's `AddEmojiDialog` and `SpaceEmojiSettings`: Add
//! emoji (a picture prepared on the device so it fits, its name, and where
//! it goes when more than one space allows adding), opened from a reaction
//! picker or Manage space; and Manage space's Emoji section, listing the
//! space's emoji with Rename and Remove (confirmed first) where you may.
//! Pictures show their first frame, as every picture does here.
use crate::composer::Composer;
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::invite_people::InvitePeople;
use crate::overlay::{DIRECT_FIELD_H, Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, height, layout};
use crate::space_settings::Manage;
use crate::theme::*;
use crate::{App, EV_FOCUS, avatars, text};
use caper_client::custom_emoji::{self as custom, Operation, Outcome, SpaceEmojiList};
use caper_client::pictures::Prepared;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP;
use windows::core::Result;

/// `Part::EmojiForm`s: the steps' labels, the hint, Choose picture, the
/// preview, the colons inside the name field, and space choice `k` at
/// `SPACE + k`.
pub const STEP_CHOOSE: u8 = 0;
pub const HINT: u8 = 1;
pub const CHOOSE: u8 = 2;
pub const PREVIEW: u8 = 3;
pub const STEP_NAME: u8 = 4;
pub const COLON_OPEN: u8 = 5;
pub const COLON_CLOSE: u8 = 6;
pub const STEP_SPACE: u8 = 7;
pub const INTRO: u8 = 8;
pub const SPACE: u8 = 10;

/// `Part::SpaceEmoji`s: the section's heading, its guidance, Add emoji,
/// its loading or empty line and why the last change failed; then emoji
/// `i`'s row and its buttons (`slot`).
pub const HEAD: u16 = 0;
pub const GUIDE: u16 = 1;
pub const ADD: u16 = 2;
pub const STATUS: u16 = 3;
pub const FAILED: u16 = 4;
pub const SHARING: u16 = 5;
const ROWS: u16 = 10;
const PER_ROW: u16 = 6;
pub const ROW: u16 = 0;
pub const RENAME: u16 = 1;
pub const REMOVE: u16 = 2;
pub const SAVE: u16 = 3;
pub const CANCEL: u16 = 4;
pub const CONFIRM: u16 = 5;

/// A preview square, the picture inside it, and the section's rows.
const TILE: f32 = 96.0;
const TILE_PAD: f32 = 10.0;
const BUTTON_H: f32 = 36.0;
const CHOICE_H: f32 = 34.0;
const SPACE_ICON: f32 = 18.0;
const SPACE_ICON_GAP: f32 = 6.0;
const INTRO_ICON: f32 = 20.0;
const INTRO_GAP: f32 = 8.0;
pub(crate) const COLON_W: f32 = 12.0;
const ROW_H: f32 = 48.0;
const FACE: f32 = 32.0;
const ICON_BUTTON: f32 = 32.0;
const CONTROL_H: f32 = 38.0;
/// Where a row's name starts, after its picture.
const NAME_X: f32 = FACE + 12.0;

/// Emoji `i`'s `action` part.
pub fn slot(i: usize, action: u16) -> u16 {
    ROWS.saturating_add((i as u16).saturating_mul(PER_ROW)) + action
}

fn row_of(k: u16) -> Option<(usize, u16)> {
    k.checked_sub(ROWS)
        .map(|k| ((k / PER_ROW) as usize, k % PER_ROW))
}

/// The spaces you can add emoji to, from the catalog as last loaded.
fn creatable() -> Vec<custom::EmojiSpace> {
    custom::catalog()
        .map(|spaces| custom::creatable(&spaces).into_iter().cloned().collect())
        .unwrap_or_default()
}

fn draw_space_tile(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    space: &custom::EmojiSpace,
    tile: D2D_RECT_F,
) -> Result<()> {
    let icon = avatars::Avatar::new(None, &space.icon_asset, &space.icon_url);
    if !avatars::draw(dc, &icon, tile, 5.0) {
        fill_round(dc, tile, 5.0, &g.brushes.raised);
        stroke_round(dc, tile, 5.0, &g.brushes.border);
        let side = (tile.right - tile.left).max(1.0);
        let l = layout(g, &space.initial(), &g.formats.direct_note, side)?;
        let lw = crate::overlay::width(&l);
        let lh = height(&l);
        text::draw(
            dc,
            &l,
            tile.left + (side - lw) / 2.0,
            tile.top + ((tile.bottom - tile.top) - lh) / 2.0,
            &g.brushes.text,
        );
    }
    Ok(())
}

/// Requests for preparing pictures, unique so a late answer is dropped.
static REQUEST: AtomicU64 = AtomicU64::new(0);

/// An emoji name field formatted as typed (`custom::typed_name`, like a
/// channel name), the caret after the same typed text.
pub(crate) fn type_name(f: &mut Composer) {
    let typed = String::from_utf16_lossy(&f.text);
    let next = custom::typed_name(&typed);
    if next == typed {
        return;
    }
    let before = String::from_utf16_lossy(&f.text[..f.caret.min(f.text.len())]);
    let caret = custom::typed_name(&before).len().min(next.len());
    f.text = crate::gfx::wide(&next);
    f.caret = caret;
    f.anchor = caret;
}

/// Add emoji's draft beyond its name (the dialog's field).
#[derive(Default)]
pub struct Form {
    /// The known space Add emoji opened for, when any.
    pub initial: Option<String>,
    /// The space chosen (the first that allows adding until one is).
    pub space: Option<String>,
    /// The file dialog, while it is open.
    pub picking: Option<Receiver<Vec<PathBuf>>>,
    /// The picture being prepared, then the prepared one and its preview
    /// in the picture cache (`avatars::local`).
    pub request: u64,
    pub preparing: bool,
    pub picture: Option<Arc<Prepared>>,
    pub preview: Option<String>,
    /// The upload kept after a taken name (its picture, space and asset):
    /// another name sends only the name.
    pub uploaded: Option<(Arc<Prepared>, String, String)>,
    /// Manage space, when Add emoji opened from it: it shows again after.
    pub back: Option<Box<Dialog>>,
}

/// Manage space's Emoji section.
#[derive(Default)]
pub struct Section {
    /// You, whose own emoji `canCreate` lets you edit.
    pub me: Option<String>,
    pub list: Option<SpaceEmojiList>,
    pub error: Option<String>,
    /// The emoji being renamed (`numbers[EMOJI]` holds the draft), or
    /// whose removal awaits confirmation, and a change in flight.
    pub renaming: Option<String>,
    pub removing: Option<String>,
    pub pending: bool,
}

impl Section {
    fn editable(&self, i: usize) -> bool {
        self.list.as_ref().is_some_and(|list| {
            list.emojis
                .get(i)
                .is_some_and(|emoji| list.editable(emoji, self.me.as_deref()))
        })
    }
}

/// Manage space's `space` in dialog `d`, or in the one Add emoji will
/// return to.
fn managed<'a>(d: &'a mut Dialog, space: &str) -> Option<&'a mut InvitePeople> {
    if let Some(back) = d
        .add_emoji
        .as_deref_mut()
        .and_then(|f| f.back.as_deref_mut())
    {
        return managed(back, space);
    }
    d.inviting
        .as_deref_mut()
        .filter(|ip| matches!(ip.manage, Some(Manage::Space)) && ip.space == space)
}

impl Part {
    /// Add emoji's and the Emoji section's buttons, which clicks hit.
    pub(crate) fn emoji_button(self) -> bool {
        match self {
            Part::EmojiForm(k) => k == CHOOSE || k >= SPACE,
            Part::SpaceIcon(k) => Dialog::space_icon_button(k),
            Part::SpaceEmoji(k) => {
                k == ADD || k == SHARING || row_of(k).is_some_and(|(_, a)| a != ROW)
            }
            _ => false,
        }
    }
}

impl Dialog {
    /// Enter in the rename field saves it.
    pub(crate) fn emoji_save_part(&self) -> Option<Part> {
        let s = self.section()?;
        let id = s.renaming.as_ref()?;
        let i = s.list.as_ref()?.emojis.iter().position(|e| &e.id == id)?;
        Some(Part::SpaceEmoji(slot(i, SAVE)))
    }

    pub fn add_emoji(form: Form) -> Self {
        let field = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        let mut d = Self::new(Kind::AddEmoji, None, field);
        d.add_emoji = Some(Box::new(form));
        d
    }

    /// The known space Add emoji opened for, when you may add emoji there.
    fn known_emoji_space(&self) -> Option<custom::EmojiSpace> {
        let id = self.add_emoji.as_ref()?.initial.as_deref()?;
        creatable().into_iter().find(|space| space.id == id)
    }

    /// The single destination space shown in the description when the chooser is skipped.
    fn target_emoji_space(&self) -> Option<custom::EmojiSpace> {
        if let Some(known) = self.known_emoji_space() {
            return Some(known);
        }
        let spaces = creatable();
        (spaces.len() == 1)
            .then(|| spaces.into_iter().next())
            .flatten()
    }

    /// Where the emoji goes: the known space, else the chosen space while it
    /// allows adding, else the first that does.
    fn emoji_space(&self) -> Option<String> {
        if let Some(known) = self.known_emoji_space() {
            return Some(known.id);
        }
        let spaces = creatable();
        self.add_emoji
            .as_ref()
            .and_then(|f| f.space.clone())
            .filter(|id| spaces.iter().any(|space| &space.id == id))
            .or_else(|| spaces.first().map(|space| space.id.clone()))
    }

    pub(crate) fn add_emoji_primary(&self) -> &'static str {
        if self.busy { "Saving\u{2026}" } else { "Save" }
    }

    pub fn emoji_form_text(&self, k: u8) -> String {
        let form = self.add_emoji.as_deref();
        match k {
            INTRO => match self.target_emoji_space() {
                Some(space) => {
                    if space.emoji_sharing {
                        format!(
                            "Everyone in {} can react with it, anywhere in Caper.",
                            space.name
                        )
                    } else {
                        format!(
                            "Everyone in {} can react with it in this space.",
                            space.name
                        )
                    }
                }
                None => {
                    let chosen_sharing = self
                        .emoji_space()
                        .and_then(|id| creatable().into_iter().find(|space| space.id == id))
                        .is_some_and(|space| space.emoji_sharing);
                    if chosen_sharing {
                        custom::DESCRIPTION_SHARED.into()
                    } else {
                        custom::DESCRIPTION.into()
                    }
                }
            },
            STEP_CHOOSE => custom::CHOOSE_STEP.into(),
            HINT => custom::CHOOSE_HINT.into(),
            CHOOSE if form.is_some_and(|f| f.preparing) => "Preparing\u{2026}".into(),
            CHOOSE if form.is_some_and(|f| f.picture.is_some()) => "Choose another".into(),
            CHOOSE => "Choose picture".into(),
            PREVIEW => "Preview".into(),
            STEP_NAME => custom::NAME_STEP.into(),
            COLON_OPEN | COLON_CLOSE => ":".into(),
            STEP_SPACE => custom::SPACE_STEP.into(),
            _ => creatable()
                .get((k - SPACE) as usize)
                .map_or_else(String::new, |space| space.name.clone()),
        }
    }

    fn emoji_space_chosen(&self, k: u8) -> bool {
        let chosen = self.emoji_space();
        creatable()
            .get(k.saturating_sub(SPACE) as usize)
            .is_some_and(|space| Some(&space.id) == chosen.as_ref())
    }

    /// Accessible names of the form's parts.
    pub fn emoji_form_name(&self, k: u8) -> String {
        match k {
            COLON_OPEN | COLON_CLOSE => String::new(),
            _ if k >= SPACE => {
                let selected = if self.emoji_space_chosen(k) {
                    ", selected"
                } else {
                    ""
                };
                format!("Add it to: {}{selected}", self.emoji_form_text(k))
            }
            _ => self.emoji_form_text(k),
        }
    }

    pub(crate) fn emoji_form_enabled(&self, k: u8) -> bool {
        match k {
            CHOOSE => !self.busy && self.add_emoji.as_ref().is_some_and(|f| !f.preparing),
            _ => !self.busy,
        }
    }

    /// The steps, from `y`: the picture and its preview, the name between
    /// colons inside its field, and the spaces when more than one allows
    /// adding.
    pub(crate) fn relayout_add_emoji(
        &mut self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        // The steps' texts don't change with the draft.
        let text = |parts: &mut Vec<(Part, Rect)>, k: u8, format, y: f32| -> Result<f32> {
            let s = match k {
                STEP_CHOOSE => custom::CHOOSE_STEP,
                STEP_NAME => custom::NAME_STEP,
                _ => custom::SPACE_STEP,
            };
            let h = height(&layout(g, s, format, inner)?);
            parts.push((Part::EmojiForm(k), (0.0, y, inner, h)));
            Ok(h)
        };
        y += 8.0;
        let target = self.target_emoji_space();
        let intro_w = if target.is_some() {
            (inner - INTRO_ICON - INTRO_GAP).max(40.0)
        } else {
            inner
        };
        let intro_h = height(&layout(
            g,
            &self.emoji_form_text(INTRO),
            &g.formats.direct_note,
            intro_w,
        )?);
        let intro_h = if target.is_some() {
            intro_h.max(INTRO_ICON)
        } else {
            intro_h
        };
        parts.push((Part::EmojiForm(INTRO), (0.0, y, inner, intro_h)));
        y += intro_h + 16.0;
        y += text(parts, STEP_CHOOSE, &g.formats.direct_name, y)? + 8.0;
        let meta_x = TILE + 16.0;
        let meta_w = (inner - meta_x).max(80.0);
        let hint_h = height(&layout(
            g,
            custom::CHOOSE_HINT,
            &g.formats.direct_note,
            meta_w,
        )?);
        let widest = ["Choose picture", "Choose another", "Preparing\u{2026}"]
            .iter()
            .map(|s| {
                Ok(crate::overlay::width(&layout(
                    g,
                    s,
                    &g.formats.button,
                    1e6,
                )?))
            })
            .collect::<Result<Vec<f32>>>()?
            .into_iter()
            .fold(0.0, f32::max);
        let meta_gap = 10.0;
        let meta_h = hint_h + meta_gap + BUTTON_H;
        let row_h = TILE.max(meta_h);
        let preview_y = y + (row_h - TILE) / 2.0;
        let meta_y = y + (row_h - meta_h) / 2.0;
        parts.push((Part::EmojiForm(PREVIEW), (0.0, preview_y, TILE, TILE)));
        parts.push((Part::EmojiForm(HINT), (meta_x, meta_y, meta_w, hint_h)));
        parts.push((
            Part::EmojiForm(CHOOSE),
            (
                meta_x,
                meta_y + hint_h + meta_gap,
                (widest + 24.0).min(meta_w),
                BUTTON_H,
            ),
        ));
        y += row_h;
        y += 18.0;
        y += text(parts, STEP_NAME, &g.formats.direct_name, y)? + 6.0;
        // The text starts after the opening colon (`Dialog::relayout`
        // offsets the caret by `COLON_W`); the colons draw over the field.
        let text_w = (inner - 2.0 * (FIELD_PAD_X + COLON_W)).max(40.0);
        self.field
            .relayout_with(g, &g.formats.composer, 15.0, text_w)?;
        parts.push((Part::Field, (0.0, y, inner, DIRECT_FIELD_H)));
        parts.push((
            Part::EmojiForm(COLON_OPEN),
            (FIELD_PAD_X, y, COLON_W, DIRECT_FIELD_H),
        ));
        parts.push((
            Part::EmojiForm(COLON_CLOSE),
            (inner - FIELD_PAD_X - COLON_W, y, COLON_W, DIRECT_FIELD_H),
        ));
        y += DIRECT_FIELD_H;
        let spaces = creatable();
        if self.known_emoji_space().is_none() && spaces.len() > 1 {
            y += 18.0;
            y += text(parts, STEP_SPACE, &g.formats.direct_name, y)? + 6.0;
            let mut x = 0.0;
            for (k, space) in spaces.iter().enumerate().take((u8::MAX - SPACE) as usize) {
                let l = layout(g, &space.name, &g.formats.button, 1e6)?;
                let bw =
                    (SPACE_ICON + SPACE_ICON_GAP + crate::overlay::width(&l) + 20.0).min(inner);
                if x > 0.0 && x + bw > inner {
                    x = 0.0;
                    y += CHOICE_H + 6.0;
                }
                parts.push((Part::EmojiForm(SPACE + k as u8), (x, y, bw, CHOICE_H)));
                x += bw + 6.0;
            }
            y += CHOICE_H;
        }
        Ok(y)
    }

    pub(crate) fn draw_add_emoji_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: u8,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let part = Part::EmojiForm(k);
        let draw = |format, brush, ty: f32| -> Result<()> {
            let l = layout(g, &self.emoji_form_text(k), format, w.max(1.0))?;
            text::draw(dc, &l, x, ty, brush);
            Ok(())
        };
        match k {
            INTRO => {
                if let Some(target) = self.target_emoji_space() {
                    let tile = rect(
                        x,
                        y + (h - INTRO_ICON) / 2.0,
                        x + INTRO_ICON,
                        y + (h + INTRO_ICON) / 2.0,
                    );
                    draw_space_tile(g, dc, &target, tile)?;
                    let tw = (w - INTRO_ICON - INTRO_GAP).max(1.0);
                    let l = layout(g, &self.emoji_form_text(INTRO), &g.formats.direct_note, tw)?;
                    let lh = height(&l);
                    text::draw(
                        dc,
                        &l,
                        x + INTRO_ICON + INTRO_GAP,
                        y + (h - lh) / 2.0,
                        &g.brushes.muted,
                    );
                } else {
                    draw(&g.formats.direct_note, &g.brushes.muted, y)?;
                }
            }
            STEP_CHOOSE | STEP_NAME | STEP_SPACE => {
                draw(&g.formats.direct_name, &g.brushes.text, y)?
            }
            HINT => draw(&g.formats.direct_note, &g.brushes.muted, y)?,
            COLON_OPEN | COLON_CLOSE => {
                let l = layout(g, ":", &g.formats.composer, 1e6)?;
                let lw = crate::overlay::width(&l);
                text::draw(
                    dc,
                    &l,
                    x + (w - lw) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.muted,
                );
            }
            CHOOSE => self.button(
                g,
                dc,
                part,
                &self.emoji_form_text(k),
                (x, y, w, h),
                Tone::Secondary,
            )?,
            PREVIEW => {
                let tile = rect(x, y, x + TILE, y + TILE);
                fill_round(dc, tile, 12.0, &g.brushes.composer);
                stroke_round(dc, tile, 12.0, &g.brushes.border);
                if let Some(key) = self.add_emoji.as_ref().and_then(|f| f.preview.as_ref()) {
                    avatars::draw_local(
                        dc,
                        key,
                        rect(
                            x + TILE_PAD,
                            y + TILE_PAD,
                            x + TILE - TILE_PAD,
                            y + TILE - TILE_PAD,
                        ),
                    );
                } else {
                    let (cx, cy) = (x + TILE / 2.0, y + TILE / 2.0);
                    icons::draw(
                        dc,
                        Icon::Images,
                        rect(cx - 14.0, cy - 14.0, cx + 14.0, cy + 14.0),
                        text_muted(),
                        1.0,
                    );
                }
            }
            _ => {
                // A space choice: a pill with the space's icon/initial and name, outlined when chosen.
                let lit = self.hover == Some(part) && self.enabled(part);
                let chosen = self.emoji_space_chosen(k);
                let body = rect(x, y, x + w, y + h);
                let fill = if chosen || lit {
                    &g.brushes.raised
                } else {
                    &g.brushes.composer
                };
                fill_round(dc, body, 8.0, fill);
                let stroke = if chosen {
                    g.solid(terracotta())?
                } else {
                    g.brushes.border.clone()
                };
                stroke_round(dc, body, 8.0, &stroke);
                let mut tx = x + 8.0;
                if let Some(space) = creatable().into_iter().nth((k - SPACE) as usize) {
                    let tile = rect(
                        tx,
                        y + (h - SPACE_ICON) / 2.0,
                        tx + SPACE_ICON,
                        y + (h + SPACE_ICON) / 2.0,
                    );
                    draw_space_tile(g, dc, &space, tile)?;
                    tx += SPACE_ICON + SPACE_ICON_GAP;
                }
                let l = layout(
                    g,
                    &self.emoji_form_text(k),
                    &g.formats.button,
                    (x + w - tx - 8.0).max(1.0),
                )?;
                unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                let brush = if chosen {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(dc, &l, tx, y + (h - height(&l)) / 2.0, brush);
            }
        }
        Ok(())
    }

    // ---- Manage space → Emoji -------------------------------------------------

    fn section(&self) -> Option<&Section> {
        self.inviting
            .as_deref()
            .filter(|ip| matches!(ip.manage, Some(Manage::Space)))
            .map(|ip| &ip.emoji)
    }

    pub fn space_emoji_text(&self, k: u16) -> String {
        let Some(s) = self.section() else {
            return String::new();
        };
        let emoji = |i: usize| s.list.as_ref().and_then(|l| l.emojis.get(i));
        match k {
            HEAD => custom::SECTION_TITLE.into(),
            GUIDE => {
                if s.list.as_ref().is_some_and(|l| l.emoji_sharing) {
                    custom::SECTION_DESCRIPTION_SHARED.into()
                } else {
                    custom::SECTION_DESCRIPTION.into()
                }
            }
            SHARING => custom::SHARING_LABEL.into(),
            ADD => custom::TITLE.into(),
            STATUS if s.list.is_none() => "Loading emoji\u{2026}".into(),
            STATUS => custom::SECTION_EMPTY.into(),
            FAILED => s.error.clone().unwrap_or_default(),
            _ => match row_of(k) {
                Some((i, ROW)) => emoji(i).map_or_else(String::new, |e| format!(":{}:", e.name)),
                Some((i, RENAME)) => {
                    emoji(i).map_or_else(String::new, |e| format!("Rename :{}:", e.name))
                }
                Some((i, REMOVE)) => {
                    emoji(i).map_or_else(String::new, |e| format!("Remove :{}:", e.name))
                }
                Some((_, SAVE)) => "Save name".into(),
                Some((_, CANCEL)) if s.removing.is_some() => "Keep emoji".into(),
                Some((_, CANCEL)) => "Cancel rename".into(),
                Some((_, CONFIRM)) => "Remove".into(),
                _ => String::new(),
            },
        }
    }

    /// A row's accessible name: the emoji and who added it.
    pub fn space_emoji_name(&self, k: u16) -> String {
        let added = row_of(k)
            .filter(|(_, action)| *action == ROW)
            .and_then(|(i, _)| self.section()?.list.as_ref()?.emojis.get(i))
            .map(|e| e.added_by());
        match added {
            Some(added) => format!("{}, {added}", self.space_emoji_text(k)),
            None => self.space_emoji_text(k),
        }
    }

    pub(crate) fn space_emoji_enabled(&self, k: u16) -> bool {
        let Some(s) = self.section() else {
            return false;
        };
        if k == SHARING {
            return !s.pending && s.list.as_ref().is_some_and(|l| l.can_manage);
        }
        match row_of(k) {
            Some((_, ROW)) | None => true,
            Some((i, _)) => !s.pending && s.editable(i),
        }
    }

    /// The width the rename field leaves for Save name and Cancel.
    pub(crate) fn emoji_name_w(inner: f32) -> f32 {
        (inner - NAME_X - 2.0 * (ICON_BUTTON + 6.0)).max(60.0)
    }

    /// The heading, guidance, rows, Add emoji and why the last change
    /// failed, from `y`.
    pub(crate) fn relayout_space_emoji(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let Some(s) = self.section() else {
            return Ok(y);
        };
        let text = |parts: &mut Vec<(Part, Rect)>, k: u16, format, y: f32| -> Result<f32> {
            let h = height(&layout(g, &self.space_emoji_text(k), format, inner)?);
            parts.push((Part::SpaceEmoji(k), (0.0, y, inner, h)));
            Ok(h)
        };
        y += text(parts, HEAD, &g.formats.direct_name, y)? + 6.0;
        y += text(parts, GUIDE, &g.formats.direct_note, y)? + 10.0;
        if s.error.is_some() {
            y += text(parts, FAILED, &g.formats.error, y)? + 8.0;
        }
        match &s.list {
            None if s.error.is_some() => {}
            None => y += text(parts, STATUS, &g.formats.direct_note, y)?,
            Some(list) => {
                if list.can_manage {
                    let lh = height(&layout(
                        g,
                        custom::SHARING_LABEL,
                        &g.formats.direct_note,
                        (inner - 52.0).max(80.0),
                    )?);
                    let sh = lh.max(22.0) + 14.0;
                    parts.push((Part::SpaceEmoji(SHARING), (0.0, y, inner, sh)));
                    y += sh + 8.0;
                }
                if list.emojis.is_empty() {
                    y += text(parts, STATUS, &g.formats.direct_note, y)?;
                }
                let button = |i: usize, action: u16, n: f32, y: f32| {
                    let x = inner - n * (ICON_BUTTON + 6.0) + 6.0;
                    (
                        Part::SpaceEmoji(slot(i, action)),
                        (x, y + (ROW_H - ICON_BUTTON) / 2.0, ICON_BUTTON, ICON_BUTTON),
                    )
                };
                for (i, emoji) in list.emojis.iter().enumerate() {
                    let row = Part::SpaceEmoji(slot(i, ROW));
                    if s.renaming.as_ref() == Some(&emoji.id) {
                        parts.push((row, (0.0, y, FACE, ROW_H)));
                        parts.push((
                            Part::Number(crate::custom_links::EMOJI),
                            (
                                NAME_X,
                                y + (ROW_H - CONTROL_H) / 2.0,
                                Self::emoji_name_w(inner),
                                CONTROL_H,
                            ),
                        ));
                        parts.push(button(i, SAVE, 2.0, y));
                        parts.push(button(i, CANCEL, 1.0, y));
                    } else if s.removing.as_ref() == Some(&emoji.id) {
                        let rw =
                            crate::overlay::width(&layout(g, "Remove", &g.formats.button, 1e6)?)
                                + 24.0;
                        let cx = inner - ICON_BUTTON;
                        parts.push((row, (0.0, y, (cx - rw - 12.0).max(FACE), ROW_H)));
                        parts.push((
                            Part::SpaceEmoji(slot(i, CONFIRM)),
                            (
                                cx - rw - 6.0,
                                y + (ROW_H - ICON_BUTTON) / 2.0,
                                rw,
                                ICON_BUTTON,
                            ),
                        ));
                        parts.push(button(i, CANCEL, 1.0, y));
                    } else if s.editable(i) {
                        let rw = inner - 2.0 * (ICON_BUTTON + 6.0) - 6.0;
                        parts.push((row, (0.0, y, rw, ROW_H)));
                        parts.push(button(i, RENAME, 2.0, y));
                        parts.push(button(i, REMOVE, 1.0, y));
                    } else {
                        parts.push((row, (0.0, y, inner, ROW_H)));
                    }
                    y += ROW_H;
                }
                if list.can_create {
                    y += 8.0;
                    let l = layout(g, custom::TITLE, &g.formats.button, 1e6)?;
                    let bw = crate::overlay::width(&l) + 24.0 + crate::overlay::BUTTON_ICON_W;
                    parts.push((Part::SpaceEmoji(ADD), (0.0, y, bw, BUTTON_H)));
                    y += BUTTON_H;
                }
            }
        }
        Ok(y)
    }

    pub(crate) fn draw_space_emoji_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: u16,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(s) = self.section() else {
            return Ok(());
        };
        let part = Part::SpaceEmoji(k);
        let draw = |s: &str, format, brush, tx: f32, ty: f32, tw: f32| -> Result<()> {
            let l = layout(g, s, format, tw.max(1.0))?;
            unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
            text::draw(dc, &l, tx, ty, brush);
            Ok(())
        };
        let icon_button = |icon: Icon, tone: Tone| -> Result<()> {
            self.button(g, dc, part, "", (x, y, w, h), tone)?;
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            let color = if self.enabled(part) {
                text()
            } else {
                text_muted()
            };
            icons::draw(
                dc,
                icon,
                rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0),
                color,
                1.0,
            );
            Ok(())
        };
        match k {
            HEAD => {
                let l = layout(g, &self.space_emoji_text(k), &g.formats.direct_name, w)?;
                text::draw(dc, &l, x, y, &g.brushes.text);
            }
            GUIDE | STATUS => {
                let l = layout(g, &self.space_emoji_text(k), &g.formats.direct_note, w)?;
                text::draw(dc, &l, x, y, &g.brushes.muted);
            }
            FAILED => {
                let l = layout(g, &self.space_emoji_text(k), &g.formats.error, w)?;
                text::draw(dc, &l, x, y, &g.brushes.error);
            }
            SHARING => {
                let on = s.list.as_ref().is_some_and(|l| l.emoji_sharing);
                let l = layout(
                    g,
                    custom::SHARING_LABEL,
                    &g.formats.direct_note,
                    (w - 52.0).max(1.0),
                )?;
                let lh = height(&l);
                text::draw(dc, &l, x, y + (h - lh) / 2.0, &g.brushes.text);
                crate::settings::switch(
                    g,
                    dc,
                    x + w - 40.0,
                    y + (h - 22.0) / 2.0,
                    self.enabled(part),
                    if on { 1.0 } else { 0.0 },
                    self.hover == Some(part),
                )?;
            }
            ADD => self.icon_button(
                g,
                dc,
                part,
                Some(Icon::Plus),
                custom::TITLE,
                (x, y, w, h),
                Tone::Secondary,
            )?,
            _ => match row_of(k) {
                Some((i, ROW)) => {
                    let Some(emoji) = s.list.as_ref().and_then(|l| l.emojis.get(i)) else {
                        return Ok(());
                    };
                    let face = rect(x, y + (h - FACE) / 2.0, x + FACE, y + (h + FACE) / 2.0);
                    let shown = avatars::draw_emoji(dc, &emoji.emoji(), face);
                    if !shown {
                        // `:name:` until the picture loads.
                        let l = layout(
                            g,
                            &format!(":{}:", emoji.name),
                            &g.formats.direct_note,
                            FACE,
                        )?;
                        unsafe { l.SetMaxHeight(FACE)? };
                        text::draw(dc, &l, x, face.top, &g.brushes.muted);
                    }
                    if s.renaming.as_ref() == Some(&emoji.id) {
                        return Ok(());
                    }
                    let tw = w - NAME_X;
                    let name = format!(":{}:", emoji.name);
                    if s.removing.as_ref() == Some(&emoji.id) {
                        draw(
                            &format!("Remove {name}?"),
                            &g.formats.direct_name,
                            &g.brushes.text,
                            x + NAME_X,
                            y + (h - 20.0) / 2.0,
                            tw,
                        )?;
                    } else {
                        draw(
                            &name,
                            &g.formats.direct_name,
                            &g.brushes.text,
                            x + NAME_X,
                            y + 5.0,
                            tw,
                        )?;
                        draw(
                            &emoji.added_by(),
                            &g.formats.direct_note,
                            &g.brushes.muted,
                            x + NAME_X,
                            y + 26.0,
                            tw,
                        )?;
                    }
                }
                Some((_, RENAME)) => icon_button(Icon::Pencil, Tone::Secondary)?,
                Some((_, REMOVE)) => icon_button(Icon::Trash, Tone::Secondary)?,
                Some((_, SAVE)) => icon_button(Icon::Check, Tone::Secondary)?,
                Some((_, CANCEL)) => icon_button(Icon::Close, Tone::Secondary)?,
                Some((_, CONFIRM)) => {
                    self.button(g, dc, part, "Remove", (x, y, w, h), Tone::Danger)?
                }
                _ => {}
            },
        }
        Ok(())
    }

    /// The rename's draft, as typed.
    fn emoji_draft(&self) -> String {
        self.inviting.as_deref().map_or_else(String::new, |ip| {
            String::from_utf16_lossy(&ip.numbers[crate::custom_links::EMOJI as usize].text)
        })
    }

    /// Rename, Save name, Cancel, Remove and its confirmation: the request
    /// to send, if any.
    pub(crate) fn space_emoji_activate(&mut self, k: u16) -> Option<Operation> {
        let draft = self.emoji_draft();
        let ip = self.inviting.as_deref_mut()?;
        let space = ip.space.clone();
        let s = &mut ip.emoji;
        if k == SHARING {
            let list = s.list.as_ref()?;
            if s.pending || !list.can_manage {
                return None;
            }
            let next = !list.emoji_sharing;
            s.pending = true;
            s.error = None;
            return Some(Operation::SetSharing {
                space,
                emoji_sharing: next,
            });
        }
        let (i, action) = row_of(k)?;
        let emoji = s.list.as_ref()?.emojis.get(i)?.clone();
        if action != ROW && (s.pending || !s.editable(i)) {
            return None;
        }
        match action {
            RENAME => {
                s.renaming = Some(emoji.id.clone());
                s.removing = None;
                s.error = None;
                let f = &mut ip.numbers[crate::custom_links::EMOJI as usize];
                *f = crate::custom_links::number(&emoji.name);
                ip.seen[crate::custom_links::EMOJI as usize] = f.text.clone();
                ip.focus = Some(crate::custom_links::EMOJI);
                self.field.focused = false;
                None
            }
            REMOVE => {
                s.removing = Some(emoji.id.clone());
                s.renaming = None;
                s.error = None;
                if ip.focus == Some(crate::custom_links::EMOJI) {
                    ip.focus = None;
                }
                None
            }
            CANCEL => {
                s.renaming = None;
                s.removing = None;
                s.error = None;
                if ip.focus == Some(crate::custom_links::EMOJI) {
                    ip.focus = None;
                }
                None
            }
            SAVE => {
                let name = custom::normalized_name(&draft);
                if !custom::valid_name(&name) {
                    s.error = Some(custom::NAME_RULE.into());
                    return None;
                }
                if name == emoji.name {
                    s.renaming = None;
                    ip.focus = None;
                    return None;
                }
                s.pending = true;
                s.error = None;
                Some(Operation::Rename {
                    space,
                    id: emoji.id,
                    name,
                })
            }
            CONFIRM => {
                s.pending = true;
                s.error = None;
                Some(Operation::Remove {
                    space,
                    id: emoji.id,
                })
            }
            _ => None,
        }
    }

    /// Escape closes a rename or a removal's confirmation first.
    pub(crate) fn space_emoji_layered(&self) -> bool {
        self.section()
            .is_some_and(|s| s.renaming.is_some() || s.removing.is_some())
    }

    pub(crate) fn space_emoji_back(&mut self) {
        if let Some(ip) = self.inviting.as_deref_mut() {
            ip.emoji.renaming = None;
            ip.emoji.removing = None;
            ip.emoji.error = None;
            if ip.focus == Some(crate::custom_links::EMOJI) {
                ip.focus = None;
            }
        }
    }
}

impl App {
    /// Opens Add emoji, with `space` chosen when given. From Manage space,
    /// that dialog shows again once this one closes.
    pub fn open_add_emoji(&mut self, space: Option<String>) {
        let Some(live) = &self.live else { return };
        live.emoji(Operation::Catalog);
        let back = self
            .dialog
            .take_if(|d| matches!(d.managing(), Some(Manage::Space)))
            .map(Box::new);
        self.open_dialog(Dialog::add_emoji(Form {
            initial: space.clone(),
            space,
            back,
            ..Default::default()
        }));
    }

    /// Cancel, Close, Escape and a saved emoji: back to Manage space when
    /// Add emoji opened from it, else to the composer.
    pub(crate) fn close_add_emoji(&mut self) {
        let form = self.dialog.as_mut().and_then(|d| d.add_emoji.take());
        self.close_dialog();
        let back = form.and_then(|mut form| {
            if let Some(key) = &form.preview {
                avatars::forget_local(key);
            }
            form.back.take()
        });
        match back {
            Some(back) => self.open_dialog(*back),
            None => self.set_composer_focus(true),
        }
    }

    /// Clicks, Enter and UIA Invoke on Add emoji's parts.
    pub(crate) fn add_emoji_activate(&mut self, part: Part) {
        let hwnd = self.hwnd;
        let Some(d) = self.dialog.as_mut() else {
            return;
        };
        match part {
            Part::Cancel | Part::Close => return self.close_add_emoji(),
            Part::Field => {
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            Part::EmojiForm(CHOOSE) => {
                if let Some(f) = d.add_emoji.as_deref_mut()
                    && f.picking.is_none()
                    && !f.preparing
                {
                    f.picking = Some(crate::uploads::pick_picture(hwnd));
                }
            }
            Part::EmojiForm(k) if k >= SPACE => {
                let id = creatable()
                    .get((k - SPACE) as usize)
                    .map(|space| space.id.clone());
                if let (Some(f), Some(id)) = (d.add_emoji.as_deref_mut(), id) {
                    f.space = Some(id);
                }
            }
            Part::Primary => {
                let name = custom::normalized_name(&d.draft());
                let space = d.emoji_space();
                let Some(f) = d.add_emoji.as_deref_mut() else {
                    return;
                };
                if f.preparing || d.busy {
                    return;
                }
                let checked = match (&f.picture, space) {
                    (None, _) => Err(custom::CHOOSE_FIRST),
                    _ if !custom::valid_name(&name) => Err(custom::NAME_RULE),
                    (_, None) => Err(custom::NO_SPACE),
                    (Some(picture), Some(space)) => Ok((picture.clone(), space)),
                };
                match checked {
                    Err(message) => d.error = Some(message.into()),
                    Ok((picture, space)) => {
                        let uploaded = f
                            .uploaded
                            .as_ref()
                            .filter(|(kept, kept_space, _)| {
                                Arc::ptr_eq(kept, &picture) && *kept_space == space
                            })
                            .map(|(_, _, asset)| asset.clone());
                        d.busy = true;
                        d.error = None;
                        if let Some(live) = &self.live {
                            live.emoji(Operation::Add {
                                space,
                                picture,
                                uploaded,
                                name,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        self.dialog_changed();
    }

    /// The file dialog answered: the picture is prepared off this thread.
    pub(crate) fn poll_add_emoji(&mut self) {
        let Some(d) = self.dialog.as_mut() else {
            return;
        };
        let Some(f) = d.add_emoji.as_deref_mut() else {
            return;
        };
        let paths = match f.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(paths)) => paths,
            Some(Err(TryRecvError::Disconnected)) => Vec::new(),
            _ => return,
        };
        f.picking = None;
        if let (Some(path), Some(live)) = (paths.into_iter().next(), &self.live) {
            f.request = REQUEST.fetch_add(1, Ordering::Relaxed) + 1;
            f.preparing = true;
            d.error = None;
            live.emoji(Operation::Prepare {
                request: f.request,
                path,
                animate: false,
            });
        }
        self.dialog_changed();
    }

    /// Clicks and UIA Invoke on Manage space's Emoji section.
    pub(crate) fn space_emoji_activate(&mut self, k: u16) {
        if k == ADD {
            let space = self
                .dialog
                .as_ref()
                .and_then(|d| Some(d.inviting.as_ref()?.space.clone()));
            return self.open_add_emoji(space);
        }
        let operation = self.dialog.as_mut().and_then(|d| d.space_emoji_activate(k));
        if let (Some(operation), Some(live)) = (operation, &self.live) {
            live.emoji(operation);
        }
        self.events |= EV_FOCUS;
        self.dialog_changed();
    }

    /// Manage space opened: its emoji load.
    pub(crate) fn load_space_emoji(&mut self) {
        let (Some(live), Some(ip)) = (
            &self.live,
            self.dialog.as_mut().and_then(|d| d.inviting.as_deref_mut()),
        ) else {
            return;
        };
        ip.emoji.me = live.account_id.clone();
        live.emoji(Operation::Space(ip.space.clone()));
    }

    /// The custom emoji worker answered.
    pub fn emoji_outcome(&mut self, outcome: Outcome) {
        match outcome {
            // The catalog is already stored (`live`); failure leaves the last one.
            Outcome::Catalog(_) => {
                if let Some(p) = self.picker.as_mut().filter(|p| p.custom) {
                    p.refresh();
                    self.picker_changed(false);
                }
            }
            Outcome::Search { query, ids } => {
                let normalized = query.trim().to_lowercase();
                if let Some(p) = self.picker.as_mut().filter(|p| p.custom)
                    && p.query() == normalized
                {
                    p.semantic_query = normalized;
                    p.semantic_ids = ids;
                    p.refresh();
                    self.picker_changed(false);
                }
            }
            Outcome::Space { space, result } => {
                if let Some(ip) = self.dialog.as_mut().and_then(|d| managed(d, &space)) {
                    match result {
                        Ok(list) => {
                            ip.emoji.list = Some(list);
                            ip.emoji.error = None;
                        }
                        Err(error) => ip.emoji.error = Some(error),
                    }
                }
            }
            Outcome::Prepared { request, result } => {
                let Some(d) = self.dialog.as_mut() else {
                    return;
                };
                let empty = d.draft().trim().is_empty();
                let Some(f) = d
                    .add_emoji
                    .as_deref_mut()
                    .filter(|f| f.preparing && f.request == request)
                else {
                    return;
                };
                f.preparing = false;
                match result {
                    Ok(picked) => {
                        let image = picked
                            .preview
                            .and_then(|frames| frames.into_iter().next())
                            .map(|(image, _)| image);
                        let key = format!("custom-emoji-preview-{request}");
                        if let Some(image) = image {
                            avatars::local(key.clone(), image);
                        }
                        if let Some(old) = f.preview.replace(key) {
                            avatars::forget_local(&old);
                        }
                        f.picture = Some(picked.picture);
                        d.error = None;
                        if empty {
                            d.field = crate::custom_links::number(&picked.name);
                            d.field.focused = true;
                            d.field.caret_on = true;
                        }
                    }
                    Err(error) => d.error = Some(error),
                }
            }
            Outcome::Added {
                space,
                uploaded,
                result,
            } => {
                let mut saved = false;
                if let Some(d) = self
                    .dialog
                    .as_mut()
                    .filter(|d| d.kind == Kind::AddEmoji && d.busy)
                {
                    d.busy = false;
                    if let Some(f) = d.add_emoji.as_deref_mut() {
                        f.uploaded = uploaded
                            .and_then(|asset| Some((f.picture.clone()?, space.clone(), asset)));
                    }
                    match &result {
                        Ok(_) => saved = true,
                        Err(error) => d.error = Some(error.clone()),
                    }
                }
                if saved {
                    self.close_add_emoji();
                }
                if result.is_ok() {
                    if let Some(p) = self.picker.as_mut().filter(|p| p.custom) {
                        p.refresh();
                        self.picker_changed(false);
                    }
                    if let Some(live) = &self.live {
                        live.emoji(Operation::Catalog);
                        live.emoji(Operation::Space(space));
                    }
                }
            }
            Outcome::Changed { space, result } => {
                if let Some(ip) = self.dialog.as_mut().and_then(|d| managed(d, &space)) {
                    ip.emoji.pending = false;
                    match result {
                        Ok(()) => {
                            ip.emoji.renaming = None;
                            ip.emoji.removing = None;
                            if ip.focus == Some(crate::custom_links::EMOJI) {
                                ip.focus = None;
                            }
                        }
                        Err(error) => ip.emoji.error = Some(error),
                    }
                }
                if let Some(live) = &self.live {
                    live.emoji(Operation::Space(space));
                    live.emoji(Operation::Catalog);
                }
            }
        }
        self.dialog_changed();
    }
}
