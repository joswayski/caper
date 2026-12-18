//! Manage space and Channel settings, as web's dialogs (egui's
//! `space_dialog` and `channel_dialog`): Invite people's dialog, opened by
//! the space's owner. Manage space adds the Space name, saved on its own,
//! lists the members, and makes links only through Custom links. Channel
//! settings hold the channel's name and privacy, saved together from the
//! save bar, and, once it is saved private, who has access to it.
use crate::custom_links::{NAME, VANITY, number};
use crate::gfx::{Gfx, rect};
use crate::icons::Icon;
use crate::invite_people::{Answer, InvitePeople, NAME_ERROR};
use crate::overlay::{Dialog, Part, Rect, Tone, height, layout, width};
use crate::text;
use caper_client::model::Member;
use caper_client::worker::{AccountOperation, AdminOperation, GroupChange};
use caper_client::{invites, names};
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;

const CONTROL_H: f32 = 38.0;
const BUTTON_H: f32 = 36.0;
const ROW_H: f32 = 48.0;
const TOGGLE_H: f32 = 26.0;
/// The save bar under a channel's settings while they're unsaved.
pub const FOOTER_H: f32 = 64.0;

/// `Part::Vanity`s: Save (or Change), Copy and Turn off.
pub const VANITY_SAVE: u8 = 0;
pub const VANITY_COPY: u8 = 1;
pub const VANITY_OFF: u8 = 2;
/// `Part::VanityText`s: the heading, its guidance, the link's host before
/// the name, why a change failed, and what a confirmation means.
pub const VANITY_HEAD: u8 = 0;
pub const VANITY_GUIDE: u8 = 1;
pub const VANITY_PREFIX: u8 = 2;
pub const VANITY_ERROR: u8 = 3;
pub const VANITY_CONFIRM: u8 = 4;
/// Join messages, on the same parts: `Part::Vanity(JOIN_PICKER)` is Post
/// in and `Part::Vanity(JOIN_CHOICE + k)` its choice `k` (Off, then each
/// public channel); `Part::VanityText` holds its heading, guidance and
/// error.
pub const JOIN_PICKER: u8 = 10;
pub const JOIN_CHOICE: u8 = 20;
pub const JOIN_HEAD: u8 = 10;
pub const JOIN_GUIDE: u8 = 11;
pub const JOIN_ERROR: u8 = 12;
const JOIN_W: f32 = 280.0;
const JOIN_ROW_H: f32 = 32.0;

pub const UNSAVED: &str = "You have unsaved changes.";

/// What the dialog manages, beyond inviting people.
pub enum Manage {
    Space,
    Channel(ChannelSettings),
    /// A group DM's Group settings: `space` is the group's ID and
    /// `space_name` its title.
    Group(GroupSettings),
}

/// You in a group DM: your account, whether you own it (only the owner
/// removes others), and whether only Leave group was asked for (from a
/// row's menu: Cancel closes instead of showing the settings).
pub struct GroupSettings {
    pub me: String,
    pub owner: bool,
    pub leave_only: bool,
}

/// Under the members' Remove confirmation in a group.
const GROUP_REMOVAL: &str =
    "They\u{2019}ll stop getting its messages. Anyone in the group can add them back.";
/// Above Leave group in Group settings.
const GROUP_DANGER: &str = "Your messages stay, and anyone in the group can add you back.";

/// A channel's settings: the channel, its saved privacy (the dialog's
/// `private` holds the draft), whether who has access to it has loaded,
/// and whom it can be granted to: the space's members but its owner.
pub struct ChannelSettings {
    pub id: String,
    pub private: bool,
    /// Its saved category (the dialog's `category_choice` holds the draft).
    pub category: Option<String>,
    pub loaded: bool,
    pub space_members: Vec<Member>,
    pub owner: String,
}

impl InvitePeople {
    /// Manage space: its name to change, and its members.
    pub fn manage_space(mut self) -> Self {
        self.manage = Some(Manage::Space);
        let name = self.space_name.clone();
        self.rename(&name);
        self
    }

    /// Channel `id`'s settings (`name`, `private`); the space's members
    /// (`members`, as built) become whom it can be granted to.
    pub fn channel_settings(
        mut self,
        id: String,
        name: &str,
        private: bool,
        owner: String,
    ) -> Self {
        let space_members = std::mem::take(&mut self.members);
        self.manage = Some(Manage::Channel(ChannelSettings {
            id,
            private,
            category: None,
            loaded: !private,
            space_members,
            owner,
        }));
        self.rename(name);
        self
    }

    /// The saved name, and the name field showing it.
    pub(crate) fn rename(&mut self, name: &str) {
        self.saved = name.to_owned();
        self.numbers[NAME as usize] = number(name);
        self.seen[NAME as usize] = self.numbers[NAME as usize].text.clone();
    }

    pub fn channel(&self) -> Option<&ChannelSettings> {
        match &self.manage {
            Some(Manage::Channel(c)) => Some(c),
            _ => None,
        }
    }

    /// Group settings with the group's saved `name` (empty without one);
    /// `leave_only` opens straight to Leave group's confirmation.
    pub fn group_settings(mut self, group: GroupSettings, name: &str) -> Self {
        self.deleting = group.leave_only;
        self.manage = Some(Manage::Group(group));
        self.rename(name);
        self
    }

    pub fn group(&self) -> Option<&GroupSettings> {
        match &self.manage {
            Some(Manage::Group(g)) => Some(g),
            _ => None,
        }
    }

    /// Whether member `m` has Remove: in a space, with Remove members
    /// and a rank above theirs; in a private channel, with Manage roles;
    /// never the owner. In a group, anyone but you, for its owner.
    pub(crate) fn removable(&self, m: &Member) -> bool {
        match (self.group(), self.channel(), &self.detail) {
            (Some(g), ..) => g.owner && m.id != g.me,
            (None, Some(_), _) => {
                !m.owner && self.bits & caper_client::permissions::MANAGE_ROLES != 0
            }
            (None, None, Some(d)) => d.can_remove(m, Some(self.me.as_str()), self.rank),
            (None, None, None) => {
                !m.owner && self.bits & caper_client::permissions::REMOVE_MEMBERS != 0
            }
        }
    }

    /// A member's second line: "@maya · Owner", their highest role, and
    /// " · You" in a group.
    pub(crate) fn member_detail(&self, m: &Member) -> String {
        let owner = if m.owner { " \u{b7} Owner" } else { "" };
        let role = self
            .detail
            .as_ref()
            .and_then(|d| {
                d.member_roles(m)
                    .first()
                    .map(|r| format!(" \u{b7} {}", r.name))
            })
            .unwrap_or_default();
        let you = if self.group().is_some_and(|g| g.me == m.id) {
            " \u{b7} You"
        } else {
            ""
        };
        format!("@{}{owner}{role}{you}", m.username)
    }
}

impl Dialog {
    /// Manage space or Channel settings; neither field takes the keyboard
    /// at first, as on web.
    pub fn manage(ip: InvitePeople) -> Self {
        let private = ip.channel().is_some_and(|c| c.private);
        let space_name = ip.space_name.clone();
        let mut d = Self::invite_people(ip);
        d.field.focused = false;
        d.private = private;
        d.space_name = space_name;
        d
    }

