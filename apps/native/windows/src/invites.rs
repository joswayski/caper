//! Invitations and invite links, as in the egui client and web: the rail's
//! tiles for spaces you're invited to and its "Join with invite link"
//! button under them, the sidebar's "Invitations" to the open space's
//! private channels, and their dialogs. An invitation opens "You're
//! invited!" (or "Private channel invitation") with Decline and Accept
//! invitation; Join with invite link takes a pasted link, shows its space,
//! who invited you and what joining opens, then joins or opens it.
use crate::composer::Composer;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::Invitation;
use crate::overlay::{Dialog, Kind, Rect};
use crate::theme::*;
use crate::{App, EV_SCREEN, text};
use caper_client::invites::{self, InvitePreview};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextLayout,
};
use windows::core::Result;

/// The sidebar section's gap above, label and rows (the DM section's).
const GAP: f32 = 14.0;
const LABEL_H: f32 = 28.0;
const ROW_H: f32 = 28.0;
const PITCH: f32 = 30.0;

/// A previewed link's inviter avatar, the gap beside it, and the gap above
/// the membership line.
const AVATAR: f32 = 28.0;
const AVATAR_GAP: f32 = 10.0;
const MEMBERS_GAP: f32 = 10.0;

/// A membership control: an invited space's rail tile, the rail's
/// Create space and Join with invite link, the Channels heading's
/// Create channel (owners), or an open space's private channel
/// invitation in the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    Space(usize),
    Create,
    Join,
    NewChannel,
    Channel(usize),
    /// The Channels heading's Create category, and category `k`'s heading
    /// (`categories`), its Create channel in it and Edit category.
    NewCategory,
    Category(usize),
    CategoryChannel(usize),
    CategoryEdit(usize),
}

impl Spot {
    /// A stable number per spot, for UI Automation's runtime ids.
    pub fn index(self) -> usize {
        match self {
            Self::Join => 0,
            Self::Create => 1,
            Self::NewChannel => 2,
            Self::NewCategory => 3,
            Self::Space(k) => 10 + 2 * k,
            Self::Channel(k) => 11 + 2 * k,
            Self::Category(k) => 1_000_000 + 3 * k,
            Self::CategoryChannel(k) => 1_000_001 + 3 * k,
            Self::CategoryEdit(k) => 1_000_002 + 3 * k,
        }
    }

    /// Whether the spot is in the sidebar (else the rail).
    pub fn in_sidebar(self) -> bool {
        !matches!(self, Self::Space(_) | Self::Create | Self::Join)
    }

    /// The category whose heading the spot is on.
    pub fn category(self) -> Option<usize> {
        match self {
            Self::Category(k) | Self::CategoryChannel(k) | Self::CategoryEdit(k) => Some(k),
            _ => None,
        }
    }
}

impl Dialog {
    pub fn join_invite() -> Self {
        let field = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        Self::new(Kind::JoinInvite, None, field)
    }

    pub fn invitation(invitation: Invitation) -> Self {
        let mut d = Self::new(Kind::Invitation, None, Composer::default());
        d.invitation = Some(Box::new(invitation));
        d
    }

    /// A previewed link is titled with its space, as web's invite page is.
    pub(crate) fn invite_title(&self) -> String {
        match (self.kind, self.invitation.as_deref(), &self.invite) {
            (Kind::Invitation, Some(Invitation::Channel(_)), _) => {
                "Private channel invitation".into()
            }
            (Kind::Invitation, ..) => "You\u{2019}re invited!".into(),
            (_, _, Some(p)) => p.space.name.clone(),
            _ => "Join with invite link".into(),
        }
    }

    pub(crate) fn invite_note(&self) -> String {
        match self.invitation.as_deref() {
            Some(Invitation::Space(s)) => s.inviter.as_ref().map_or_else(String::new, |i| {
                format!("{} (@{}) invited you.", i.display_name, i.username)
            }),
            Some(Invitation::Channel(c)) => format!(
                "{} (@{}) invited you to private channel #{}.",
                c.inviter.display_name, c.inviter.username, c.channel.name
            ),
            None if self.invite.is_none() => "Paste it below to join!".into(),
            None => String::new(),
        }
    }

