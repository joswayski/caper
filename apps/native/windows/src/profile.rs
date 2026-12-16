//! A person's profile card, as on the egui desktop: their avatar (an
//! uploaded picture opens the viewer), name and @username, then icon
//! buttons for Open conversation, More profile actions (Invite to space,
//! Block or Unblock) and Close. Below them: your own card says "You";
//! another person's lists your spaces to invite them to while choosing,
//! the latest status or error, and under a divider a composer that sends
//! them a DM ("Message @username"). Clicking a message author's avatar or
//! name, a quoted author, a mention pill (in the history or the thread) or
//! a member row opens it beside the click. A click outside, Escape or Close
//! closes it, except while it sends; each person's draft is kept until it
//! is sent or you sign out.
use crate::avatars::{self, Avatar};
use crate::composer::{Composer, LINE};
use crate::gfx::{fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::{Rect, height, layout, width};
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_SCREEN, list};
use caper_client::mentions::Profile;
use caper_client::model as core;
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

mod compose;
pub mod editor;
pub use compose::TIMER_PROFILE_RECORDING;

/// egui's card: 320 DIPs wide with 16 DIPs of padding inside its border.
pub const CARD_W: f32 = 320.0;
const PAD: f32 = 17.0;
const AVATAR: f32 = 48.0;
const ICON: f32 = 28.0;
const GAP: f32 = 12.0;
const SPACE_H: f32 = 36.0;
const NOTE_H: f32 = 18.0;
const FIELD_PAD_X: f32 = 12.0;
const FIELD_PAD_Y: f32 = 10.0;
const SEND: f32 = 32.0;
const FIELD_LINES: f32 = 5.0;
const MENU_W: f32 = 176.0;
const HEADER_MENU_W: f32 = 220.0;
const MENU_ITEM: f32 = 32.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PPart {
    /// The avatar, while it is an uploaded picture: opens the viewer.
    Picture,
    Close,
    Open,
    More,
    /// The More menu's items.
    Invite,
    Block,
    /// Your space `k` to invite them to, while choosing.
    Space(usize),
    Field,
    Send,
    Edit,
    Attach,
    Emoji,
    Gif,
    Mic,
    Stop,
    DiscardRecording,
    RecordingStatus,
    File(usize),
    Remove(usize),
    Spoiler(usize),
    RetryFile(usize),
    DiscardSend,
    PreviousFiles,
    NextFiles,
}

impl PPart {
    pub fn index(self) -> usize {
        match self {
            Self::Picture => 0,
            Self::Close => 1,
            Self::Open => 2,
            Self::More => 3,
            Self::Invite => 4,
            Self::Block => 5,
            Self::Field => 6,
            Self::Send => 7,
            Self::Edit => 100_000,
            Self::Attach => 100_001,
            Self::Emoji => 100_002,
            Self::Mic => 100_003,
            Self::Stop => 100_004,
            Self::DiscardRecording => 100_005,
            Self::RecordingStatus => 100_006,
            Self::DiscardSend => 100_007,
            Self::PreviousFiles => 100_008,
            Self::NextFiles => 100_009,
            Self::Gif => 100_010,
            Self::File(k) => 110_000 + k,
            Self::Remove(k) => 120_000 + k,
            Self::Spoiler(k) => 130_000 + k,
            Self::RetryFile(k) => 140_000 + k,
            Self::Space(k) => 8 + k,
        }
    }
}

pub struct ProfileCard {
    pub id: String,
    /// The pill's entry (or one made for an author or member) and the
    /// author it came from, which `mentions::profile` resolves.
    entry: core::Mention,
    author: Option<core::Author>,
    /// Where it was opened, in client DIPs.
    anchor: (f32, f32),
    pub hover: Option<PPart>,
    /// The More menu is open.
    pub more: bool,
    /// Opened as a dropdown under the DM header name (profile actions only).
    pub menu_only: bool,
    pub field: Composer,
    pub key_focus: Option<PPart>,
    dragging: bool,
    file_dialog: Option<std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>>,
    recording: Option<compose::Recording>,
    file_start: usize,
    /// Send's fade-in as it appears (`profile_has_content`).
    pub send: crate::motion::Appear,
}

/// What the card shows now, from the account's loaded state.
pub struct View {
    pub profile: Profile,
    pub blocked: bool,
    pub can_message: bool,
    pub can_block: bool,
    pub can_invite: bool,
    pub can_more: bool,
    pub busy: bool,
    pub editable: bool,
    pub choosing: bool,
    pub spaces: Vec<(core::Space, String, bool)>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub picture: bool,
}

impl View {
    pub fn username(&self) -> Option<&str> {
        self.profile.username.as_deref()
    }

    /// What its part is called (for UI Automation).
    pub fn part_name(&self, part: PPart) -> String {
        match part {
            PPart::Picture => "Open profile picture".into(),
            PPart::Close => "Close profile".into(),
            PPart::Open => "Open conversation".into(),
            PPart::More => "More profile actions".into(),
            PPart::Invite => "Invite to space".into(),
            PPart::Block if self.blocked => "Unblock".into(),
            PPart::Block => "Block".into(),
            PPart::Space(k) => self.spaces.get(k).map_or_else(String::new, |s| s.1.clone()),
            PPart::Field => format!("Message @{}", self.username().unwrap_or_default()),
            PPart::Send => "Send".into(),
            PPart::Edit => "Edit profile".into(),
            PPart::Attach => "Attach files".into(),
            PPart::Emoji => "Insert emoji".into(),
            PPart::Gif => "Send a GIF".into(),
            PPart::Mic => "Record voice message".into(),
            PPart::Stop => "Finish voice message".into(),
            PPart::DiscardRecording => "Discard recording".into(),
            PPart::RecordingStatus => "Recording voice message".into(),
            PPart::File(_) => "Attachment".into(),
            PPart::Remove(_) => "Remove attachment".into(),
            PPart::Spoiler(_) => "Toggle attachment spoiler".into(),
            PPart::RetryFile(_) => "Retry upload".into(),
            PPart::DiscardSend => "Discard failed send".into(),
            PPart::PreviousFiles => "Previous attachments".into(),
            PPart::NextFiles => "Next attachments".into(),
        }
    }
}

/// Where the card and its parts sit, in client DIPs.
pub struct Geometry {
    pub card: Rect,
    pub parts: Vec<(PPart, Rect)>,
    pub menu: Option<Rect>,
    /// The "You" line, status and error tops, and the divider's y.
    you: Option<f32>,
    status: Option<f32>,
    error: Option<(f32, f32)>,
    divider: Option<f32>,
}

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

/// Whether a composer with `text`, staged files (voice messages included)
/// or a failed send to retry has anything to send (whitespace alone is
/// nothing).
fn has_content(text: &[u16], files: bool, retry: bool) -> bool {
    files || retry || !String::from_utf16_lossy(text).trim().is_empty()
}

fn field_h(field: &Composer) -> f32 {
    field.text_h.clamp(LINE, LINE * FIELD_LINES) + 2.0 * FIELD_PAD_Y
}