    pub(crate) fn managing(&self) -> Option<&Manage> {
        self.inviting.as_ref()?.manage.as_ref()
    }

    pub(crate) fn settings_channel(&self) -> Option<&ChannelSettings> {
        self.inviting.as_ref()?.channel()
    }

    pub(crate) fn settings_group(&self) -> Option<&GroupSettings> {
        self.inviting.as_ref()?.group()
    }

    /// You hold any of the space bits `flags` here (a group's or Invite
    /// people's dialog holds every bit).
    pub(crate) fn may(&self, flags: u64) -> bool {
        self.inviting
            .as_deref()
            .is_none_or(|ip| ip.bits & flags != 0)
    }

    /// Whether the name can change: Manage space for the space's, Manage
    /// channels for a channel's, anyone's for a group's.
    pub(crate) fn name_editable(&self) -> bool {
        match self.managing() {
            Some(Manage::Space) => self.may(caper_client::permissions::MANAGE_SPACE),
            Some(Manage::Channel(_)) => self.may(caper_client::permissions::MANAGE_CHANNELS),
            _ => true,
        }
    }

    pub fn name_text(&self) -> String {
        self.inviting.as_ref().map_or_else(String::new, |ip| {
            String::from_utf16_lossy(&ip.numbers[NAME as usize].text)
        })
    }

    /// Changes not saved yet (web's `dirty`): the space's name, or the
    /// channel's name or privacy.
    pub fn unsaved(&self) -> bool {
        let Some(ip) = self.inviting.as_deref() else {
            return false;
        };
        let name = self.name_text();
        match &ip.manage {
            Some(Manage::Space) => name != ip.saved,
            Some(Manage::Group(_)) => name.trim() != ip.saved,
            Some(Manage::Channel(c)) => {
                name != ip.saved || self.private != c.private || self.category_choice != c.category
            }
            None => false,
        }
    }

    /// Whether the channel's save bar shows.
    pub(crate) fn save_bar(&self) -> bool {
        self.settings_channel().is_some() && self.unsaved()
    }

    /// Whether the invitations and members show: always for the space,
    /// for a channel once it is saved private.
    pub(crate) fn members_shown(&self) -> bool {
        self.settings_channel().is_none_or(|c| c.private)
    }

    /// Whether who has access is still loading.
    pub(crate) fn members_loading(&self) -> bool {
        self.settings_channel().is_some_and(|c| !c.loaded)
    }