    /// The invitation dialog's heading, or Create a channel's privacy note.
    pub fn hint_text(&self) -> String {
        if self.kind == Kind::CreateChannel {
            return self.privacy_note();
        }
        match self.invitation.as_deref() {
            Some(Invitation::Space(s)) => format!("Join {}?", s.name),
            Some(Invitation::Channel(c)) => format!("Join #{}?", c.channel.name),
            None => String::new(),
        }
    }

    pub(crate) fn invite_primary(&self) -> &'static str {
        if self.kind == Kind::Invitation {
            return if self.busy && !self.declining {
                "Accepting\u{2026}"
            } else {
                "Accept invitation"
            };
        }
        match (self.invite.as_ref().map(|p| p.already_member), self.busy) {
            (None, true) => "Checking\u{2026}",
            (None, false) => "Continue",
            (Some(true), true) => "Opening\u{2026}",
            (Some(true), false) => "Open space",
            (Some(false), true) => "Joining\u{2026}",
            (Some(false), false) => "Join space",
        }
    }

    pub fn cancel_label(&self) -> &'static str {
        match (self.kind, self.busy && self.declining) {
            (Kind::Invitation, true) => "Declining\u{2026}",
            (Kind::Invitation, false) => "Decline",
            (Kind::Update, _) => "Later",
            (Kind::Official, _) => self.official_cancel(),
            _ => "Cancel",
        }
    }

    /// The preview's accessible name: its space, then its lines.
    pub fn preview_label(&self) -> String {
        self.invite.as_ref().map_or_else(String::new, |p| {
            format!(
                "{}{}, {} {}",
                p.space.name,
                if p.space.official { ", official" } else { "" },
                invites::invited_line(p).0,
                invites::members_line(p)
            )
        })
    }

    /// The inviter's sentence, muted with its name and channel emphasised,
    /// and the membership line under it, as on web's invite page.
    fn preview_layouts(
        &self,
        g: &Gfx,
        w: f32,
    ) -> Result<Option<(IDWriteTextLayout, IDWriteTextLayout)>> {
        let Some(p) = &self.invite else {
            return Ok(None);
        };
        let (line, strong) = invites::invited_line(p);
        let by = g.layout(
            &gfx::wide(&line),
            &g.formats.card,
            (w - AVATAR - AVATAR_GAP).max(1.0),
        )?;
        let utf16 = |byte: usize| line[..byte].encode_utf16().count() as u32;
        for r in strong {
            let range = DWRITE_TEXT_RANGE {
                startPosition: utf16(r.start),
                length: utf16(r.end) - utf16(r.start),
            };
            unsafe {
                by.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
                by.SetDrawingEffect(&g.brushes.text, range)?;
            }
        }
        let members = invites::members_line(p);
        let members = g.layout(&gfx::wide(&members), &g.formats.dialog_note, w.max(1.0))?;
        Ok(Some((by, members)))
    }

    /// The inviter row: as tall as its avatar or its wrapped sentence.
    fn by_height(by: &IDWriteTextLayout) -> f32 {
        gfx::metrics(by).height.max(AVATAR)
    }

    /// The official Caper space's pill above the preview, and its gap.
    fn pill_room(&self) -> f32 {
        if self.invite.as_ref().is_some_and(|p| p.space.official) {
            crate::official::PILL_H + MEMBERS_GAP
        } else {
            0.0
        }
    }

    pub(crate) fn preview_height(&self, g: &Gfx, w: f32) -> Result<f32> {
        Ok(match self.preview_layouts(g, w)? {
            Some((by, members)) => {
                self.pill_room()
                    + Self::by_height(&by)
                    + MEMBERS_GAP
                    + gfx::metrics(&members).height
            }
            None => 0.0,
        })
    }

    /// The inviter's avatar and sentence, then the membership line.
    pub(crate) fn draw_preview(&self, g: &Gfx, dc: &ID2D1DeviceContext, r: Rect) -> Result<()> {
        let (x, y, _, _) = r;
        let (Some(p), Some((by, members))) = (&self.invite, self.preview_layouts(g, r.2)?) else {
            return Ok(());
        };
        // The title is the space's name; the official one says so.
        if p.space.official {
            crate::official::draw_pill(g, dc, x, y)?;
        }
        let y = y + self.pill_room();
        let row = Self::by_height(&by);
        let inviter = &p.inviter;
        let face = crate::live::person(
            &inviter.username,
            &inviter.display_name,
            crate::avatars::Face::avatar(inviter),
        );
        let half = AVATAR / 2.0;
        crate::avatars::circle(
            g,
            dc,
            &face.avatar,
            (x + half, y + row / 2.0, half),
            face.color,
            &face.initials,
        )?;
        let text_h = gfx::metrics(&by).height;
        let tx = x + AVATAR + AVATAR_GAP;
        text::draw(dc, &by, tx, y + (row - text_h) / 2.0, &g.brushes.muted);
        text::draw(dc, &members, x, y + row + MEMBERS_GAP, &g.brushes.muted);
        Ok(())
    }
}