impl App {
    /// What the open card shows.
    pub fn profile_view(&self) -> Option<View> {
        let card = self.profile.as_ref()?;
        let live = self.live.as_ref()?;
        let profile = live.profile_of(&card.entry, card.author.as_ref())?;
        let state = live.card.as_ref().filter(|c| c.person == card.id);
        let blocked = live.blocked_person(&card.id);
        let protected = live.protected(&card.id);
        let known = card.entry.id.is_some();
        let owned = if profile.me {
            Vec::new()
        } else {
            live.invitable_spaces(&card.id)
        };
        let in_direct = live.open_direct_peer().is_some_and(|p| p.id == card.id);
        let can_reach = !profile.me && !blocked && profile.username.is_some() && known;
        let can_message = can_reach && !in_direct && !card.menu_only;
        let can_invite = can_reach && !owned.is_empty();
        let can_block = !profile.me && known && live.me.is_some() && (blocked || !protected);
        let can_more = can_invite || can_block;
        let sending = state.is_some_and(|s| s.sending);
        let inviting = state.and_then(|s| s.inviting.clone());
        let busy = sending || inviting.is_some() || live.block_busy();
        let draft = live.profile_drafts.get(&card.id);
        let editable = !busy && draft.is_none_or(|d| d.retry.is_none()) && card.recording.is_none();
        let spaces = owned
            .into_iter()
            .map(|s| {
                let invited = state.and_then(|c| c.invited.get(&s.id).copied());
                let label = if inviting.as_ref().is_some_and(|(_, id)| id == &s.id) {
                    "Sending\u{2026}".to_owned()
                } else if let Some(already) = invited {
                    format!("{} \u{b7} {already}", s.name)
                } else {
                    s.name.clone()
                };
                (s, label, invited.is_some())
            })
            .collect();
        Some(View {
            picture: profile.picture().is_some(),
            blocked,
            can_message,
            can_block,
            can_invite,
            can_more,
            busy,
            editable,
            choosing: can_invite && state.is_some_and(|s| s.choosing_space),
            spaces,
            status: state.and_then(|s| s.status.clone()),
            error: draft
                .and_then(|d| d.error.clone())
                .or_else(|| state.and_then(|s| s.error.clone())),
            profile,
        })
    }

    fn profile_enabled(&self, v: &View, part: PPart) -> bool {
        if self.profile_recording_active()
            && !matches!(
                part,
                PPart::Close | PPart::Stop | PPart::DiscardRecording | PPart::RecordingStatus
            )
        {
            return false;
        }
        let sending = self
            .live
            .as_ref()
            .and_then(|l| l.card.as_ref())
            .is_some_and(|c| c.sending);
        match part {
            PPart::Picture => !sending,
            PPart::Edit => v.profile.me && !v.busy,
            PPart::Close | PPart::More | PPart::Block | PPart::Invite => !v.busy,
            PPart::Open => {
                !v.busy
                    && self.profile.as_ref().is_some_and(|c| c.recording.is_none())
                    && self.live.as_ref().is_some_and(|l| l.me.is_some())
            }
            PPart::Space(k) => !v.busy && v.spaces.get(k).is_some_and(|s| !s.2),
            PPart::Field | PPart::Emoji => v.editable && v.can_message,
            PPart::Attach => v.editable && self.profile_can_attach(),
            PPart::Gif => v.editable && v.can_message && self.profile_gif_shown(),
            PPart::Mic => v.editable && self.profile_can_record(),
            PPart::Stop => self
                .profile
                .as_ref()
                .and_then(|c| c.recording.as_ref())
                .is_some_and(|r| r.started.is_some() && !r.finishing),
            PPart::DiscardRecording => self.profile.as_ref().is_some_and(|c| c.recording.is_some()),
            PPart::RecordingStatus => false,
            PPart::Remove(_) | PPart::Spoiler(_) | PPart::RetryFile(_) => v.editable,
            PPart::File(k) => {
                !v.busy
                    && self
                        .profile_draft()
                        .and_then(|d| d.files.get(k))
                        .is_some_and(|f| f.voice.is_some() || f.uploaded_id().is_some())
            }
            PPart::PreviousFiles => self.profile.as_ref().is_some_and(|c| c.file_start > 0),
            PPart::NextFiles => self
                .profile
                .as_ref()
                .zip(self.profile_draft())
                .is_some_and(|(c, d)| c.file_start + compose::VISIBLE_FILES < d.files.len()),
            PPart::DiscardSend => {
                !v.busy && self.profile_draft().is_some_and(|d| d.retry.is_some())
            }
            PPart::Send => {
                !v.busy
                    && self.profile.as_ref().is_some_and(|c| c.recording.is_none())
                    && self.profile_has_content()
            }
        }
    }

    /// Whether the composer holds anything to send (text, files, a voice
    /// message or a failed send to retry): Send shows only then.
    fn profile_has_content(&self) -> bool {
        self.profile.as_ref().is_some_and(|c| {
            let draft = self.profile_draft();
            has_content(
                &c.field.text,
                draft.is_some_and(|d| !d.files.is_empty()),
                draft.is_some_and(|d| d.retry.is_some()),
            )
        })
    }

    pub fn profile_part_enabled(&self, part: PPart) -> bool {
        self.profile_view()
            .is_some_and(|v| self.profile_enabled(&v, part))
    }