    pub fn manage_label(&self) -> &'static str {
        if self.settings_group().is_some() {
            "Group name"
        } else if self.settings_channel().is_some() {
            "Channel name"
        } else {
            "Space name"
        }
    }

    pub fn save_changes_label(&self) -> &'static str {
        if self.busy {
            "Saving\u{2026}"
        } else {
            "Save changes"
        }
    }

    pub fn loading_text(&self) -> &'static str {
        if self.settings_channel().is_some() {
            "Loading members\u{2026}"
        } else {
            "Preparing invite link\u{2026}"
        }
    }

    /// Whether Save name can save: something to save, nothing in flight.
    pub(crate) fn can_save_name(&self) -> bool {
        !self.busy
            && self.name_editable()
            && self
                .inviting
                .as_ref()
                .is_some_and(|ip| self.name_text().trim() != ip.saved)
    }

    /// The removal's confirmation, in web's words: its title and what it
    /// means.
    pub fn removal(&self) -> Option<(String, String)> {
        let ip = self.inviting.as_deref()?;
        if ip.deleting && ip.group().is_some() {
            return Some((
                format!("Leave {}?", ip.space_name),
                caper_client::model::LEAVE_GROUP_NOTE.into(),
            ));
        }
        if ip.deleting {
            return Some((
                self.delete_label().into(),
                self.deletion_line(crate::invite_people::DELETION),
            ));
        }
        let id = ip.removing.as_ref()?;
        let name = ip
            .members
            .iter()
            .find(|m| m.id == *id)
            .map_or("", |m| m.display_name.as_str());
        if ip.group().is_some() {
            return Some((
                format!("Remove {name} from the group?"),
                GROUP_REMOVAL.into(),
            ));
        }
        Some(match ip.channel() {
            Some(_) => (
                format!("Remove {name} from #{}?", ip.saved),
                "They\u{2019}ll lose access to this private channel. You can add them again later."
                    .into(),
            ),
            None => (
                format!("Remove {name}?"),
                format!(
                    "They\u{2019}ll lose access to {} and its channels and can\u{2019}t rejoin with an invite link. You can invite them again by username later.",
                    ip.space_name
                ),
            ),
        })
    }

    /// The danger zone's button, and its confirmation's title.
    pub fn delete_label(&self) -> &'static str {
        if self.settings_group().is_some() {
            "Leave group"
        } else if self.settings_channel().is_some() {
            "Delete channel"
        } else {
            "Delete space"
        }
    }

    /// The danger zone's line, or what deleting means (web's words).
    pub fn deletion_line(&self, k: u8) -> String {
        let Some(ip) = self.inviting.as_deref() else {
            return String::new();
        };
        let channel = ip.channel().is_some();
        if ip.group().is_some() {
            return if k == crate::invite_people::DELETION {
                caper_client::model::LEAVE_GROUP_NOTE.into()
            } else {
                GROUP_DANGER.into()
            };
        }
        match (k == crate::invite_people::DELETION, channel) {
            (false, true) => "Delete this channel for everyone in the space.".into(),
            (false, false) => "Delete this space and all its channels for every member.".into(),
            (true, true) => format!(
                "Delete #{} for everyone? This channel and its messages will disappear from the space. This cannot be undone.",
                ip.saved
            ),
            (true, false) => format!(
                "Delete {} for everyone? All its channels and their messages will disappear from the space. This cannot be undone.",
                ip.space_name
            ),
        }
    }

    /// Member `k`'s row, as web shows it.
    pub fn member_name(&self, k: usize) -> String {
        self.inviting
            .as_deref()
            .and_then(|ip| ip.members.get(k))
            .map_or_else(String::new, |m| {
                let detail = self
                    .inviting
                    .as_deref()
                    .map(|ip| ip.member_detail(m))
                    .unwrap_or_default();
                format!("{} {detail}", m.display_name)
            })
    }

    /// After any change: the name is kept as web keeps it while typing,
    /// and changing it clears why it couldn't be saved.
    pub(crate) fn settings_name_changed(&mut self) {
        let channel = self.settings_channel().is_some();
        let Some(ip) = self
            .inviting
            .as_deref_mut()
            .filter(|ip| ip.manage.is_some())
        else {
            return;
        };
        let f = &mut ip.numbers[NAME as usize];
        if let Some((text, caret)) = crate::manage::normalized(&f.text, f.caret, channel) {
            f.text = text;
            f.caret = caret;
            f.anchor = caret;
        }
        if f.text != ip.seen[NAME as usize] {
            ip.seen[NAME as usize] = f.text.clone();
            ip.name_error = None;
        }
    }

    /// What the hint under the name says: a channel's privacy, or that a
    /// group's name is everyone's.
    pub(crate) fn manage_hint(&self) -> String {
        if self.settings_group().is_some() {
            caper_client::model::GROUP_NAME_NOTE.into()
        } else {
            self.privacy_note()
        }
    }

    /// The name's label and field (Manage space's with Save name beside
    /// it; a channel's with the Private channel switch and what it means
    /// under it), then why it couldn't be saved, from `y`.
    pub(crate) fn relayout_manage_head(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let text_h = |s: &str, format| -> Result<f32> { Ok(height(&layout(g, s, format, inner)?)) };
        let h = text_h(self.manage_label(), &g.formats.dialog_note)?;
        parts.push((Part::Label, (0.0, y, inner, h)));
        y += h + 6.0;
        if self.settings_channel().is_some() {
            parts.push((Part::Number(NAME), (0.0, y, inner, CONTROL_H)));
            y += CONTROL_H + 14.0;
            if !self.categories.is_empty() {
                y = self.relayout_category_choices(g, inner, y, parts)? + 14.0;
            }
            parts.push((Part::Toggle, (0.0, y, inner, TOGGLE_H)));
            y += TOGGLE_H + 4.0;
            let h = text_h(&self.privacy_note(), &g.formats.direct_note)?;
            parts.push((Part::Hint, (0.0, y, inner, h)));
            y += h;
        } else if !self.name_editable() {
            // Read by those who can't rename it.
            parts.push((Part::Number(NAME), (0.0, y, inner, CONTROL_H)));
            y += CONTROL_H;
        } else {
            let sw = save_name_w(g)?;
            parts.push((Part::Number(NAME), (0.0, y, inner - sw - 8.0, CONTROL_H)));
            parts.push((Part::SaveName, (inner - sw, y, sw, CONTROL_H)));
            y += CONTROL_H;
            if self.settings_group().is_some() {
                y += 6.0;
                let h = text_h(&self.manage_hint(), &g.formats.direct_note)?;
                parts.push((Part::Hint, (0.0, y, inner, h)));
                y += h;
            }
        }
        if let Some(e) = self.inviting.as_ref().and_then(|ip| ip.name_error.as_ref()) {
            y += 8.0;
            let h = text_h(e, &g.formats.error)?;
            parts.push((Part::Line(NAME_ERROR), (0.0, y, inner, h)));
            y += h;
        }
        Ok(y)
    }

    /// The name field's width, for its layout.
    pub(crate) fn name_field_w(&self, g: &Gfx, inner: f32) -> Result<f32> {
        Ok(
            if self.settings_channel().is_some() || !self.name_editable() {
                inner
            } else {
                inner - save_name_w(g)? - 8.0
            },
        )
    }

    /// The members' rows, from `y`.
    pub(crate) fn relayout_members(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(y);
        };
        if ip.manage.is_none() || self.members_loading() || ip.members.is_empty() {
            return Ok(y);
        }
        // Everyone but the owner has Remove, as on web (in a group, the
        // owner removes anyone else).
        let rw = width(&layout(g, "Remove", &g.formats.button, 1e6)?) + 24.0;
        // Space members' Roles, for those who can give roles.
        let roles_w = width(&layout(g, "Roles", &g.formats.button, 1e6)?) + 24.0;
        y += 12.0;
        for (k, m) in ip.members.iter().enumerate() {
            let by = y + (ROW_H - 32.0) / 2.0;
            let mut right = inner;
            if ip.removable(m) {
                parts.push((Part::RemoveMember(k), (inner - rw, by, rw, 32.0)));
                right -= rw + 8.0;
            }
            if self.member_roles_offered(m) && k < crate::roles::MEMBER_LIMIT {
                parts.push((
                    Part::Roles(crate::roles::ENTRY_MEMBER + k as u16),
                    (right - roles_w, by, roles_w, 32.0),
                ));
                right -= roles_w + 8.0;
            }
            let w = if right < inner { right - 4.0 } else { inner };
            parts.push((Part::Member(k), (0.0, y, w, ROW_H)));
            y += ROW_H;
        }
        Ok(y)
    }

    /// The save bar from `top`: what it says, Reset and Save changes.
    pub(crate) fn relayout_footer(
        &self,
        g: &Gfx,
        inner: f32,
        top: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<()> {
        let y = top + (FOOTER_H - BUTTON_H) / 2.0 + 4.0;
        let save = width(&layout(g, "Save changes", &g.formats.button, 1e6)?) + 24.0;
        let reset = width(&layout(g, "Reset", &g.formats.button, 1e6)?) + 24.0;
        parts.push((
            Part::Unsaved,
            (0.0, top, inner - save - reset - 16.0, FOOTER_H),
        ));
        parts.push((
            Part::Reset,
            (inner - save - 8.0 - reset, y, reset, BUTTON_H),
        ));
        parts.push((Part::SaveChanges, (inner - save, y, save, BUTTON_H)));
        Ok(())
    }

    pub(crate) fn draw_manage_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let draw = |s: &str, format, brush, ty: f32| -> Result<()> {
            let l = layout(g, s, format, w.max(1.0))?;
            text::draw(dc, &l, x, ty, brush);
            Ok(())
        };
        match part {
            Part::Label => draw(
                self.manage_label(),
                &g.formats.dialog_note,
                &g.brushes.text,
                y,
            )?,
            Part::Hint => draw(
                &self.manage_hint(),
                &g.formats.direct_note,
                &g.brushes.muted,
                y,
            )?,
            Part::Toggle => self.draw_create_part(g, dc, part, (x, y, w, h))?,
            Part::SaveName => {
                self.button(g, dc, part, "Save name", (x, y, w, h), Tone::Secondary)?
            }
            Part::Member(k) => {
                let Some(m) = self.inviting.as_deref().and_then(|ip| ip.members.get(k)) else {
                    return Ok(());
                };
                let (sub, color) = self
                    .inviting
                    .as_deref()
                    .map(|ip| {
                        (
                            ip.member_detail(m),
                            ip.detail.as_ref().and_then(|d| d.member_color(m)),
                        )
                    })
                    .unwrap_or_default();
                draw_person(g, dc, m, &sub, color, (x, y, w, h))?;
            }
            Part::Unsaved => {
                // A rule across the card above the bar, as web's footer.
                let (cx, _, cw, _) = self.card;
                unsafe {
                    dc.FillRectangle(&rect(cx, y, cx + cw, y + 1.0), &g.brushes.border);
                }
                let l = layout(g, UNSAVED, &g.formats.dialog_note, w.max(1.0))?;
                let ty = y + (h - height(&l)) / 2.0 + 4.0;
                text::draw(dc, &l, x, ty, &g.brushes.text);
            }
            Part::Reset => self.button(g, dc, part, "Reset", (x, y, w, h), Tone::Secondary)?,
            Part::RemoveMember(_) => {
                self.button(g, dc, part, "Remove", (x, y, w, h), Tone::Secondary)?
            }
            Part::Roles(_) => self.button(
                g,
                dc,
                part,
                &self.roles_name(part),
                (x, y, w, h),
                Tone::Secondary,
            )?,
            Part::DeleteOpen => self.icon_button(
                g,
                dc,
                part,
                // Leaving a group deletes nothing.
                self.settings_group().is_none().then_some(Icon::Trash),
                self.delete_label(),
                (x, y, w, h),
                Tone::DangerOutline,
            )?,
            Part::SaveChanges => self.button(
                g,
                dc,
                part,
                self.save_changes_label(),
                (x, y, w, h),
                Tone::Primary,
            )?,
            Part::Vanity(k) if k >= JOIN_PICKER => self.draw_join(g, dc, k, (x, y, w, h))?,
            Part::Vanity(k) => self.icon_button(
                g,
                dc,
                part,
                (k == VANITY_COPY).then_some(Icon::Copy),
                self.vanity_label(k),
                (x, y, w, h),
                if k == VANITY_SAVE {
                    Tone::Primary
                } else {
                    Tone::Secondary
                },
            )?,
            Part::VanityText(k) => {
                let (format, brush) = match k {
                    VANITY_HEAD | JOIN_HEAD => (&g.formats.direct_name, &g.brushes.text),
                    VANITY_ERROR | JOIN_ERROR => (&g.formats.error, &g.brushes.error),
                    VANITY_CONFIRM => (&g.formats.dialog_note, &g.brushes.text),
                    _ => (&g.formats.direct_note, &g.brushes.muted),
                };
                draw(&self.vanity_text(k), format, brush, y)?
            }
            _ => {}
        }
        Ok(())
    }

    /// Group settings' own parts: Save name, Add, and Remove's and Leave
    /// group's confirmations, sent as group changes. `Some(true)` closes the
    /// dialog (Cancel on Leave group alone); None when it isn't a group's
    /// part to handle here.
    pub(crate) fn group_activate(&mut self, part: Part, live: &crate::live::Live) -> Option<bool> {
        let name = self.name_text().trim().to_owned();
        let ip = self.inviting.as_deref_mut()?;
        let (me, leave_only) = {
            let group = ip.group()?;
            (group.me.clone(), group.leave_only)
        };
        let id = ip.space.clone();
        let change = match part {
            Part::Cancel if leave_only && ip.deleting => return Some(true),
            Part::SaveName => {
                if self.busy || name == ip.saved {
                    return Some(false);
                }
                ip.saving = true;
                ip.name_error = None;
                ip.focus = None;
                GroupChange::Rename((!name.is_empty()).then_some(name))
            }
            Part::Primary if ip.deleting => GroupChange::Remove(me),
            Part::Primary if ip.removing.is_some() => GroupChange::Remove(ip.removing.clone()?),
            Part::Primary if ip.confirm.is_none() && ip.vanity_confirm.is_none() => {
                if self.busy {
                    return Some(false);
                }
                let Some(username) = self.invite_submit() else {
                    return Some(false);
                };
                self.hidden = true;
                self.suggestions.clear();
                GroupChange::Add(vec![username])
            }
            _ => return None,
        };
        if self.busy {
            return Some(false);
        }
        self.busy = true;
        self.error = None;
        live.group_change(&id, change);
        Some(false)
    }

    /// Save name, Reset and Save changes, checked first as web's forms
    /// check them: what to send, if anything.
    pub(crate) fn manage_activate(&mut self, part: Part) -> Option<AdminOperation> {
        let name = self.name_text();
        let (private, dirty) = (self.private, self.unsaved());
        let ip = self.inviting.as_deref_mut()?;
        let operation = match (part, &ip.manage) {
            (Part::Reset, Some(Manage::Channel(c))) => {
                self.private = c.private;
                self.category_choice = c.category.clone();
                let saved = ip.saved.clone();
                ip.rename(&saved);
                ip.name_error = None;
                return None;
            }
            (Part::SaveName, Some(Manage::Space)) => match names::space_name_error(&name) {
                Some(e) => {
                    ip.name_error = Some(e.into());
                    return None;
                }
                None => AdminOperation::UpdateSpace {
                    space: ip.space.clone(),
                    name: names::space_name(&name).to_owned(),
                },
            },
            (Part::SaveChanges, Some(Manage::Channel(c))) if dirty => {
                // The dash left while typing isn't saved.
                let name = name.strip_suffix('-').unwrap_or(&name);
                let invalid = names::channel_name_error(name);
                // A category change saves first, as web's; the name and
                // privacy follow once it lands (`category_saved`).
                if self.category_choice != c.category && invalid.is_none() {
                    let operation = AdminOperation::SetChannelCategory {
                        space: ip.space.clone(),
                        channel: c.id.clone(),
                        category: self.category_choice.clone(),
                    };
                    ip.saving = true;
                    ip.name_error = None;
                    ip.focus = None;
                    self.busy = true;
                    return Some(operation);
                }
                if name == ip.saved && private == c.private {
                    return None;
                }
                match names::channel_name_error(name) {
                    Some(e) => {
                        ip.name_error = Some(e.into());
                        return None;
                    }
                    None => AdminOperation::UpdateChannel {
                        space: ip.space.clone(),
                        channel: c.id.clone(),
                        name: name.to_owned(),
                        private,
                    },
                }
            }
            _ => return None,
        };
        ip.saving = true;
        ip.name_error = None;
        ip.focus = None;
        self.busy = true;
        Some(operation)
    }

    /// A failed save says why by the name; members that couldn't load
    /// say why there too. False when it wasn't one of these.
    pub(crate) fn manage_failed(&mut self, error: &str) -> bool {
        let busy = self.busy;
        let Some(ip) = self.inviting.as_deref_mut() else {
            return false;
        };
        // A removal's failure shows in its confirmation, as web's.
        if busy && (ip.removing.is_some() || ip.deleting) {
            self.busy = false;
            self.error = Some(error.to_owned());
            return true;
        }
        let loading = matches!(&ip.manage, Some(Manage::Channel(c)) if !c.loaded);
        if ip.saving {
            ip.saving = false;
            self.busy = false;
        } else if loading && !busy {
            if let Some(Manage::Channel(c)) = &mut ip.manage {
                c.loaded = true;
            }
        } else {
            return false;
        }
        ip.name_error = Some(error.to_owned());
        true
    }

    /// Applies a save or a channel's members. A saved dialog stays open on
    /// the saved values, as web's does.
    pub(crate) fn manage_answer(&mut self, answer: Answer) {
        let channel = self.settings_channel().map(|c| c.id.clone());
        let Some(ip) = self.inviting.as_deref_mut() else {
            return;
        };
        match answer {
            Answer::SpaceSaved(space) if space.id == ip.space => {
                ip.saving = false;
                self.busy = false;
                ip.space_name = space.name.clone();
                self.space_name = space.name.clone();
                ip.rename(&space.name);
            }
            Answer::ChannelSaved(saved) if Some(&saved.id) == channel.as_ref() => {
                ip.saving = false;
                self.busy = false;
                ip.rename(&saved.name);
                self.private = saved.private;
                if let Some(Manage::Channel(c)) = &mut ip.manage {
                    // Made private: who has access loads.
                    if saved.private && !c.private {
                        c.loaded = false;
                    }
                    c.private = saved.private;
                }
            }
            Answer::SpaceRemoved(member) if channel.is_none() => {
                ip.members.retain(|m| m.id != member);
                if ip.removing.as_ref() == Some(&member) {
                    ip.removing = None;
                    self.busy = false;
                }
            }
            Answer::Members {
                channel: id,
                members,
                invitations,
            } if Some(&id) == channel.as_ref() => {
                ip.members = members;
                ip.invitations = invitations;
                if let Some(Manage::Channel(c)) = &mut ip.manage {
                    c.loaded = true;
                }
            }
            Answer::ChannelInvited {
                channel: id,
                member,
            } if Some(&id) == channel.as_ref() => {
                self.invite_answer(Answer::Invited(member));
            }
            Answer::ChannelRemoved {
                channel: id,
                member,
            } if Some(&id) == channel.as_ref() => {
                ip.members.retain(|m| m.id != member);
                if ip.removing.as_ref() == Some(&member) {
                    ip.removing = None;
                }
                self.invite_answer(Answer::Cancelled(member));
            }
            _ => {}
        }
    }
}