/// The rail's invitation tiles, Create space (dimmed at the account's
/// limits) and Join with invite link, after its `first` spaces
/// (rail-local DIPs; the rail sits at the window's left).
pub fn draw_rail(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    names: &[String],
    first: usize,
    hover: Option<Spot>,
    create: bool,
) -> Result<()> {
    for (k, name) in names.iter().enumerate() {
        let (x, y, w, h) = App::space_rect(first + k);
        let r = rect(x, y, x + w, y + h);
        let lit = hover == Some(Spot::Space(k));
        fill_round(dc, r, RAIL_TILE_RADIUS, &g.brushes.composer);
        // An invited space's tile is outlined in terracotta, as on web.
        stroke_round(
            dc,
            r,
            RAIL_TILE_RADIUS,
            if lit {
                &g.brushes.terracotta_bright
            } else {
                &g.brushes.terracotta
            },
        );
        let initial: String = name
            .trim()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default();
        let l = g.layout(&gfx::wide(&initial), &g.formats.rail, w)?;
        unsafe { l.SetMaxHeight(h)? };
        text::draw(dc, &l, r.left, r.top, &g.brushes.terracotta_bright);
    }
    let (x, y, w, h) = App::space_rect(first + names.len());
    let r = rect(x, y, x + w, y + h);
    let lit = create && hover == Some(Spot::Create);
    fill_round(
        dc,
        r,
        RAIL_TILE_RADIUS,
        if lit {
            &g.brushes.raised
        } else {
            &g.brushes.composer
        },
    );
    stroke_round(dc, r, RAIL_TILE_RADIUS, &g.brushes.border);
    let c = (r.left + w / 2.0, r.top + h / 2.0);
    icons::draw(
        dc,
        Icon::Plus,
        rect(c.0 - 9.0, c.1 - 9.0, c.0 + 9.0, c.1 + 9.0),
        if lit {
            crate::theme::text()
        } else {
            crate::theme::text_muted()
        },
        if create { 1.0 } else { 0.4 },
    );
    let (x, y, w, h) = App::space_rect(first + names.len() + 1);
    let r = rect(x, y, x + w, y + h);
    let lit = hover == Some(Spot::Join);
    fill_round(
        dc,
        r,
        RAIL_TILE_RADIUS,
        if lit {
            &g.brushes.raised
        } else {
            &g.brushes.composer
        },
    );
    stroke_round(dc, r, RAIL_TILE_RADIUS, &g.brushes.border);
    let c = (r.left + w / 2.0, r.top + h / 2.0);
    icons::draw(
        dc,
        Icon::Link,
        rect(c.0 - 9.0, c.1 - 9.0, c.0 + 9.0, c.1 + 9.0),
        if lit {
            crate::theme::text()
        } else {
            crate::theme::text_muted()
        },
        1.0,
    );
    Ok(())
}

/// The Channels heading's Create channel (sidebar-local DIPs), for an
/// owner: Some(enabled).
pub fn draw_channel_plus(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    plus: Option<bool>,
    hover: Option<Spot>,
    width: f32,
) {
    let Some(enabled) = plus else { return };
    let b = rect(
        width - 40.0,
        SECTION_TOP - 2.0,
        width - 12.0,
        SECTION_TOP + 26.0,
    );
    let lit = enabled && hover == Some(Spot::NewChannel);
    if lit {
        fill_round(dc, b, RADIUS, &g.brushes.hover);
    }
    icons::draw(
        dc,
        Icon::Plus,
        rect(b.left + 6.0, b.top + 6.0, b.right - 6.0, b.bottom - 6.0),
        if lit {
            crate::theme::text()
        } else {
            crate::theme::text_muted()
        },
        if enabled { 1.0 } else { 0.4 },
    );
}