    /// Lays the card out beside where it opened, inside the window.
    pub fn profile_geometry(&self, v: &View) -> Option<Geometry> {
        let card = self.profile.as_ref()?;
        let g = &self.g;
        if card.menu_only {
            let menu_w = HEADER_MENU_W;
            let inner = menu_w - 16.0;
            let note_h = |text: &str, format| -> f32 {
                layout(g, text, format, inner).map_or(NOTE_H, |l| height(&l))
            };
            let mut parts = Vec::new();
            let mut y = 6.0;
            if v.can_invite {
                parts.push((PPart::Invite, (4.0, y, menu_w - 8.0, MENU_ITEM)));
                y += MENU_ITEM;
                if v.choosing {
                    y += 4.0;
                    for k in 0..v.spaces.len() {
                        parts.push((PPart::Space(k), (8.0, y, menu_w - 16.0, SPACE_H)));
                        y += SPACE_H + 6.0;
                    }
                }
            }
            if v.can_block {
                parts.push((PPart::Block, (4.0, y, menu_w - 8.0, MENU_ITEM)));
                y += MENU_ITEM;
            }
            let mut status_y = None;
            if let Some(s) = &v.status {
                y += 4.0;
                status_y = Some(y);
                y += note_h(s, &g.formats.direct_note) + 4.0;
            }
            let mut error_y = None;
            if let Some(e) = &v.error {
                y += 4.0;
                let h = note_h(e, &g.formats.error);
                error_y = Some((y, h));
                y += h + 4.0;
            }
            let h = (y + 6.0).max(MENU_ITEM + 12.0);
            let (ax, ay) = card.anchor;
            let x = ax.min(self.w - menu_w - 8.0).max(8.0);
            let top = ay.min(self.h - h - 8.0).max(8.0);
            for (_, r) in &mut parts {
                r.0 += x;
                r.1 += top;
            }
            if let Some(sy) = &mut status_y {
                *sy += top;
            }
            if let Some((ey, _)) = &mut error_y {
                *ey += top;
            }
            return Some(Geometry {
                card: (x, top, menu_w, h),
                parts,
                menu: None,
                you: None,
                status: status_y,
                error: error_y,
                divider: None,
            });
        }
        let inner = CARD_W - 2.0 * PAD;
        let note_h = |text: &str, format| -> f32 {
            layout(g, text, format, inner).map_or(NOTE_H, |l| height(&l))
        };
        let mut parts = Vec::new();
        let mut y = PAD;
        if v.picture {
            parts.push((PPart::Picture, (PAD, y, AVATAR, AVATAR)));
        }
        let icon_y = y + (AVATAR - ICON) / 2.0;
        let mut right = CARD_W - PAD;
        let mut icon = |part: PPart, parts: &mut Vec<(PPart, Rect)>| {
            right -= ICON;
            parts.push((part, (right, icon_y, ICON, ICON)));
            right -= 2.0;
        };
        icon(PPart::Close, &mut parts);
        if v.can_message {
            icon(PPart::Open, &mut parts);
        }
        if v.can_more {
            icon(PPart::More, &mut parts);
        }
        y += AVATAR + GAP;
        let mut geo = Geometry {
            card: (0.0, 0.0, CARD_W, 0.0),
            parts,
            menu: None,
            you: None,
            status: None,
            error: None,
            divider: None,
        };
        if v.profile.me {
            const EDIT_H: f32 = 30.0;
            let edit_w = layout(g, "Edit profile", &g.formats.button, inner)
                .map_or(96.0, |l| width(&l).ceil() + 24.0)
                .min(inner);
            geo.you = Some(y + (EDIT_H - NOTE_H) / 2.0);
            geo.parts
                .push((PPart::Edit, (PAD + inner - edit_w, y, edit_w, EDIT_H)));
            y += EDIT_H + GAP;
        } else {
            if v.choosing {
                for k in 0..v.spaces.len() {
                    geo.parts.push((PPart::Space(k), (PAD, y, inner, SPACE_H)));
                    y += SPACE_H + 6.0;
                }
                y += GAP - 6.0;
            }
            if let Some(s) = &v.status {
                geo.status = Some(y);
                y += note_h(s, &g.formats.direct_note) + GAP;
            }
            if let Some(e) = &v.error {
                let h = note_h(e, &g.formats.error);
                geo.error = Some((y, h));
                y += h + GAP;
            }
            if v.can_message {
                geo.divider = Some(y);
                y += GAP;
                self.profile_compose_parts(&mut geo.parts, &mut y, inner);
                let fh = field_h(&card.field);
                geo.parts.push((PPart::Field, (PAD, y, inner, fh)));
                y += fh + 6.0;
                // GIF only while KLIPY answered, as in the channel composer.
                let gif = self.profile_gif_shown().then_some(PPart::Gif);
                for (k, part) in [
                    Some(PPart::Attach),
                    Some(PPart::Emoji),
                    gif,
                    Some(PPart::Mic),
                ]
                .into_iter()
                .flatten()
                .enumerate()
                {
                    geo.parts
                        .push((part, (PAD + k as f32 * 36.0, y, SEND, SEND)));
                }
                // Send only while there is something to send; the tools
                // keep their places either way.
                if self.profile_has_content() {
                    geo.parts
                        .push((PPart::Send, (PAD + inner - SEND, y, SEND, SEND)));
                }
                y += SEND + GAP;
            }
        }
        let h = y - GAP + PAD;
        let (ax, ay) = card.anchor;
        let x = (ax + 12.0).min(self.w - CARD_W - 8.0).max(8.0);
        let top = (ay - 12.0).min(self.h - h - 8.0).max(8.0);
        geo.card = (x, top, CARD_W, h);
        for (_, r) in &mut geo.parts {
            r.0 += x;
            r.1 += top;
        }
        for y in [&mut geo.you, &mut geo.status, &mut geo.divider]
            .into_iter()
            .flatten()
        {
            *y += top;
        }
        if let Some((y, _)) = &mut geo.error {
            *y += top;
        }
        if card.more
            && let Some(&(_, (mx, my, mw, mh))) = geo.parts.iter().find(|(p, _)| *p == PPart::More)
        {
            let items = usize::from(v.can_invite) + usize::from(v.can_block);
            let menu = (
                (mx + mw - MENU_W).max(4.0),
                my + mh + 4.0,
                MENU_W,
                8.0 + MENU_ITEM * items as f32,
            );
            let mut iy = menu.1 + 4.0;
            if v.can_invite {
                geo.parts
                    .push((PPart::Invite, (menu.0 + 4.0, iy, MENU_W - 8.0, MENU_ITEM)));
                iy += MENU_ITEM;
            }
            if v.can_block {
                geo.parts
                    .push((PPart::Block, (menu.0 + 4.0, iy, MENU_W - 8.0, MENU_ITEM)));
            }
            geo.menu = Some(menu);
        }
        Some(geo)
    }

    /// The parts shown now, in reading order, with their rectangles.
    pub fn profile_parts(&self) -> Vec<(PPart, Rect)> {
        self.profile_view()
            .and_then(|v| self.profile_geometry(&v))
            .map_or_else(Vec::new, |g| g.parts)
    }

    pub fn profile_rect(&self) -> Option<Rect> {
        let v = self.profile_view()?;
        Some(self.profile_geometry(&v)?.card)
    }

    /// Whether the open card or its More menu is at (`x`, `y`).
    pub fn on_profile_card(&self, x: f32, y: f32) -> bool {
        self.profile_view()
            .and_then(|v| self.profile_geometry(&v))
            .is_some_and(|geo| {
                contains(geo.card, x, y) || geo.menu.is_some_and(|m| contains(m, x, y))
            })
    }

    /// The part under (`x`, `y`): the More menu first, then the card.
    fn profile_hit(&self, x: f32, y: f32) -> Option<PPart> {
        let parts = self.profile_parts();
        let menu = |p: &&(PPart, Rect)| matches!(p.0, PPart::Invite | PPart::Block);
        parts
            .iter()
            .filter(menu)
            .chain(parts.iter().filter(|p| !menu(p)))
            .find(|(_, r)| contains(*r, x, y))
            .map(|(p, _)| *p)
    }

    /// The composer box, in client DIPs, while the card shows it.
    pub fn profile_field_rect(&self) -> Option<Rect> {
        self.profile_parts()
            .into_iter()
            .find(|(p, _)| *p == PPart::Field)
            .map(|(_, r)| r)
    }