/// Manage space's vanity link (web's VanityLinkSettings): one readable link
/// that never expires. A name the space used stays reserved for it, so a
/// shared link can't later lead to someone else's space.
impl Dialog {
    fn vanity_draft(&self) -> String {
        self.inviting
            .as_deref()
            .map(|ip| String::from_utf16_lossy(&ip.numbers[VANITY as usize].text))
            .unwrap_or_default()
    }

    /// The draft differs from the live name (none counts as empty).
    fn vanity_changed(&self) -> bool {
        let live = self.inviting.as_deref().and_then(|ip| ip.vanity.clone());
        self.vanity_draft() != live.unwrap_or_default()
    }

    /// Copy and Turn off show while the live name is in the field.
    fn vanity_live_shown(&self) -> bool {
        self.inviting
            .as_deref()
            .is_some_and(|ip| ip.vanity.is_some())
            && !self.vanity_changed()
    }

    pub(crate) fn vanity_enabled(&self, k: u8) -> bool {
        let Some(ip) = self.inviting.as_deref() else {
            return false;
        };
        if k >= JOIN_PICKER {
            return !ip.join_pending && ip.bits & caper_client::permissions::MANAGE_SPACE != 0;
        }
        match k {
            VANITY_SAVE => {
                ip.bits & caper_client::permissions::MANAGE_INVITES != 0
                    && ip.vanity_loaded
                    && !ip.vanity_pending
                    && self.vanity_changed()
                    && !self.vanity_draft().is_empty()
            }
            VANITY_COPY => true,
            _ => !ip.vanity_pending && ip.bits & caper_client::permissions::MANAGE_INVITES != 0,
        }
    }