/// The sidebar's "Invitations" (sidebar-local DIPs), its gap at `top`.
pub fn draw_sidebar(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    names: &[String],
    top: f32,
    hover: Option<Spot>,
    width: f32,
) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    let label = g.layout(&gfx::wide("Invitations"), &g.formats.section, 10_000.0)?;
    // On the channel rows' leading edges: heading and lock at 18, names at 40.
    text::draw(dc, &label, 18.0, top + GAP + 4.0, &g.brushes.muted);
    let invited = g.layout(&gfx::wide("Invited"), &g.formats.direct_note, 10_000.0)?;
    let iw = gfx::metrics(&invited).widthIncludingTrailingWhitespace;
    for (k, name) in names.iter().enumerate() {
        let y = top + GAP + LABEL_H + PITCH * k as f32;
        let r = rect(12.0, y, width - 12.0, y + ROW_H);
        if hover == Some(Spot::Channel(k)) {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        let cy = y + ROW_H / 2.0;
        icons::draw(
            dc,
            Icon::Lock,
            rect(18.0, cy - 7.0, 32.0, cy + 7.0),
            crate::theme::text_muted(),
            1.0,
        );
        let right = r.right - 8.0 - iw - 8.0;
        let l = g.layout(
            &gfx::wide(name),
            &g.formats.direct_name,
            (right - 40.0).max(1.0),
        )?;
        unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
        text::draw(
            dc,
            &l,
            40.0,
            cy - gfx::metrics(&l).height / 2.0,
            &g.brushes.text,
        );
        text::draw(
            dc,
            &invited,
            r.right - 8.0 - iw,
            cy - gfx::metrics(&invited).height / 2.0,
            &g.brushes.muted,
        );
    }
    Ok(())
}

impl App {
    /// The rail's invited spaces and the open space's private channels
    /// you're invited to (none without a live account).
    pub fn invite_names(&self) -> (Vec<String>, Vec<String>) {
        match self.live.as_ref().filter(|_| self.c.is_live()) {
            Some(l) => (
                l.invitations.iter().map(|s| s.name.clone()).collect(),
                l.channel_invitations()
                    .iter()
                    .map(|i| i.channel.name.clone())
                    .collect(),
            ),
            None => Default::default(),
        }
    }

    /// Every invitation control shown, in reading order.
    pub fn invite_spots(&self) -> Vec<Spot> {
        if !self.live.as_ref().is_some_and(|_| self.c.is_live()) {
            return Vec::new();
        }
        let (spaces, channels) = self.invite_names();
        let owner = self
            .live
            .as_ref()
            .is_some_and(|l| l.can(caper_client::permissions::MANAGE_CHANNELS));
        let headings = self.shown_categories().into_iter().flat_map(|k| {
            std::iter::once(Spot::Category(k)).chain(
                owner
                    .then_some([Spot::CategoryChannel(k), Spot::CategoryEdit(k)])
                    .into_iter()
                    .flatten(),
            )
        });
        (0..spaces.len())
            .map(Spot::Space)
            .chain([Spot::Create, Spot::Join])
            .chain(owner.then_some(Spot::NewChannel))
            .chain(owner.then_some(Spot::NewCategory))
            .chain(headings)
            .chain((0..channels.len()).map(Spot::Channel))
            .collect()
    }

    /// The sidebar section's top, under the channels.
    pub fn invites_top(&self) -> f32 {
        self.channel_layout().bottom
    }

    /// The sidebar section's height (none without channel invitations).
    pub fn invites_h(&self) -> f32 {
        match self.invite_names().1.len() {
            0 => 0.0,
            n => GAP + LABEL_H + PITCH * n as f32,
        }
    }

    /// A spot's rectangle in client DIPs.
    pub fn invite_rect(&self, spot: Spot) -> Rect {
        let spaces = self.c.spaces.len();
        match spot {
            Spot::Space(k) => Self::space_rect(spaces + k),
            Spot::Create => Self::space_rect(spaces + self.invite_names().0.len()),
            Spot::Join => Self::space_rect(spaces + self.invite_names().0.len() + 1),
            Spot::NewChannel => (
                RAIL_W + self.sidebar_w() - 40.0,
                SECTION_TOP - 2.0,
                28.0,
                28.0,
            ),
            Spot::Channel(k) => (
                RAIL_W + 12.0,
                self.invites_top() + GAP + LABEL_H + PITCH * k as f32,
                self.sidebar_w() - 24.0,
                ROW_H,
            ),
            Spot::NewCategory
            | Spot::Category(_)
            | Spot::CategoryChannel(_)
            | Spot::CategoryEdit(_) => self.category_rect(spot),
        }
    }