    /// The composer's text origin in client DIPs, as drawn.
    pub fn profile_text_origin(&self) -> (f32, f32) {
        let r = self
            .profile_parts()
            .into_iter()
            .find(|(p, _)| *p == PPart::Field)
            .map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| r);
        let scroll = self.profile.as_ref().map_or(0.0, |c| c.field.scroll());
        (r.0 + FIELD_PAD_X, r.1 + FIELD_PAD_Y - scroll)
    }

    /// Opens `id`'s card beside (`x`, `y`), replacing any other (not while
    /// one sends).
    pub fn open_profile(
        &mut self,
        id: String,
        entry: core::Mention,
        author: Option<core::Author>,
        x: f32,
        y: f32,
    ) {
        if self
            .live
            .as_ref()
            .and_then(|l| l.card.as_ref())
            .is_some_and(|c| c.sending)
        {
            return;
        }
        self.close_profile();
        self.close_menu();
        self.hide_card();
        let mut field = Composer {
            caret_on: true,
            ..Default::default()
        };
        if let Some(draft) = self.profile_drafts.remove(&id) {
            field.set_text(draft);
        }
        self.profile = Some(ProfileCard {
            id: id.clone(),
            entry,
            author,
            anchor: (x, y),
            hover: None,
            more: false,
            menu_only: false,
            field,
            key_focus: None,
            dragging: false,
            file_dialog: None,
            recording: None,
            file_start: 0,
            send: Default::default(),
        });
        let Some(v) = self.profile_view() else {
            self.profile = None;
            return;
        };
        if let Some(live) = &mut self.live {
            live.card = Some(crate::live::CardState {
                person: id,
                ..Default::default()
            });
        }
        // As in egui, the composer takes focus so you can just type.
        self.set_composer_focus(false);
        self.set_thread_focus(false);
        if v.can_message {
            self.set_profile_focus(true);
        }
        self.profile_changed();
    }

    /// Closes the card (not while it sends), keeping its draft.
    pub fn close_profile(&mut self) {
        if self
            .live
            .as_ref()
            .and_then(|l| l.card.as_ref())
            .is_some_and(|c| c.sending)
        {
            return;
        }
        if let Some(card) = self.profile.take() {
            self.close_menu();
            if self.profile_emoji_open() {
                self.close_picker();
            }
            if self.profile_gifs_open() {
                self.close_gifs(false);
            }
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_PROFILE_RECORDING);
            }
            if !card.field.text.is_empty() {
                self.profile_drafts.insert(card.id, card.field.text);
            }
            if let Some(live) = &mut self.live {
                live.card = None;
            }
            if card.field.focused {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), crate::TIMER_CARET);
                }
            }
            self.profile_changed();
            self.events |= EV_FOCUS;
        }
    }

    /// Close or Escape: the card goes and the keys return to the composer.
    fn dismiss_profile(&mut self) {
        self.close_profile();
        if self.profile.is_none() {
            self.set_composer_focus(true);
        }
    }

    /// The card's message was sent (or its DM opened): it closed.
    pub fn profile_finished(&mut self, person: Option<(String, bool)>) {
        if let Some((person, clear)) = person {
            if clear {
                self.profile_drafts.remove(&person);
            } else if let Some(c) = self.profile.as_ref().filter(|c| c.id == person) {
                self.profile_drafts
                    .insert(person.clone(), c.field.text.clone());
            }
            if self.profile.as_ref().is_some_and(|c| c.id == person) {
                if self.profile.as_ref().is_some_and(|c| c.field.focused) {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), crate::TIMER_CARET);
                    }
                }
                self.profile = None;
                self.events |= EV_FOCUS;
                // The send opened the DM; keep typing there.
                self.set_composer_focus(true);
            }
        }
        self.profile_changed();
    }

    pub fn set_profile_focus(&mut self, focused: bool) {
        let focused = focused && self.profile_part_enabled(PPart::Field);
        let Some(card) = &mut self.profile else {
            return;
        };
        if focused {
            card.key_focus = Some(PPart::Field);
        }
        if card.field.focused == focused {
            return;
        }
        card.field.focused = focused;
        card.field.caret_on = true;
        if !focused {
            card.field.end();
        }
        unsafe {
            if focused {
                SetTimer(
                    Some(self.hwnd),
                    crate::TIMER_CARET,
                    GetCaretBlinkTime(),
                    None,
                );
            } else {
                let _ = KillTimer(Some(self.hwnd), crate::TIMER_CARET);
            }
        }
        self.events |= EV_FOCUS;
        self.profile_changed();
    }

    pub fn focus_profile_part(&mut self, part: PPart) {
        if !self.profile_part_enabled(part) {
            return;
        }
        self.set_profile_focus(part == PPart::Field);
        if let Some(c) = &mut self.profile {
            c.key_focus = Some(part);
        }
        self.events |= EV_FOCUS;
        self.profile_changed();
    }

    /// After the card's text, state or what it shows changed.
    pub fn profile_changed(&mut self) {
        let g = &self.g;
        if let Some(card) = &mut self.profile {
            let width = CARD_W - 2.0 * PAD - 2.0 * FIELD_PAD_X;
            let _ = card
                .field
                .relayout_with(g, &g.formats.composer, 15.0, width);
        }
        let content = self.profile_has_content();
        if let Some(card) = &mut self.profile {
            card.send
                .set(content, crate::files::motion(), std::time::Instant::now());
            // Send hides once there is nothing to send: keyboard focus on it
            // goes back to the field rather than to a control that is gone.
            if !content && card.key_focus == Some(PPart::Send) {
                card.key_focus = None;
                self.set_profile_focus(true);
            }
        }
        self.dirty.profile = true;
        self.dirty.header = true;
        self.events |= EV_SCREEN;
        self.need = true;
        self.arm_arrivals();
    }

    /// Whether the open 1:1 DM peer has header dropdown actions (Invite to space / Block / Unblock).
    pub fn dm_header_has_menu(&self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(peer) = live.open_direct_peer() else {
            return false;
        };
        let blocked = live.blocked_person(&peer.id);
        let protected = live.protected(&peer.id);
        let can_invite = !blocked && !live.invitable_spaces(&peer.id).is_empty();
        let can_block = live.me.is_some() && (blocked || !protected);
        can_invite || can_block
    }

    /// Whether the DM header dropdown menu is currently open.
    pub fn dm_header_menu_open(&self) -> bool {
        self.profile.as_ref().is_some_and(|c| c.menu_only)
    }

    /// Whether the open 1:1 DM peer can be invited to at least one space.
    pub fn dm_header_can_invite(&self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(peer) = live.open_direct_peer() else {
            return false;
        };
        !live.blocked_person(&peer.id) && !live.invitable_spaces(&peer.id).is_empty()
    }

    /// Whether the open 1:1 DM peer can be blocked or unblocked (and whether they are blocked).
    pub fn dm_header_block_state(&self) -> Option<bool> {
        let live = self.live.as_ref()?;
        let peer = live.open_direct_peer()?;
        let blocked = live.blocked_person(&peer.id);
        let protected = live.protected(&peer.id);
        (live.me.is_some() && (blocked || !protected)).then_some(blocked)
    }

    /// Opens or toggles the DM header dropdown menu for the open 1:1 DM peer.
    pub fn toggle_dm_header_menu(&mut self, x: f32, y: f32, choosing_space: bool) {
        if self.dm_header_menu_open() && !choosing_space {
            self.close_profile();
            return;
        }
        let Some(peer) = self
            .live
            .as_ref()
            .and_then(|l| l.open_direct_peer())
            .cloned()
        else {
            return;
        };
        let entry = core::Mention {
            kind: "user".into(),
            id: Some(peer.id.clone()),
            username: Some(peer.username.clone()),
            color: None,
        };
        self.open_profile(peer.id, entry, None, x, y);
        if let Some(card) = &mut self.profile {
            card.menu_only = true;
        }
        if choosing_space && let Some(c) = self.live.as_mut().and_then(|l| l.card.as_mut()) {
            c.choosing_space = true;
        }
        self.set_profile_focus(false);
        self.profile_changed();
    }

    /// Blocks (with confirmation) or unblocks the open 1:1 DM peer directly.
    pub fn block_or_unblock_open_dm_peer(&mut self) {
        let Some(peer) = self
            .live
            .as_ref()
            .and_then(|l| l.open_direct_peer())
            .cloned()
        else {
            return;
        };
        let blocked = self
            .live
            .as_ref()
            .is_some_and(|l| l.blocked_person(&peer.id));
        let account = core::BlockedAccount {
            id: peer.id.clone(),
            username: peer.username.clone(),
            display_name: peer.display_name.clone(),
            avatar_id: peer.avatar_id,
            avatar_asset: peer.avatar_asset.clone(),
            avatar_url: peer.avatar_url.clone(),
        };
        if blocked {
            if let Some(live) = &mut self.live {
                live.unblock_account(account);
            }
            if let Err(e) = self.drain_live() {
                eprintln!("unblocking failed: {e:?}");
            }
        } else {
            self.open_dialog(crate::overlay::Dialog::block(account, None));
        }
    }

    /// The person a point in the history names (an author's avatar or
    /// name, a quoted author, a mention pill): their id, the entry
    /// `mentions::profile` resolves, and the author it came from.
    pub fn person_at(
        &self,
        x: f32,
        y: f32,
    ) -> Option<(String, core::Mention, Option<core::Author>)> {
        if !self.in_history(x, y) || self.live.is_none() {
            return None;
        }
        let ay = self.scroll_top + (y - self.history_y()) as f64;
        let i = self.rows.row_at(ay)?;
        let grouped = self.c.messages.get(i)?.grouped;
        let who = self.rows.who_at(
            i,
            grouped,
            x - self.list_x(),
            (ay - self.rows.top[i]) as f32,
        )?;
        self.person_of(&self.c.messages[i].id, self.rows.row(i)?, who)
    }

    /// The uploaded profile picture under the pointer, as the image menu
    /// takes it: a message author's avatar, or a member row's.
    pub fn picture_at(&self, x: f32, y: f32) -> Option<core::Attachment> {
        let (avatar, name) = if self.in_history(x, y) {
            let ay = self.scroll_top + (y - self.history_y()) as f64;
            let i = self.rows.row_at(ay)?;
            let m = self.c.messages.get(i)?;
            let (rx, ry) = (x - self.list_x(), (ay - self.rows.top[i]) as f32);
            if !self.rows.on_avatar(i, m.grouped, rx, ry) {
                return None;
            }
            let author = self.live.as_ref()?.message(&m.id)?.author;
            let avatar = Avatar::new(author.avatar_id, &author.avatar_asset, &author.avatar_url);
            (avatar, author.name)
        } else {
            let i = self.hover_member?;
            // The row's avatar spans 16–46 DIPs from the list's left edge.
            if !(16.0..46.0).contains(&(x - self.members_x())) {
                return None;
            }
            let m = self.c.members.get(i)?;
            (m.avatar.clone(), m.name.clone())
        };
        let (asset, url) = avatar.picture?;
        let source = caper_client::pictures::Source {
            asset: &asset,
            url: url.as_deref(),
        };
        caper_client::attachments::profile_picture(source, &name)
    }

    /// Resolves what `Rows::who_at` found on message `id`'s row.
    pub fn person_of(
        &self,
        id: &str,
        row: &list::Row,
        who: list::Who,
    ) -> Option<(String, core::Mention, Option<core::Author>)> {
        let m = self.live.as_ref()?.message(id)?;
        let author = |a: core::Author| {
            let entry = core::Mention {
                kind: "user".into(),
                id: Some(a.id.clone()),
                username: None,
                color: None,
            };
            (a.id.clone(), entry, Some(a))
        };
        match who {
            list::Who::Author => Some(author(m.author)),
            list::Who::Quote => m.reply_to.map(|r| author(r.author)),
            // The newcomer on a join line, from their announcement.
            list::Who::Join(_) => {
                let i = *self.ids.rows.get(id)?;
                let join = self.c.messages.get(i)?.join.as_ref()?;
                let joined = self.live.as_ref()?.message(&join.id)?;
                Some(author(joined.author))
            }
            list::Who::Mention(s, e) => {
                let text = String::from_utf16_lossy(row.plain16.get(s..e)?);
                let (_, entry) = caper_client::mentions::highlights(&text, &m.content.mentions)
                    .into_iter()
                    .next()?;
                // Only people have cards (not @everyone or channels).
                (entry.kind == "user")
                    .then(|| entry.id.clone())
                    .flatten()
                    .map(|id| (id, entry.clone(), None))
            }
        }
    }

    /// Opens member row `i`'s card.
    pub fn open_member_profile(&mut self, i: usize, x: f32, y: f32) {
        let Some(id) = self.ids.members.get(i).cloned() else {
            return;
        };
        let entry = core::Mention {
            kind: "user".into(),
            id: Some(id.clone()),
            username: None,
            color: None,
        };
        self.open_profile(id, entry, None, x, y);
    }

    fn profile_send(&mut self, open_only: bool) {
        if !self.profile_part_enabled(if open_only { PPart::Open } else { PPart::Send }) {
            return;
        }
        let (Some(card), Some(v)) = (self.profile.as_ref(), self.profile_view()) else {
            return;
        };
        let (Some(username), true) = (v.profile.username.clone(), v.can_message) else {
            return;
        };
        let (id, text) = (card.id.clone(), String::from_utf16_lossy(&card.field.text));
        if let Some(live) = &mut self.live {
            live.profile_send(&id, username, text, open_only);
        }
        self.set_profile_focus(false);
        self.profile_changed();
        if let Err(e) = self.drain_live() {
            eprintln!("profile send failed: {e:?}");
        }
    }

    pub fn profile_activate(&mut self, part: PPart) {
        let (Some(v), Some(card)) = (self.profile_view(), self.profile.as_ref()) else {
            return;
        };
        if !self.profile_enabled(&v, part) {
            return;
        }
        let id = card.id.clone();
        if !matches!(part, PPart::More | PPart::Field)
            && let Some(card) = &mut self.profile
        {
            card.more = false;
        }
        match part {
            PPart::Close => self.dismiss_profile(),
            PPart::Edit => self.open_profile_editor(),
            PPart::Picture => {
                let title = v.profile.title();
                if let Some(a) = v
                    .profile
                    .picture()
                    .and_then(|s| caper_client::attachments::profile_picture(s, &title))
                {
                    self.open_viewer(vec![a], 0);
                }
            }
            PPart::Open => self.profile_send(true),
            PPart::Send => self.profile_send(false),
            PPart::Field => self.set_profile_focus(true),
            PPart::Attach
            | PPart::Emoji
            | PPart::Gif
            | PPart::Mic
            | PPart::Stop
            | PPart::DiscardRecording
            | PPart::RecordingStatus
            | PPart::File(_)
            | PPart::Remove(_)
            | PPart::Spoiler(_)
            | PPart::RetryFile(_)
            | PPart::DiscardSend
            | PPart::PreviousFiles
            | PPart::NextFiles => self.profile_compose_activate(part),
            PPart::More => {
                if let Some(card) = &mut self.profile {
                    card.more = !card.more;
                }
                self.profile_changed();
            }
            PPart::Invite => {
                if let Some(c) = self.live.as_mut().and_then(|l| l.card.as_mut()) {
                    c.choosing_space = !c.choosing_space;
                }
                self.profile_changed();
            }
            PPart::Space(k) => {
                let (Some((space, _, _)), Some(username)) =
                    (v.spaces.get(k).cloned(), v.profile.username.clone())
                else {
                    return;
                };
                if let Some(live) = &mut self.live {
                    live.profile_invite(space, username, id);
                }
                self.profile_changed();
            }
            PPart::Block => {
                let account = core::BlockedAccount {
                    id: id.clone(),
                    username: v.profile.username.clone().unwrap_or_default(),
                    display_name: v.profile.title(),
                    avatar_id: v.profile.avatar_id,
                    avatar_asset: v.profile.avatar_asset.clone(),
                    avatar_url: v.profile.avatar_url.clone(),
                };
                if v.blocked {
                    if let Some(live) = &mut self.live {
                        if let Some(c) = live.card.as_mut() {
                            c.error = None;
                        }
                        live.unblock_account(account);
                    }
                    self.profile_changed();
                    if let Err(e) = self.drain_live() {
                        eprintln!("unblocking failed: {e:?}");
                    }
                } else {
                    // Blocking asks first, as everywhere else.
                    self.close_profile();
                    self.open_dialog(crate::overlay::Dialog::block(account, None));
                }
            }
        }
    }

    /// The card's input while it is open. None leaves it to the window.
    pub fn profile_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        // A right-click's context menu (sent on release) over the card is
        // the card's: its picture menu opened on the press, and the history
        // row beneath must not replace it.
        if msg == WM_CONTEXTMENU
            && let Some(v) = self.profile_view()
            && self
                .profile_geometry(&v)
                .is_some_and(|geo| contains(geo.card, x, y))
        {
            return Some(Some(LRESULT(0)));
        }
        if self.profile_emoji_open() || self.menu.is_some() {
            return None;
        }
        let done = Some(Some(LRESULT(0)));
        let v = self.profile_view()?;
        let geo = self.profile_geometry(&v)?;
        let on_card = contains(geo.card, x, y) || geo.menu.is_some_and(|m| contains(m, x, y));
        let hit = self.profile_hit(x, y);
        let hwnd = self.hwnd;
        let (ox, oy) = self.profile_text_origin();
        match msg {
            WM_MOUSEMOVE => {
                // The card keeps moves over it: what it covers unlights here.
                if on_card {
                    self.track_pointer(x, y);
                } else {
                    self.pointer = Some((x, y));
                }
                let card = self.profile.as_mut()?;
                if card.dragging {
                    let p = card.field.hit(x - ox, y - oy);
                    card.field.move_to(p, true);
                    self.profile_changed();
                    return done;
                }
                let hover = hit.filter(|p| *p != PPart::Field);
                if card.hover != hover {
                    card.hover = hover;
                    if hover == Some(PPart::Gif) {
                        self.warm_gifs();
                    }
                    self.profile_changed();
                }
                on_card.then_some(Some(LRESULT(0)))
            }
            WM_LBUTTONDOWN => {
                let more = self.profile.as_ref()?.more;
                match hit {
                    Some(PPart::Field) if self.profile_enabled(&v, PPart::Field) => {
                        self.set_profile_focus(true);
                        let card = self.profile.as_mut()?;
                        let p = card.field.hit(x - ox, y - oy);
                        card.field.move_to(p, shift);
                        card.dragging = true;
                        card.more = false;
                        unsafe {
                            SetCapture(hwnd);
                        }
                        self.profile_changed();
                    }
                    Some(part) => {
                        self.focus_profile_part(part);
                        self.profile_activate(part);
                    }
                    // A click off the open More menu only closes it.
                    None if more => {
                        self.profile.as_mut()?.more = false;
                        self.profile_changed();
                    }
                    None if on_card => {}
                    None => {
                        let toggle = self.dm_header_menu_open() && self.on_dm_title(x, y);
                        // A click outside closes it and carries on (it may
                        // open another person's card), except clicking its own
                        // DM header trigger toggles it closed.
                        if !v.busy {
                            self.close_profile();
                        }
                        return if v.busy || toggle { done } else { None };
                    }
                }
                done
            }
            WM_LBUTTONUP if self.profile.as_ref()?.dragging => {
                self.profile.as_mut()?.dragging = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                done
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click on a part (or outside to close) arrives as one.
            WM_LBUTTONDBLCLK if hit != Some(PPart::Field) => {
                self.profile_input(WM_LBUTTONDOWN, wp, x, y, ctrl, shift)
            }
            WM_LBUTTONDBLCLK if on_card => done,
            WM_RBUTTONDOWN if hit == Some(PPart::Picture) => {
                self.profile_picture_menu(x, y);
                done
            }
            WM_RBUTTONDOWN if !on_card && !v.busy => {
                self.close_profile();
                None
            }
            WM_MOUSEWHEEL if on_card => done,
            WM_MOUSEWHEEL if !v.busy => {
                self.close_profile();
                None
            }
            WM_SETCURSOR if on_card => {
                let cursor = match hit {
                    Some(PPart::Field) => IDC_IBEAM,
                    Some(p) if self.profile_enabled(&v, p) => IDC_HAND,
                    _ => IDC_ARROW,
                };
                unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                if (vk == VK_APPS || (vk == VK_F10 && shift))
                    && self.profile.as_ref()?.key_focus == Some(PPart::Picture)
                {
                    if let Some((_, (x, y, _, h))) = self
                        .profile_parts()
                        .into_iter()
                        .find(|(p, _)| *p == PPart::Picture)
                    {
                        self.profile_picture_menu(x, y + h);
                    }
                    return done;
                }
                if vk == VK_TAB {
                    let parts: Vec<_> = self
                        .profile_parts()
                        .into_iter()
                        .map(|(p, _)| p)
                        .filter(|p| self.profile_part_enabled(*p))
                        .collect();
                    if !parts.is_empty() {
                        let current = self
                            .profile
                            .as_ref()?
                            .key_focus
                            .and_then(|p| parts.iter().position(|q| *q == p));
                        let next = match (current, shift) {
                            (Some(k), true) => (k + parts.len() - 1) % parts.len(),
                            (Some(k), false) => (k + 1) % parts.len(),
                            (None, true) => parts.len() - 1,
                            (None, false) => 0,
                        };
                        self.focus_profile_part(parts[next]);
                    }
                    return done;
                }
                let card = self.profile.as_mut()?;
                let focused = card.field.focused;
                if card.field.composing || !card.field.comp.is_empty() {
                    return Some(None);
                }
                match vk {
                    VK_ESCAPE if card.more => {
                        card.more = false;
                        self.profile_changed();
                    }
                    VK_ESCAPE if card.recording.is_some() => {
                        self.profile_compose_activate(PPart::DiscardRecording)
                    }
                    VK_ESCAPE => self.dismiss_profile(),
                    VK_RETURN if card.recording.is_some() => {
                        self.profile_compose_activate(PPart::Stop)
                    }
                    VK_RETURN if focused && shift && v.editable => {
                        card.field.insert(&['\n' as u16]);
                        self.profile_changed();
                    }
                    VK_RETURN if focused => self.profile_send(false),
                    VK_RETURN | VK_SPACE if !focused && card.key_focus.is_some() => {
                        let part = card.key_focus.unwrap();
                        self.profile_activate(part);
                        // Remove (and others) can take their own button away;
                        // the keyboard goes back to the field, not to nothing.
                        let gone = !self
                            .profile_parts()
                            .iter()
                            .any(|(p, _)| *p == part && self.profile_part_enabled(*p));
                        if gone
                            && self
                                .profile
                                .as_ref()
                                .is_some_and(|c| c.key_focus == Some(part))
                        {
                            self.set_profile_focus(true);
                        }
                    }
                    _ if focused && ctrl && vk == VIRTUAL_KEY('C' as u16) => {
                        let copied = card.field.copied();
                        if !copied.is_empty() {
                            crate::set_clipboard(hwnd, &copied);
                        }
                    }
                    _ if focused
                        && v.editable
                        && ctrl
                        && vk == VIRTUAL_KEY('V' as u16)
                        && self.paste_profile_files() => {}
                    _ if focused
                        && v.editable
                        && self
                            .profile
                            .as_mut()?
                            .field
                            .edit_key(hwnd, vk, ctrl, shift, true) =>
                    {
                        self.profile_changed();
                    }
                    // Keys for the window (Ctrl+, and the like) pass on
                    // while the composer doesn't have them.
                    _ if !focused => return None,
                    _ => {}
                }
                done
            }
            WM_CHAR => {
                let card = self.profile.as_mut()?;
                if !card.field.focused {
                    return None;
                }
                let c = wp.0 as u16;
                if !ctrl && c >= 0x20 && c != 0x7f && v.editable {
                    card.field.insert(&[c]);
                    self.profile_changed();
                }
                done
            }
            _ => None,
        }
    }

    fn profile_picture_menu(&mut self, x: f32, y: f32) {
        let Some(v) = self.profile_view() else { return };
        if let Some(image) = v
            .profile
            .picture()
            .and_then(|s| caper_client::attachments::profile_picture(s, &v.profile.title()))
        {
            self.set_profile_focus(false);
            self.open_image_menu(image, x, y);
        }
    }

    /// Redraws the card's surface when it changed.
    pub fn draw_profile(&mut self, modal_open_before: bool) -> Result<()> {
        if !std::mem::take(&mut self.dirty.profile) {
            return Ok(());
        }
        let (Some(v), Some(card)) = (self.profile_view(), self.profile.as_ref()) else {
            return self.profile_p.hide();
        };
        let Some(geo) = self.profile_geometry(&v) else {
            return self.profile_p.hide();
        };
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let title = v.profile.title();
        let avatar = Avatar::new(
            v.profile.avatar_id,
            &v.profile.avatar_asset,
            &v.profile.avatar_url,
        );
        let face = crate::live::person(&card.id, &title, avatar);
        let enabled: Vec<(PPart, Rect, bool)> = geo
            .parts
            .iter()
            .map(|(p, r)| (*p, *r, self.profile_enabled(&v, *p)))
            .collect();
        let (w, h) = (self.w, self.h);
        let g = &self.g;
        let settle = modal_open_before && self.profile_p.surface.is_none();
        self.profile_p.ensure(g, px(w), px(h))?;
        if settle {
            self.profile_p.offset_settled(0.0, 0.0)?;
        } else {
            self.profile_p.offset(0.0, 0.0)?;
        }
        self.profile_p.draw(s, |dc| unsafe {
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            let (cx, cy, cw, ch) = geo.card;
            let body = rect(cx + 0.5, cy + 0.5, cx + cw - 0.5, cy + ch - 0.5);
            fill_round(dc, body, RADIUS_POPOVER, &g.brushes.surface);
            stroke_round(dc, body, RADIUS_POPOVER, &g.brushes.border);
            if card.menu_only {
                let inner = cw - 16.0;
                for &(part, (x, y, pw, ph), on) in &enabled {
                    let hover = (card.hover == Some(part) || card.key_focus == Some(part)) && on;
                    match part {
                        PPart::Invite | PPart::Block => {
                            if hover || (part == PPart::Invite && v.choosing) {
                                fill_round(
                                    dc,
                                    rect(x, y, x + pw, y + ph),
                                    RADIUS_ITEM,
                                    &g.brushes.border,
                                );
                            }
                            let color = if part == PPart::Block && !v.blocked {
                                crate::theme::error()
                            } else {
                                crate::theme::text()
                            };
                            let alpha = if on { 1.0 } else { 0.5 };
                            let cy_mid = y + ph / 2.0;
                            icons::draw(
                                dc,
                                if part == PPart::Invite {
                                    Icon::UserPlus
                                } else {
                                    Icon::Ban
                                },
                                rect(x + 8.0, cy_mid - 8.0, x + 24.0, cy_mid + 8.0),
                                color,
                                alpha,
                            );
                            let l = layout(g, &v.part_name(part), &g.formats.menu_item, pw - 40.0)?;
                            let brush = g.solid(color)?;
                            brush.SetOpacity(alpha);
                            crate::text::draw(dc, &l, x + 32.0, cy_mid - height(&l) / 2.0, &brush);
                        }
                        PPart::Space(k) => {
                            let label = v.spaces.get(k).map_or("", |s| s.1.as_str());
                            let r = rect(x, y, x + pw, y + ph);
                            let tint = if on {
                                crate::theme::text()
                            } else {
                                crate::theme::text_muted()
                            };
                            let alpha = if on { 1.0 } else { 0.5 };
                            fill_round(
                                dc,
                                r,
                                RADIUS,
                                if hover {
                                    &g.brushes.border
                                } else {
                                    &g.brushes.raised
                                },
                            );
                            stroke_round(dc, r, RADIUS, &g.brushes.border);
                            let l = layout(g, label, &g.formats.button, pw - 24.0)?;
                            let brush = g.solid(tint)?;
                            brush.SetOpacity(alpha);
                            crate::text::draw(
                                dc,
                                &l,
                                x + 12.0,
                                y + (ph - height(&l)) / 2.0,
                                &brush,
                            );
                        }
                        _ => {}
                    }
                }
                if let (Some(y), Some(s)) = (geo.status, &v.status) {
                    let l = layout(g, s, &g.formats.direct_note, inner)?;
                    crate::text::draw(dc, &l, cx + 8.0, y, &g.brushes.muted);
                }
                if let (Some((y, _)), Some(e)) = (geo.error, &v.error) {
                    let l = layout(g, e, &g.formats.error, inner)?;
                    crate::text::draw(dc, &l, cx + 8.0, y, &g.solid(crate::theme::error())?);
                }
                return Ok(());
            }
            let r = AVATAR / 2.0;
            avatars::circle(
                g,
                dc,
                &face.avatar,
                (cx + PAD + r, cy + PAD + r, r),
                face.color,
                &face.initials,
            )?;
            // The name over the @username, beside the avatar and before
            // the icon buttons, trimmed with an ellipsis so long names never
            // collide with the action icons.
            let icons_count = 1 + usize::from(v.can_message) + usize::from(v.can_more);
            let icons_w = icons_count as f32 * ICON + icons_count.saturating_sub(1) as f32 * 2.0;
            let tx = cx + PAD + AVATAR + 12.0;
            let tw = (cx + cw - PAD - icons_w - 8.0 - tx).max(1.0);
            let trim = windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING {
                granularity:
                    windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let name = layout(g, &title, &g.formats.name, tw)?;
            name.SetWordWrapping(
                windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP,
            )?;
            name.SetTrimming(
                &trim,
                &g.dwrite.CreateEllipsisTrimmingSign(&g.formats.name)?,
            )?;
            let handle = if v.profile.display_name.is_some()
                && let Some(u) = v.username()
            {
                let l = layout(g, &format!("@{u}"), &g.formats.direct_note, tw)?;
                l.SetWordWrapping(
                    windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP,
                )?;
                l.SetTrimming(
                    &trim,
                    &g.dwrite
                        .CreateEllipsisTrimmingSign(&g.formats.direct_note)?,
                )?;
                Some(l)
            } else {
                None
            };
            let text_h = height(&name) + handle.as_ref().map_or(0.0, |l| 2.0 + height(l));
            let ty = cy + PAD + (AVATAR - text_h) / 2.0;
            crate::text::draw(dc, &name, tx, ty, &g.brushes.text);
            if let Some(l) = handle {
                crate::text::draw(dc, &l, tx, ty + height(&name) + 2.0, &g.brushes.muted);
            }
            let inner = CARD_W - 2.0 * PAD;
            if let Some(y) = geo.you {
                let l = layout(g, "You", &g.formats.direct_note, inner)?;
                crate::text::draw(dc, &l, cx + PAD, y, &g.brushes.muted);
            }
            if let (Some(y), Some(s)) = (geo.status, &v.status) {
                let l = layout(g, s, &g.formats.direct_note, inner)?;
                crate::text::draw(dc, &l, cx + PAD, y, &g.brushes.muted);
            }
            if let (Some((y, _)), Some(e)) = (geo.error, &v.error) {
                let l = layout(g, e, &g.formats.error, inner)?;
                crate::text::draw(dc, &l, cx + PAD, y, &g.solid(crate::theme::error())?);
            }
            if let Some(y) = geo.divider {
                dc.FillRectangle(
                    &rect(cx + 1.0, y, cx + cw - 1.0, y + 1.0),
                    &g.brushes.border,
                );
            }
            for &(part, (x, y, pw, ph), on) in &enabled {
                let hover = (card.hover == Some(part) || card.key_focus == Some(part)) && on;
                let r = rect(x, y, x + pw, y + ph);
                let tint = if on {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                };
                let alpha = if on { 1.0 } else { 0.5 };
                match part {
                    PPart::Picture | PPart::Invite | PPart::Block => {}
                    PPart::Close | PPart::Open | PPart::More => {
                        if hover || (part == PPart::More && card.more) {
                            fill_round(dc, r, RADIUS, &g.brushes.hover);
                        }
                        let i = match part {
                            PPart::Close => Icon::Close,
                            PPart::Open => Icon::MessageCircle,
                            _ => Icon::More,
                        };
                        icons::draw(
                            dc,
                            i,
                            rect(x + 6.0, y + 6.0, x + pw - 6.0, y + ph - 6.0),
                            if hover {
                                crate::theme::text()
                            } else {
                                crate::theme::text_muted()
                            },
                            alpha,
                        );
                    }
                    PPart::Space(_) | PPart::Edit => {
                        let label = if let PPart::Space(k) = part {
                            v.spaces.get(k).map_or("", |s| s.1.as_str())
                        } else {
                            "Edit profile"
                        };
                        fill_round(
                            dc,
                            r,
                            RADIUS,
                            if hover {
                                &g.brushes.border
                            } else {
                                &g.brushes.raised
                            },
                        );
                        stroke_round(dc, r, RADIUS, &g.brushes.border);
                        let l = layout(g, label, &g.formats.button, pw - 24.0)?;
                        let brush = g.solid(tint)?;
                        brush.SetOpacity(alpha);
                        crate::text::draw(dc, &l, x + 12.0, y + (ph - height(&l)) / 2.0, &brush);
                    }
                    PPart::Field => {
                        fill_round(dc, r, RADIUS_COMPOSER, &g.brushes.composer);
                        stroke_round(
                            dc,
                            r,
                            RADIUS_COMPOSER,
                            if card.field.focused {
                                &g.brushes.terracotta
                            } else {
                                &g.brushes.border
                            },
                        );
                        let hint = format!("Message @{}", v.username().unwrap_or_default());
                        let hint = layout(g, &hint, &g.formats.composer, pw - 2.0 * FIELD_PAD_X)?;
                        let (ox, oy) = (x + FIELD_PAD_X, y + FIELD_PAD_Y);
                        dc.PushAxisAlignedClip(
                            &rect(x + 1.0, y + 1.0, x + pw - 1.0, y + ph - 1.0),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                        card.field.draw_text(
                            g,
                            dc,
                            ox,
                            oy - card.field.scroll(),
                            Some((&hint, &g.brushes.hint)),
                        );
                        dc.PopAxisAlignedClip();
                    }
                    PPart::Send => {
                        // As web: a chalk wash and ring rather than a solid
                        // fill, fading in as it appears.
                        let shown = card.send.opacity();
                        if on {
                            let wash = shown * if hover { 0.15 } else { 0.09 };
                            fill_round(
                                dc,
                                r,
                                RADIUS_PILL,
                                &dc.CreateSolidColorBrush(
                                    &crate::gfx::color(crate::theme::text(), wash),
                                    None,
                                )?,
                            );
                            stroke_round(
                                dc,
                                r,
                                RADIUS_PILL,
                                &dc.CreateSolidColorBrush(
                                    &crate::gfx::color(crate::theme::text(), 0.24 * shown),
                                    None,
                                )?,
                            );
                        }
                        let retry = self.profile_draft().is_some_and(|d| d.retry.is_some());
                        // The paper plane's weight sits up and right of its
                        // box: nudge it to look centred.
                        let (dx, dy) = if retry { (0.0, 0.0) } else { (-1.0, 1.0) };
                        icons::draw(
                            dc,
                            if retry { Icon::Retry } else { Icon::Send },
                            rect(
                                x + 8.0 + dx,
                                y + 8.0 + dy,
                                x + pw - 8.0 + dx,
                                y + ph - 8.0 + dy,
                            ),
                            if on {
                                crate::theme::text()
                            } else {
                                crate::theme::text_muted()
                            },
                            shown * if on { 1.0 } else { 0.6 },
                        );
                    }
                    _ => self.draw_profile_compose(g, dc, part, (x, y, pw, ph), on, hover)?,
                }
            }
            // The More menu over everything.
            if let Some((mx, my, mw, mh)) = geo.menu {
                let m = rect(mx, my, mx + mw, my + mh);
                fill_round(dc, m, RADIUS_POPOVER, &g.brushes.surface);
                stroke_round(dc, m, RADIUS_POPOVER, &g.brushes.border);
                for &(part, (x, y, pw, ph), on) in &enabled {
                    if !matches!(part, PPart::Invite | PPart::Block) {
                        continue;
                    }
                    if card.hover == Some(part) && on {
                        fill_round(
                            dc,
                            rect(x, y, x + pw, y + ph),
                            RADIUS_ITEM,
                            &g.brushes.border,
                        );
                    }
                    // Block in red, as the message menu's Delete.
                    let color = if part == PPart::Block && !v.blocked {
                        crate::theme::error()
                    } else {
                        crate::theme::text()
                    };
                    let alpha = if on { 1.0 } else { 0.5 };
                    let cy = y + ph / 2.0;
                    icons::draw(
                        dc,
                        if part == PPart::Invite {
                            Icon::UserPlus
                        } else {
                            Icon::Ban
                        },
                        rect(x + 8.0, cy - 8.0, x + 24.0, cy + 8.0),
                        color,
                        alpha,
                    );
                    let l = layout(g, &v.part_name(part), &g.formats.menu_item, pw - 40.0)?;
                    let brush = g.solid(color)?;
                    brush.SetOpacity(alpha);
                    crate::text::draw(dc, &l, x + 32.0, cy - height(&l) / 2.0, &brush);
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_shows_only_with_text_files_or_a_retry() {
        let text = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        assert!(!has_content(&text(""), false, false));
        assert!(!has_content(&text(" \n\t"), false, false));
        assert!(has_content(&text(" hi "), false, false));
        assert!(has_content(&text(""), true, false));
        assert!(has_content(&text(""), false, true));
    }
}