    pub fn vanity_label(&self, k: u8) -> &'static str {
        let ip = self.inviting.as_deref();
        match k {
            VANITY_SAVE if ip.is_some_and(|ip| ip.vanity.is_some()) => "Change",
            VANITY_SAVE => "Save",
            VANITY_COPY
                if ip.is_some_and(|ip| {
                    ip.copied.as_deref() == ip.vanity.as_deref() && ip.vanity.is_some()
                }) =>
            {
                "Copied"
            }
            VANITY_COPY => "Copy",
            _ => "Turn off",
        }
    }

    pub fn vanity_text(&self, k: u8) -> String {
        let Some(ip) = self.inviting.as_deref() else {
            return String::new();
        };
        match k {
            JOIN_HEAD => "Join messages".into(),
            JOIN_GUIDE => "Say hello when someone joins: a quiet line in this channel that never notifies anyone or counts as unread.".into(),
            JOIN_ERROR => ip.join_error.clone().unwrap_or_default(),
            VANITY_HEAD => "Vanity link".into(),
            VANITY_GUIDE => "A short link that never expires. Names you use stay reserved for this space, so no other space can take them.".into(),
            VANITY_PREFIX => {
                let url = ip.url("");
                url.split_once("://").map_or(url.clone(), |(_, rest)| rest.to_owned())
            }
            VANITY_ERROR => ip.vanity_error.clone().unwrap_or_default(),
            _ => format!(
                "{} will stop working. The name stays reserved for this space.",
                ip.vanity.as_deref().map(|c| ip.url(c)).unwrap_or_default()
            ),
        }
    }

    /// The heading, guidance, host, name field, its buttons and why the
    /// last change failed, from `y`.
    pub(crate) fn relayout_vanity(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(y);
        };
        let text = |parts: &mut Vec<(Part, Rect)>, k: u8, format, y: f32| -> Result<f32> {
            let h = height(&layout(g, &self.vanity_text(k), format, inner)?);
            parts.push((Part::VanityText(k), (0.0, y, inner, h)));
            Ok(h)
        };
        y += text(parts, VANITY_HEAD, &g.formats.direct_name, y)? + 6.0;
        y += text(parts, VANITY_GUIDE, &g.formats.direct_note, y)? + 10.0;
        y += text(parts, VANITY_PREFIX, &g.formats.direct_note, y)? + 4.0;
        parts.push((Part::Number(VANITY), (0.0, y, inner, CONTROL_H)));
        y += CONTROL_H + 8.0;
        let mut x = 0.0;
        let shown: &[u8] = if self.vanity_live_shown() {
            &[VANITY_SAVE, VANITY_COPY, VANITY_OFF]
        } else {
            &[VANITY_SAVE]
        };
        for &k in shown {
            let bw = width(&layout(g, self.vanity_label(k), &g.formats.button, 1e6)?) + 24.0;
            parts.push((Part::Vanity(k), (x, y, bw, BUTTON_H)));
            x += bw + 8.0;
        }
        y += BUTTON_H;
        if ip.vanity_error.is_some() && ip.vanity_confirm.is_none() {
            y += 8.0;
            y += text(parts, VANITY_ERROR, &g.formats.error, y)?;
        }
        Ok(y)
    }

    /// Save checks the name as web does, then saves it, or asks first when
    /// it replaces the live one; Copy copies; Turn off asks first.
    pub(crate) fn vanity_activate(
        &mut self,
        k: u8,
        hwnd: windows::Win32::Foundation::HWND,
    ) -> Option<AccountOperation> {
        if k >= JOIN_PICKER {
            return self.join_activate(k);
        }
        let draft = self.vanity_draft();
        let changed = self.vanity_changed();
        let ip = self.inviting.as_deref_mut()?;
        ip.focus = None;
        match k {
            VANITY_COPY => {
                let code = ip.vanity.clone()?;
                crate::set_clipboard(hwnd, &crate::gfx::wide(&ip.url(&code)));
                ip.copied = Some(code);
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::SetTimer(
                        Some(hwnd),
                        crate::invite_people::TIMER_COPIED,
                        crate::invite_people::COPIED_MS,
                        None,
                    );
                }
                None
            }
            VANITY_OFF => {
                ip.vanity_confirm = Some(true);
                self.field.focused = false;
                None
            }
            _ => {
                if !changed || draft.is_empty() || ip.vanity_pending {
                    return None;
                }
                if let Some(e) = invites::vanity_error(&draft) {
                    ip.vanity_error = Some(e.into());
                    return None;
                }
                if ip.vanity.is_some() {
                    ip.vanity_confirm = Some(false);
                    self.field.focused = false;
                    return None;
                }
                ip.vanity_pending = true;
                ip.vanity_error = None;
                Some(AccountOperation::VanityLink {
                    space: ip.space.clone(),
                    request: self.request,
                    change: Some(Some(draft)),
                })
            }
        }
    }

    pub(crate) fn vanity_confirming(&self) -> bool {
        self.inviting
            .as_deref()
            .is_some_and(|ip| ip.vanity_confirm.is_some())
    }

    /// The confirmed change: the typed name, or turning it off.
    pub(crate) fn vanity_confirmed(&mut self) -> Option<AccountOperation> {
        let draft = self.vanity_draft();
        let request = self.request;
        let ip = self.inviting.as_deref_mut()?;
        if ip.vanity_pending {
            return None;
        }
        let off = ip.vanity_confirm.take()?;
        ip.vanity_pending = true;
        ip.vanity_error = None;
        Some(AccountOperation::VanityLink {
            space: ip.space.clone(),
            request,
            change: Some((!off).then_some(draft)),
        })
    }
}