    /// Whether a spot can be used now (Create is off at a limit).
    pub fn invite_enabled(&self, spot: Spot) -> bool {
        match spot {
            Spot::Create | Spot::NewChannel => self
                .live
                .as_ref()
                .is_some_and(|l| l.can_create(spot == Spot::Create)),
            Spot::NewCategory
            | Spot::Category(_)
            | Spot::CategoryChannel(_)
            | Spot::CategoryEdit(_) => self.category_enabled(spot),
            _ => true,
        }
    }

    pub fn invite_at(&self, x: f32, y: f32) -> Option<Spot> {
        let sw = self.sidebar_w();
        let right = RAIL_W + sw;
        if x < 0.0 || x >= right || !self.live.as_ref().is_some_and(|_| self.c.is_live()) {
            return None;
        }
        let inside = |(l, t, w, h): Rect| x >= l && x < l + w && y >= t && y < t + h;
        let (spaces, channels) = self.invite_names();
        if x < RAIL_W {
            let base = self.c.spaces.len();
            for k in 0..spaces.len() {
                if inside(Self::space_rect(base + k)) {
                    return Some(Spot::Space(k));
                }
            }
            if inside(Self::space_rect(base + spaces.len())) {
                return Some(Spot::Create);
            }
            if inside(Self::space_rect(base + spaces.len() + 1)) {
                return Some(Spot::Join);
            }
            return None;
        }
        let owner = self
            .live
            .as_ref()
            .is_some_and(|l| l.can(caper_client::permissions::MANAGE_CHANNELS));
        if owner {
            if inside(self.invite_rect(Spot::NewChannel)) {
                return Some(Spot::NewChannel);
            }
            if inside(self.category_rect(Spot::NewCategory)) {
                return Some(Spot::NewCategory);
            }
        }
        let layout = self.channel_layout();
        let button = crate::categories::BUTTON;
        let owner_w = if owner { 2.0 * button + 8.0 } else { 0.0 };
        for &(k, heading_y) in &layout.headings {
            let top = heading_y + 4.0;
            if y < top || y >= top + button {
                continue;
            }
            if inside((RAIL_W + 12.0, top, (sw - 24.0 - owner_w).max(40.0), button)) {
                return Some(Spot::Category(k));
            }
            if owner {
                if inside((right - 40.0 - button - 4.0, top, button, button)) {
                    return Some(Spot::CategoryChannel(k));
                }
                if inside((right - 40.0, top, button, button)) {
                    return Some(Spot::CategoryEdit(k));
                }
            }
        }
        let ch_top = layout.bottom + GAP + LABEL_H;
        for k in 0..channels.len() {
            if inside((RAIL_W + 12.0, ch_top + PITCH * k as f32, sw - 24.0, ROW_H)) {
                return Some(Spot::Channel(k));
            }
        }
        None
    }

    /// A spot's accessible name, as web names its buttons.
    pub fn invite_name(&self, spot: Spot) -> String {
        let (spaces, channels) = self.invite_names();
        match spot {
            Spot::Space(k) => spaces
                .get(k)
                .map_or_else(String::new, |n| format!("Invitation to {n}")),
            Spot::Join => "Join with invite link".into(),
            // web's titles, with why it is unavailable at a limit.
            Spot::Create | Spot::NewChannel => self
                .live
                .as_ref()
                .map_or_else(String::new, |l| l.create_label(spot == Spot::Create)),
            Spot::Channel(k) => channels
                .get(k)
                .map_or_else(String::new, |n| format!("Invitation to #{n}, private")),
            Spot::NewCategory
            | Spot::Category(_)
            | Spot::CategoryChannel(_)
            | Spot::CategoryEdit(_) => self.category_name(spot),
        }
    }