/// Manage space's Join messages (web's JoinMessageSettings): where
/// "joined the space" lines post, or Off. Only public channels, since
/// everyone in the space should see them; a choice saves at once.
impl Dialog {
    /// Off, then each public channel as "#name".
    fn join_choices(&self) -> Vec<(Option<String>, String)> {
        let Some(ip) = self.inviting.as_deref() else {
            return Vec::new();
        };
        std::iter::once((None, "Off".to_owned()))
            .chain(
                ip.public
                    .iter()
                    .map(|(id, name)| (Some(id.clone()), format!("#{name}"))),
            )
            .collect()
    }

    fn join_label(&self) -> String {
        let current = self
            .inviting
            .as_deref()
            .and_then(|ip| ip.join_channel.clone());
        self.join_choices()
            .into_iter()
            .find(|(id, _)| *id == current)
            .map_or_else(|| "Off".into(), |(_, label)| label)
    }

    /// A vanity or Join messages part's accessible name.
    pub fn vanity_name(&self, k: u8) -> String {
        if k == JOIN_PICKER {
            return format!("Post in: {}", self.join_label());
        }
        if k >= JOIN_CHOICE {
            let current = self
                .inviting
                .as_deref()
                .and_then(|ip| ip.join_channel.clone());
            return self
                .join_choices()
                .get((k - JOIN_CHOICE) as usize)
                .map_or_else(String::new, |(id, label)| {
                    if *id == current {
                        format!("{label}, selected")
                    } else {
                        label.clone()
                    }
                });
        }
        self.vanity_label(k).into()
    }

    /// The heading, guidance, Post in and, while open, its choices, then
    /// why the last change failed, from `y`.
    pub(crate) fn relayout_join(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(y);
        };
        let text = |parts: &mut Vec<(Part, Rect)>, k: u8, format, y: f32| -> Result<f32> {
            let h = height(&layout(g, &self.vanity_text(k), format, inner)?);
            parts.push((Part::VanityText(k), (0.0, y, inner, h)));
            Ok(h)
        };
        y += text(parts, JOIN_HEAD, &g.formats.direct_name, y)? + 6.0;
        y += text(parts, JOIN_GUIDE, &g.formats.direct_note, y)? + 10.0;
        let w = inner.min(JOIN_W);
        parts.push((Part::Vanity(JOIN_PICKER), (0.0, y, w, CONTROL_H)));
        y += CONTROL_H;
        if ip.join_open {
            y += 4.0;
            // At most 235 choices fit the part numbers; spaces have fewer
            // channels than that.
            for k in 0..self
                .join_choices()
                .len()
                .min((u8::MAX - JOIN_CHOICE) as usize)
            {
                parts.push((Part::Vanity(JOIN_CHOICE + k as u8), (0.0, y, w, JOIN_ROW_H)));
                y += JOIN_ROW_H;
            }
        }
        if ip.join_error.is_some() {
            y += 8.0;
            y += text(parts, JOIN_ERROR, &g.formats.error, y)?;
        }
        Ok(y)
    }

    /// Post in, as Custom links' Opens in draws it, and its choices, the
    /// saved one checked.
    fn draw_join(&self, g: &Gfx, dc: &ID2D1DeviceContext, k: u8, (x, y, w, h): Rect) -> Result<()> {
        let Some(ip) = self.inviting.as_deref() else {
            return Ok(());
        };
        let enabled = self.vanity_enabled(k);
        let lit = enabled && self.hover == Some(Part::Vanity(k));
        // The keyboard's ring, as buttons draw it.
        if self.button == Some(Part::Vanity(k)) {
            crate::gfx::stroke_round(
                dc,
                rect(x - 3.0, y - 3.0, x + w + 3.0, y + h + 3.0),
                crate::theme::RADIUS + 3.0,
                &g.brushes.terracotta,
            );
        }
        if k == JOIN_PICKER {
            let body = rect(x, y, x + w, y + h);
            crate::gfx::fill_round(dc, body, crate::theme::RADIUS, &g.brushes.composer);
            let edge = if ip.join_open || lit {
                g.solid(crate::theme::terracotta_bright())?
            } else {
                g.brushes.border.clone()
            };
            crate::gfx::stroke_round(dc, body, crate::theme::RADIUS, &edge);
            let l = layout(
                g,
                &self.join_label(),
                &g.formats.composer,
                (w - 40.0).max(1.0),
            )?;
            let brush = if enabled {
                &g.brushes.text
            } else {
                &g.brushes.muted
            };
            text::draw(
                dc,
                &l,
                x + crate::overlay::FIELD_PAD_X,
                y + (h - height(&l)) / 2.0,
                brush,
            );
            let (cx, cy) = (x + w - 18.0, y + h / 2.0);
            crate::icons::draw(
                dc,
                Icon::ChevronDown,
                rect(cx - 7.0, cy - 7.0, cx + 7.0, cy + 7.0),
                crate::theme::text_muted(),
                if enabled { 1.0 } else { 0.5 },
            );
            return Ok(());
        }
        if lit {
            crate::gfx::fill_round(
                dc,
                rect(x, y, x + w, y + h),
                crate::theme::RADIUS_ITEM,
                &g.brushes.hover,
            );
        }
        let choices = self.join_choices();
        let Some((id, label)) = choices.get((k - JOIN_CHOICE) as usize) else {
            return Ok(());
        };
        if *id == ip.join_channel {
            crate::icons::draw(
                dc,
                Icon::Check,
                rect(x + 8.0, y + h / 2.0 - 7.0, x + 22.0, y + h / 2.0 + 7.0),
                crate::theme::text(),
                1.0,
            );
        }
        let l = layout(g, label, &g.formats.dialog_note, (w - 36.0).max(1.0))?;
        text::draw(
            dc,
            &l,
            x + 30.0,
            y + (h - height(&l)) / 2.0,
            &g.brushes.text,
        );
        Ok(())
    }

    /// Post in opens or closes its choices; a choice closes them and saves
    /// it, unless it is already the saved one.
    fn join_activate(&mut self, k: u8) -> Option<AccountOperation> {
        let channel = if k >= JOIN_CHOICE {
            Some(
                self.join_choices()
                    .get((k - JOIN_CHOICE) as usize)?
                    .0
                    .clone(),
            )
        } else {
            None
        };
        let ip = self.inviting.as_deref_mut()?;
        ip.focus = None;
        let Some(channel) = channel else {
            ip.join_open = !ip.join_open;
            return None;
        };
        ip.join_open = false;
        if ip.join_pending || channel == ip.join_channel {
            return None;
        }
        ip.join_pending = true;
        ip.join_error = None;
        Some(AccountOperation::JoinChannel {
            space: ip.space.clone(),
            channel,
        })
    }
}

fn save_name_w(g: &Gfx) -> Result<f32> {
    Ok(width(&layout(g, "Save name", &g.formats.button, 1e6)?) + 24.0)
}

/// A person's row: their avatar, name (tinted by role color when set), and `sub` under it.
pub(crate) fn draw_person(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    m: &Member,
    sub: &str,
    name_color: Option<u32>,
    (x, y, w, h): Rect,
) -> Result<()> {
    let face = crate::live::person(&m.id, &m.display_name, crate::avatars::Face::avatar(m));
    let (cx, cy) = (x + 15.0, y + h / 2.0);
    crate::avatars::circle(
        g,
        dc,
        &face.avatar,
        (cx, cy, 15.0),
        face.color,
        &face.initials,
    )?;
    let tx = x + 30.0 + 12.0;
    let tw = (w - (tx - x)).max(1.0);
    let name = layout(g, &m.display_name, &g.formats.direct_name, tw)?;
    if let Some(rgb) = name_color {
        let brush = g.solid(rgb)?;
        text::draw(dc, &name, tx, y + 6.0, &brush);
    } else {
        text::draw(dc, &name, tx, y + 6.0, &g.brushes.text);
    }
    let sub = layout(g, sub, &g.formats.direct_note, tw)?;
    text::draw(dc, &sub, tx, y + 26.0, &g.brushes.muted);
    Ok(())
}

impl crate::App {
    /// The space menu's Space settings (owners): its invitations and
    /// links load, and the people the field suggests.
    pub fn open_manage_space(&mut self) {
        let Some(live) = &self.live else { return };
        let Some(ip) = live.space_settings() else {
            return;
        };
        let bits = ip.bits;
        live.load_people();
        if bits & caper_client::permissions::INVITE_SETTINGS != 0 {
            live.admin(AdminOperation::LoadInvitations {
                space: ip.space.clone(),
            });
        }
        let mut d = Dialog::manage(ip.manage_space());
        d.request += 1;
        if let Some(ip) = d.inviting.as_deref_mut() {
            if bits
                & (caper_client::permissions::VIEW_SETTINGS
                    | caper_client::permissions::MANAGE_INVITES)
                != 0
            {
                live.account(AccountOperation::VanityLink {
                    space: ip.space.clone(),
                    request: d.request,
                    change: None,
                });
            }
            if bits & caper_client::permissions::INVITE_SETTINGS != 0 {
                ip.pending = true;
                live.account(AccountOperation::LoadInviteLinks {
                    space: ip.space.clone(),
                    request: d.request,
                });
            }
        }
        self.open_dialog(d);
        self.load_space_emoji();
        self.load_space_icon();
    }

    /// Group DM `id`'s Group settings (`leave`: only its Leave group
    /// confirmation), with the people the add field suggests.
    pub fn open_group_settings(&mut self, id: &str, leave: bool) {
        let Some(live) = &self.live else { return };
        let Some(ip) = live.group_settings(id, leave) else {
            return;
        };
        live.load_people();
        let mut d = Dialog::manage(ip);
        if leave {
            d.button = Some(Part::Cancel);
        }
        self.open_dialog(d);
    }

    /// Channel `id`'s settings (its menu's, Browse's Manage, or a new
    /// private channel's); a private channel's members load.
    pub fn open_channel_settings(&mut self, id: &str) {
        let Some(live) = &self.live else { return };
        let Some(ip) = live.channel_settings(id) else {
            return;
        };
        if let Some(c) = ip.channel().filter(|c| c.private) {
            live.admin(AdminOperation::LoadMembers {
                space: ip.space.clone(),
                channel: Some(c.id.clone()),
            });
        }
        let category = live.channel_category(id);
        let categories = live.categories();
        let mut d = Dialog::manage(ip);
        if let Some(Manage::Channel(c)) =
            d.inviting.as_deref_mut().and_then(|ip| ip.manage.as_mut())
        {
            c.category = category.clone();
        }
        d.categories = categories;
        d.category_choice = category;
        self.open_dialog(d);
    }