    /// Clicks and UIA Invoke: an invitation's dialog, or Join with invite
    /// link.
    pub fn invite_activate(&mut self, spot: Spot) {
        let Some(live) = &self.live else { return };
        let invitation = match spot {
            Spot::Join => return self.open_dialog(Dialog::join_invite()),
            Spot::Create if live.can_create(true) => {
                return self.open_dialog(Dialog::create_space());
            }
            Spot::NewChannel => return self.open_create_channel(None),
            Spot::Create => return,
            Spot::NewCategory
            | Spot::Category(_)
            | Spot::CategoryChannel(_)
            | Spot::CategoryEdit(_) => return self.category_activate(spot),
            Spot::Space(k) => live.invitations.get(k).cloned().map(Invitation::Space),
            Spot::Channel(k) => live
                .channel_invitations()
                .get(k)
                .cloned()
                .map(Invitation::Channel),
        };
        if let Some(invitation) = invitation {
            self.open_dialog(Dialog::invitation(invitation));
        }
    }

    /// The Join with invite link dialog's answer: the link's preview, a
    /// join (the space is opening, so it closes), or why not.
    pub fn invite_link(
        &mut self,
        request: u64,
        result: std::result::Result<Option<InvitePreview>, String>,
    ) {
        let Some(d) = self
            .dialog
            .as_mut()
            .filter(|d| d.kind == Kind::JoinInvite && d.busy && d.request == request)
        else {
            return;
        };
        d.busy = false;
        d.creating = false;
        match result {
            Ok(Some(preview)) => {
                d.invite = Some(Box::new(preview));
                d.error = None;
                d.field.focused = false;
            }
            // Joined: the space opens, over Browse in the narrow shell.
            Ok(None) => {
                self.close_dialog();
                return self.set_browsing(false);
            }
            Err(e) => d.error = Some(e),
        }
        self.dialog_changed();
        self.events |= EV_SCREEN;
    }

    /// Invitations changed: the rail and sidebar redraw, and a dialog for
    /// one no longer offered closes (unless it is answering).
    pub fn invitations_changed(&mut self) {
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.events |= EV_SCREEN;
        self.need = true;
        let gone = match (&self.dialog, &self.live) {
            (Some(d), Some(live)) => {
                d.kind == Kind::Invitation
                    && !d.busy
                    && d.invitation.as_deref().is_some_and(|i| !live.offered(i))
            }
            _ => false,
        };
        if gone {
            self.close_dialog();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(already_member: bool, channel: bool) -> InvitePreview {
        serde_json::from_value(serde_json::json!({
            "code": "AbC123xYz9",
            "space": { "name": "Studio" },
            "channel": channel.then(|| serde_json::json!({ "name": "feedback" })),
            "inviter": { "username": "maya", "displayName": "Maya" },
            "memberCount": 1,
            "expiresAt": null,
            "alreadyMember": already_member,
        }))
        .unwrap()
    }

    #[test]
    fn join_invite_says_what_the_link_does_as_egui_does() {
        let mut d = Dialog::join_invite();
        assert_eq!(d.invite_title(), "Join with invite link");
        assert_eq!(d.invite_note(), "Paste it below to join!");
        assert_eq!(d.invite_primary(), "Continue");
        // Continue waits for a link the shared parser accepts.
        for (draft, ready) in [
            ("", false),
            ("hello there", false),
            ("caper.chat/invite/", false),
            ("caper.chat/invite/AbCdE12345", true),
        ] {
            d.field.set_text(draft.encode_utf16().collect());
            assert_eq!(d.enabled(crate::overlay::Part::Primary), ready, "{draft:?}");
        }
        d.busy = true;
        assert_eq!(d.invite_primary(), "Checking\u{2026}");
        d.busy = false;
        d.invite = Some(Box::new(preview(false, true)));
        assert_eq!(
            (
                d.invite_title().as_str(),
                d.invite_note().as_str(),
                d.invite_primary()
            ),
            ("Studio", "", "Join space")
        );
        assert_eq!(
            d.preview_label(),
            "Studio, Maya invited you to #feedback. 1 member"
        );
        // A member opens the space instead.
        d.invite = Some(Box::new(preview(true, false)));
        d.busy = true;
        assert_eq!(
            (d.invite_title().as_str(), d.invite_primary()),
            ("Studio", "Opening\u{2026}")
        );
        assert_eq!(
            d.preview_label(),
            "Studio, Maya invited you. You\u{2019}re already a member"
        );
    }
}