    /// After a save: the rail, sidebar and header show the new name and
    /// privacy.
    pub(crate) fn settings_saved(&mut self, answer: &Answer) {
        match answer {
            Answer::SpaceSaved(space) => {
                if let Some(i) = self.ids.spaces.iter().position(|id| *id == space.id)
                    && let Some(s) = self.c.spaces.get_mut(i)
                {
                    s.name = space.name.clone();
                }
            }
            Answer::ChannelSaved(channel) => {
                if let Some(i) = self.ids.channels.iter().position(|id| *id == channel.id)
                    && let Some(c) = self.c.channels.get_mut(i)
                {
                    c.name = channel.name.clone();
                    c.private = channel.private;
                }
            }
            _ => return,
        }
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.dirty.header = true;
        self.dirty.composer = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caper_client::model::{Channel, Space};

    fn member(id: &str, username: &str, owner: bool) -> Member {
        serde_json::from_value(serde_json::json!({
            "id": id, "username": username, "displayName": username.to_uppercase(), "owner": owner,
        }))
        .unwrap()
    }

    fn base() -> InvitePeople {
        InvitePeople::new(
            "s1".into(),
            "Studio".into(),
            None,
            vec![("c1".into(), "general".into())],
            "https://caper.chat/invite/".into(),
            vec![member("u0", "owner", true), member("u1", "maya", false)],
        )
    }

    fn typed(d: &mut Dialog, text: &str) {
        let ip = d.inviting.as_mut().unwrap();
        ip.numbers[NAME as usize].text = crate::gfx::wide(text);
        ip.numbers[NAME as usize].caret = text.encode_utf16().count();
        d.settings_name_changed();
    }

    #[test]
    fn a_channel_s_name_and_privacy_save_together_and_stay_open() {
        let ip = base().channel_settings("c9".into(), "design", false, "u0".into());
        let mut d = Dialog::manage(ip);
        assert_eq!(d.title(), "Channel settings");
        assert!(!d.unsaved() && !d.save_bar() && !d.members_shown());
        // The channel's members are its own; the space's are whom to grant.
        let c = d.settings_channel().unwrap();
        assert_eq!(c.space_members.len(), 2);
        assert!(d.inviting.as_ref().unwrap().members.is_empty());
        // Typed as on web: normalized, the trailing dash kept until saved.
        typed(&mut d, "Brand Refresh ");
        assert_eq!(d.name_text(), "brand-refresh-");
        assert!(d.save_bar());
        d.private = true;
        // Reset goes back to what's saved.
        d.manage_activate(Part::Reset);
        assert!(!d.unsaved() && !d.private);
        assert_eq!(d.name_text(), "design");
        // Saving checks the name first, as web's form does.
        typed(&mut d, "-");
        assert!(d.manage_activate(Part::SaveChanges).is_none());
        assert!(d.inviting.as_ref().unwrap().name_error.is_some());
        typed(&mut d, "brand-");
        d.private = true;
        let sent = d.manage_activate(Part::SaveChanges);
        assert!(matches!(
            sent,
            Some(AdminOperation::UpdateChannel { ref name, private: true, .. }) if name == "brand"
        ));
        assert!(d.busy);
        // Saved private: the dialog stays, on the saved channel, and who
        // has access starts loading.
        let saved: Channel = serde_json::from_value(serde_json::json!({
            "id": "c9", "spaceId": "s1", "name": "brand", "private": true, "joined": true,
        }))
        .unwrap();
        d.manage_answer(Answer::ChannelSaved(saved));
        assert!(!d.busy && !d.unsaved() && d.private);
        assert_eq!(d.name_text(), "brand");
        assert!(d.members_shown() && d.members_loading());
        assert_eq!(d.loading_text(), "Loading members\u{2026}");
        // Its members arrive; an invitation for another channel doesn't land.
        d.manage_answer(Answer::Members {
            channel: "c9".into(),
            members: vec![member("u1", "maya", false)],
            invitations: Vec::new(),
        });
        assert!(!d.members_loading());
        assert_eq!(d.member_name(0), "MAYA @maya");
        d.manage_answer(Answer::ChannelInvited {
            channel: "c8".into(),
            member: member("u2", "sam", false),
        });
        assert!(d.inviting.as_ref().unwrap().invitations.is_empty());
        typed_field(&mut d, "maya");
        assert_eq!(d.invite_submit(), None);
        assert_eq!(
            d.error.as_deref(),
            Some("This person already has access to this channel.")
        );
        d.manage_answer(Answer::ChannelInvited {
            channel: "c9".into(),
            member: member("u2", "sam", false),
        });
        assert_eq!(d.invitee_name(0), "SAM @sam \u{b7} Invited");
    }

    #[test]
    fn removing_a_member_is_confirmed_in_web_s_words_and_says_why_it_failed() {
        let mut d = Dialog::manage(base().manage_space());
        d.inviting.as_mut().unwrap().removing = Some("u1".into());
        assert!(d.confirming());
        assert_eq!(d.title(), "Remove MAYA?");
        assert_eq!(
            d.invite_line(crate::invite_people::REMOVAL),
            "They\u{2019}ll lose access to Studio and its channels and can\u{2019}t rejoin with an invite link. You can invite them again by username later."
        );
        assert_eq!(d.primary_label(), "Remove");
        // While it's removing, Escape doesn't close it; a failure shows in it.
        d.busy = true;
        assert_eq!(d.primary_label(), "Removing\u{2026}");
        d.invite_back();
        assert!(d.confirming());
        assert!(d.manage_failed("Member not found."));
        assert!(!d.busy && d.confirming());
        assert_eq!(d.error.as_deref(), Some("Member not found."));
        // Removed: the confirmation closes on the settings, without the row.
        d.busy = true;
        d.manage_answer(Answer::SpaceRemoved("u1".into()));
        assert!(!d.busy && !d.confirming());
        assert_eq!(
            (d.member_name(0).as_str(), d.member_name(1).as_str()),
            ("OWNER @owner \u{b7} Owner", "")
        );
        // A channel's is worded for the channel.
        let ip = base().channel_settings("c9".into(), "design", true, "u0".into());
        let mut d = Dialog::manage(ip);
        d.manage_answer(Answer::Members {
            channel: "c9".into(),
            members: vec![member("u1", "maya", false)],
            invitations: Vec::new(),
        });
        d.inviting.as_mut().unwrap().removing = Some("u1".into());
        assert_eq!(d.title(), "Remove MAYA from #design?");
        d.busy = true;
        d.manage_answer(Answer::ChannelRemoved {
            channel: "c9".into(),
            member: "u1".into(),
        });
        assert!(!d.busy && !d.confirming());
        assert!(d.inviting.as_ref().unwrap().members.is_empty());
    }

    #[test]
    fn deleting_is_confirmed_in_web_s_words_and_failures_stay_in_it() {
        let mut d = Dialog::manage(base().manage_space());
        assert_eq!(d.delete_label(), "Delete space");
        assert_eq!(
            d.invite_line(crate::invite_people::DANGER_NOTE),
            "Delete this space and all its channels for every member."
        );
        d.inviting.as_mut().unwrap().deleting = true;
        assert_eq!(
            (d.title().as_str(), d.primary_label()),
            ("Delete space", "Delete space")
        );
        assert_eq!(
            d.invite_line(crate::invite_people::DELETION),
            "Delete Studio for everyone? All its channels and their messages will disappear from the space. This cannot be undone."
        );
        d.busy = true;
        assert_eq!(d.primary_label(), "Deleting\u{2026}");
        assert!(d.manage_failed("resource not found"));
        assert!(!d.busy && d.confirming());
        // Escape goes back to the settings.
        d.invite_back();
        assert!(!d.confirming() && d.error.is_none());
        let ip = base().channel_settings("c9".into(), "design", false, "u0".into());
        let mut d = Dialog::manage(ip);
        d.inviting.as_mut().unwrap().deleting = true;
        assert_eq!(d.title(), "Delete channel");
        assert_eq!(
            d.invite_line(crate::invite_people::DELETION),
            "Delete #design for everyone? This channel and its messages will disappear from the space. This cannot be undone."
        );
    }

    fn typed_field(d: &mut Dialog, text: &str) {
        d.field.text = crate::gfx::wide(text);
    }

    #[test]
    fn the_space_s_name_saves_alone_and_failures_say_why_by_it() {
        let mut d = Dialog::manage(base().manage_space());
        assert_eq!(
            (d.title().as_str(), d.note().as_str()),
            ("Manage space", "")
        );
        assert_eq!(d.invite_heading(crate::invite_people::BY_NAME), "Members");
        assert_eq!(d.member_name(0), "OWNER @owner \u{b7} Owner");
        assert!(!d.can_save_name() && !d.save_bar());
        // Only surrounding spaces typed: nothing to save.
        typed(&mut d, " Studio ");
        assert!(!d.can_save_name() && d.unsaved());
        typed(&mut d, "  Studio B ");
        assert!(d.can_save_name());
        // Sent trimmed, as web sends it.
        let sent = d.manage_activate(Part::SaveName);
        assert!(matches!(
            sent,
            Some(AdminOperation::UpdateSpace { ref name, .. }) if name == "Studio B"
        ));
        assert!(d.manage_failed("space name taken"));
        assert!(!d.busy);
        assert_eq!(
            d.inviting.as_ref().unwrap().name_error.as_deref(),
            Some("space name taken")
        );
        // Editing the name clears it.
        typed(&mut d, "Studio C");
        assert!(d.inviting.as_ref().unwrap().name_error.is_none());
        let saved: Space = serde_json::from_value(serde_json::json!({
            "id": "s1", "name": "Studio C", "ownerId": "u0",
        }))
        .unwrap();
        d.manage_answer(Answer::SpaceSaved(saved));
        assert!(!d.unsaved());
        assert_eq!(d.space_name, "Studio C");
        // Another failure while nothing of the dialog's is in flight isn't
        // the dialog's.
        assert!(!d.manage_failed("other"));
    }
}
