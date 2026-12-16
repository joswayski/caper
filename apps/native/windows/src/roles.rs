//! Space roles and permissions (docs/media.md, "Space permissions"), drawn
//! like the other cards over the conversation and opened from Space
//! settings and Channel settings (`space_settings`):
//!
//! - **Roles**: highest first with a color dot and member count; create
//!   from a template (Admin, Moderator, Read-only admin) or blank; edit a
//!   role's name, color and permission toggles (grouped Space and
//!   Channels); move up or down; delete with a confirmation. Roles at or
//!   above your highest role are shown read-only, and toggles for bits you
//!   don't hold are disabled;
//! - a member's **Roles**: a check per role you can give or take away;
//! - the **Audit log**: newest first, each entry's changes on a click, and
//!   Load more;
//! - a channel's **Permissions**: overwrites for `@everyone`, roles and
//!   members, each channel bit Deny, Inherit or Allow, Make read-only.
//!
//! What shows follows the bits the API sends (`caper_client::permissions`),
//! never a resolution of its own; `Live::roles` sends the requests.
use crate::composer::{Composer, LINE};
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::RolesUpdate;
use crate::overlay::{
    Dialog, FIELD_PAD_X, Kind, Part, Rect, Tone, draw_button, height, layout, width,
};
use crate::space_settings::Manage;
use crate::{App, EV_FOCUS, EV_ROWS, EV_SCREEN};
use caper_client::model::{AuditEntry, Member, Overwrite, OverwriteKind, Role, SpaceDetail};
use caper_client::permissions::{self, Permission, Scope, Setting};
use caper_client::worker::RolesOperation;
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::Result;

// `Part::Roles` slots. Space settings' and Channel settings' openers:
pub const ENTRY_ROLES: u16 = 0;
pub const ENTRY_AUDIT: u16 = 1;
pub const ENTRY_PERMISSIONS: u16 = 2;
/// Space settings' member `k`'s Roles.
pub const ENTRY_MEMBER: u16 = 1_000;
pub const MEMBER_LIMIT: usize = 900;
// The card's own.
const BACK: u16 = 10;
const TEMPLATE_PREV: u16 = 11;
const TEMPLATE: u16 = 12;
const TEMPLATE_NEXT: u16 = 13;
const CREATE: u16 = 14;
const NOTE: u16 = 15;
const NAME_LABEL: u16 = 16;
const COLOR_LABEL: u16 = 17;
const COLOR_NONE: u16 = 18;
const SPACE_HEAD: u16 = 19;
const CHANNEL_HEAD: u16 = 20;
const READ_ONLY_NOTE: u16 = 21;
const DELETE: u16 = 22;
const READ_ONLY: u16 = 23;
const ADD_PREV: u16 = 24;
const ADD_CHOICE: u16 = 25;
const ADD_NEXT: u16 = 26;
const ADD: u16 = 27;
/// Loading, empty, or nothing to give.
const STATUS: u16 = 28;
const MORE: u16 = 29;
const FILTER_PREV: u16 = 30;
const FILTER: u16 = 31;
const FILTER_NEXT: u16 = 32;
const CH_FILTER_PREV: u16 = 33;
const CH_FILTER: u16 = 34;
const CH_FILTER_NEXT: u16 = 35;
const COLOR_CUSTOM: u16 = 36;
/// Swatch `i` (`permissions::SWATCHES`).
const SWATCH: u16 = 40;
/// Role `k`'s row: `ROW + 4k + ROW_*`.
const ROW: u16 = 2_000;
const ROW_NAME: u16 = 0;
const ROW_OPEN: u16 = 1;
const ROW_UP: u16 = 2;
const ROW_DOWN: u16 = 3;
const ROLE_LIMIT: usize = 250;
/// Permission toggle `k` in `perms()`'s order.
const PERM: u16 = 3_000;
/// Assignable role `k`'s check.
const ASSIGN: u16 = 3_200;
/// Overwrite `o`'s setting `s` for channel bit `b`: `OVERWRITE + 40o + 4b + s`.
const OVERWRITE: u16 = 4_000;
const OVERWRITE_NAME: u16 = 8_000;
const OVERWRITE_REMOVE: u16 = 8_200;
/// Overwrite `o`'s label for bit `b`: `OVERWRITE_LABEL + 10o + b`.
const OVERWRITE_LABEL: u16 = 8_400;
const OVERWRITE_LIMIT: usize = 100;
/// Audit entry `k`, and its change `c`: `AUDIT_CHANGE + 32k + c`.
const AUDIT: u16 = 10_000;
const AUDIT_CHANGE: u16 = 12_000;
const AUDIT_LIMIT: usize = 1_000;
const CHANGE_LIMIT: usize = 32;

const PAD: f32 = 20.0;
const BUTTON_H: f32 = 36.0;
const CONTROL_H: f32 = 38.0;
const STEP: f32 = 32.0;
const ROW_H: f32 = 44.0;
const TOGGLE_W: f32 = 64.0;
const CHECK: f32 = 18.0;

/// What the card shows.
#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    Roles,
    /// One role's editor (read-only when it outranks you).
    Edit(String),
    /// "Delete {role}?".
    Confirm(String),
    /// A member's roles.
    Member,
    Audit,
    /// A channel's overwrites, by channel id.
    Permissions(String),
}

pub struct View {
    pub mode: Mode,
    detail: Box<SpaceDetail>,
    me: String,
    rank: i64,
    /// The member whose roles show (`Mode::Member`).
    member: Option<Member>,
    /// The chosen template: 0 is a blank role.
    template: usize,
    /// The editor's color and permissions (the dialog's field holds the
    /// name).
    color: Option<u32>,
    color_picker: Option<Receiver<Option<[u8; 3]>>>,
    bits: u64,
    busy: bool,
    audit: Vec<AuditEntry>,
    audit_next: Option<String>,
    audit_loading: bool,
    audit_loaded: bool,
    audit_filter: usize,
    audit_channel: usize,
    expanded: HashSet<String>,
    overwrites: Option<Vec<Overwrite>>,
    /// Roles and members added here but not saved yet.
    added: Vec<Overwrite>,
    choice: usize,
    pub focus: Part,
    /// The settings it was opened from, shown again on Close.
    back: Option<Box<Dialog>>,
}

impl View {
    fn new(mode: Mode, detail: SpaceDetail, me: String, rank: i64) -> Self {
        Self {
            mode,
            detail: Box::new(detail),
            me,
            rank,
            member: None,
            template: 0,
            color: None,
            color_picker: None,
            bits: 0,
            busy: false,
            audit: Vec::new(),
            audit_next: None,
            audit_loading: false,
            audit_loaded: false,
            audit_filter: 0,
            audit_channel: 0,
            expanded: HashSet::new(),
            overwrites: None,
            added: Vec::new(),
            choice: 0,
            focus: Part::Close,
            back: None,
        }
    }

    fn me(&self) -> Option<&str> {
        Some(self.me.as_str()).filter(|me| !me.is_empty())
    }

    fn can(&self, flags: u64) -> bool {
        self.detail.can(self.me(), flags)
    }

    /// Your space bits: a toggle for a bit you don't hold is disabled.
    fn held(&self) -> u64 {
        if self.detail.space.demo {
            0
        } else {
            self.detail.space.bits(self.me())
        }
    }

    fn roles(&self) -> impl Iterator<Item = &Role> {
        self.detail.roles.iter().take(ROLE_LIMIT)
    }

    fn editing(&self) -> Option<&Role> {
        match &self.mode {
            Mode::Edit(id) | Mode::Confirm(id) => self.detail.role(id),
            _ => None,
        }
    }

    fn editable(&self, role: &Role) -> bool {
        self.detail.can_edit_role(role, self.me(), self.rank)
    }

    fn assignable(&self) -> Vec<&Role> {
        let mut roles = self.detail.assignable_roles(self.me(), self.rank);
        roles.truncate(ROLE_LIMIT);
        roles
    }

    /// The channel's overwrites as listed: `@everyone`, roles, members.
    fn listed(&self) -> Vec<Overwrite> {
        let mut all = self.overwrites.clone().unwrap_or_default();
        all.extend(self.added.iter().cloned());
        let mut list = self.detail.ordered_overwrites(&all);
        list.truncate(OVERWRITE_LIMIT);
        list
    }

    /// Roles and members with no overwrite yet, to add.
    fn candidates(&self) -> Vec<Overwrite> {
        let listed = self.listed();
        let mut out: Vec<Overwrite> = self
            .detail
            .roles
            .iter()
            .filter(|role| !role.everyone)
            .map(|role| (OverwriteKind::Role, role.id.clone(), role.name.clone()))
            .chain(
                self.detail
                    .members
                    .iter()
                    .filter(|m| !m.owner)
                    .map(|m| (OverwriteKind::Member, m.id.clone(), m.display_name.clone())),
            )
            .filter(|(kind, id, _)| !listed.iter().any(|o| o.kind == *kind && o.id == *id))
            .map(|(kind, id, name)| Overwrite {
                kind,
                id,
                allow: 0,
                deny: 0,
                name,
            })
            .collect();
        out.truncate(200);
        out
    }

    /// Role `k`'s new order after a move up or down, when it can move.
    fn moved(&self, k: usize, up: bool) -> Option<Vec<String>> {
        let role = self.detail.roles.get(k)?;
        if role.everyone || !self.editable(role) {
            return None;
        }
        let ordered: Vec<&Role> = self.detail.roles.iter().filter(|r| !r.everyone).collect();
        let at = ordered.iter().position(|r| r.id == role.id)?;
        // Roles at or above your rank keep their places.
        let other = if up {
            at.checked_sub(1)
                .filter(|above| ordered[*above].position < self.rank)?
        } else {
            Some(at + 1).filter(|below| *below < ordered.len())?
        };
        let mut order: Vec<String> = ordered.iter().map(|r| r.id.clone()).collect();
        order.swap(at, other);
        Some(order)
    }

    /// The space as it now reads; an editor whose role is gone closes.
    fn refresh(&mut self, detail: SpaceDetail, rank: i64) {
        *self.detail = detail;
        self.rank = rank;
        if let Some(member) = &mut self.member
            && let Some(fresh) = self.detail.members.iter().find(|m| m.id == member.id)
        {
            *member = fresh.clone();
        }
        let gone = matches!(&self.mode, Mode::Edit(id) | Mode::Confirm(id)
            if self.detail.role(id).is_none());
        if gone {
            self.mode = Mode::Roles;
        }
    }
}

/// Every role permission, Space's then Channels', in the shared order.
fn perms() -> Vec<&'static Permission> {
    permissions::in_scope(Scope::Space)
        .chain(permissions::in_scope(Scope::Channel))
        .collect()
}

/// Opens role `id`'s editor on its saved name, color and bits.
fn start_edit(v: &mut View, field: &mut Composer, id: &str) {
    let Some(role) = v.detail.role(id).cloned() else {
        return;
    };
    v.mode = Mode::Edit(role.id.clone());
    v.color = role.color;
    v.bits = role.permissions;
    field.set_text(role.name.encode_utf16().collect());
    field.end();
    field.focused = false;
}

/// Whether a slot is text rather than a button (for drawing and UIA).
pub fn is_text(k: u16) -> bool {
    matches!(
        k,
        TEMPLATE
            | NOTE
            | NAME_LABEL
            | COLOR_LABEL
            | SPACE_HEAD
            | CHANNEL_HEAD
            | READ_ONLY_NOTE
            | ADD_CHOICE
            | STATUS
            | FILTER
            | CH_FILTER
    ) || ((ROW..PERM).contains(&k) && (k - ROW) % 4 == ROW_NAME)
        || (OVERWRITE_NAME..OVERWRITE_REMOVE).contains(&k)
        || (OVERWRITE_LABEL..AUDIT).contains(&k)
        || k >= AUDIT_CHANGE
}

/// An opener's label in Space settings or Channel settings.
pub fn entry_label(k: u16) -> &'static str {
    match k {
        ENTRY_AUDIT => "Audit log",
        ENTRY_PERMISSIONS => "Permissions",
        _ => "Roles",
    }
}

fn in_body(p: Part) -> bool {
    !matches!(p, Part::Title | Part::Close | Part::Roles(BACK))
}

impl Dialog {
    fn roles_view(&self) -> &View {
        self.roles.as_ref().unwrap()
    }

    /// Whether member `m` of Space settings has Roles: someone below you,
    /// when you can give roles.
    pub(crate) fn member_roles_offered(&self, m: &Member) -> bool {
        let Some(ip) = self.inviting.as_deref() else {
            return false;
        };
        matches!(ip.manage, Some(Manage::Space))
            && ip.detail.as_ref().is_some_and(|d| {
                d.member_rank(m) < ip.rank
                    && !d.assignable_roles(Some(ip.me.as_str()), ip.rank).is_empty()
            })
    }

    /// Space settings' Roles and Audit log, or Channel settings'
    /// Permissions, from `y`.
    pub(crate) fn relayout_roles_entry(
        &self,
        g: &Gfx,
        inner: f32,
        mut y: f32,
        parts: &mut Vec<(Part, Rect)>,
    ) -> Result<f32> {
        let shown: Vec<u16> = match self.managing() {
            Some(Manage::Space) => std::iter::once(ENTRY_ROLES)
                .chain(self.may(permissions::VIEW_AUDIT_LOG).then_some(ENTRY_AUDIT))
                .collect(),
            Some(Manage::Channel(_))
                if self.may(permissions::VIEW_SETTINGS | permissions::MANAGE_ROLES) =>
            {
                vec![ENTRY_PERMISSIONS]
            }
            _ => Vec::new(),
        };
        if shown.is_empty() {
            return Ok(y);
        }
        let mut x = 0.0;
        for k in shown {
            let bw = width(&layout(g, entry_label(k), &g.formats.button, 1e6)?) + 24.0;
            parts.push((Part::Roles(k), (x, y, bw.min(inner), BUTTON_H)));
            x += bw + 8.0;
        }
        y += BUTTON_H + 22.0;
        Ok(y)
    }

    /// A part's text: what it draws and what screen readers hear.
    pub fn roles_name(&self, p: Part) -> String {
        let Some(v) = self.roles.as_deref() else {
            // Space settings' and Channel settings' openers.
            return match p {
                Part::Roles(k) if k >= ENTRY_MEMBER => self
                    .inviting
                    .as_deref()
                    .and_then(|ip| ip.members.get(usize::from(k - ENTRY_MEMBER)))
                    .map_or_else(
                        || "Roles".into(),
                        |m| format!("Roles for {}", m.display_name),
                    ),
                Part::Roles(k) => entry_label(k).into(),
                _ => String::new(),
            };
        };
        let busy = v.busy;
        match p {
            Part::Title => match &v.mode {
                Mode::Roles => "Roles".into(),
                Mode::Edit(_) => v.editing().map_or_else(String::new, |role| {
                    if v.editable(role) {
                        format!("Edit {}", role.name)
                    } else {
                        role.name.clone()
                    }
                }),
                Mode::Confirm(_) => v
                    .editing()
                    .map_or_else(String::new, |role| format!("Delete {}?", role.name)),
                Mode::Member => v.member.as_ref().map_or_else(
                    || "Roles".into(),
                    |m| format!("Roles for {}", m.display_name),
                ),
                Mode::Audit => "Audit log".into(),
                Mode::Permissions(channel) => v
                    .detail
                    .channels
                    .iter()
                    .find(|c| c.id == *channel)
                    .map_or_else(
                        || "Permissions".into(),
                        |c| format!("Permissions for #{}", c.name),
                    ),
            },
            Part::Note => permissions::DELETE_ROLE_NOTE.into(),
            Part::Close => "Close".into(),
            Part::Cancel => "Cancel".into(),
            Part::Primary => match (&v.mode, busy) {
                (Mode::Confirm(_), false) => "Delete role".into(),
                (Mode::Confirm(_), true) => "Deleting\u{2026}".into(),
                (_, false) => "Save role".into(),
                (_, true) => "Saving\u{2026}".into(),
            },
            Part::Error => self.error.clone().unwrap_or_default(),
            Part::Field => "Role name".into(),
            Part::Roles(k) => self.roles_slot_name(v, k),
            _ => String::new(),
        }
    }

    fn roles_slot_name(&self, v: &View, k: u16) -> String {
        let templates = &permissions::catalog().templates;
        match k {
            BACK => "Back to roles".into(),
            TEMPLATE_PREV => "Previous template".into(),
            TEMPLATE => v
                .template
                .checked_sub(1)
                .and_then(|i| templates.get(i))
                .map_or_else(|| "Blank role".into(), |t| t.name.clone()),
            TEMPLATE_NEXT => "Next template".into(),
            CREATE if v.busy => "Creating\u{2026}".into(),
            CREATE => "Create role".into(),
            NOTE => match &v.mode {
                Mode::Permissions(_) => permissions::OVERWRITES_NOTE.into(),
                _ => permissions::ROLES_NOTE.into(),
            },
            NAME_LABEL => "Role name".into(),
            COLOR_LABEL => "Color".into(),
            COLOR_NONE if v.color.is_none() => "No color, selected".into(),
            COLOR_NONE => "No color".into(),
            COLOR_CUSTOM => match v.color {
                Some(c) if !permissions::SWATCHES.contains(&c) => {
                    format!("Custom color {}, selected", permissions::hex(c))
                }
                _ => "Custom color".into(),
            },
            SPACE_HEAD => "Space".into(),
            CHANNEL_HEAD => "Channels".into(),
            READ_ONLY_NOTE => "You can only change roles below your highest role.".into(),
            DELETE => "Delete role".into(),
            READ_ONLY => "Make read-only".into(),
            ADD_PREV => "Previous role or member".into(),
            ADD_CHOICE => v
                .candidates()
                .get(v.choice)
                .map_or_else(String::new, |o| match o.kind {
                    OverwriteKind::Role => format!("@{}", o.name),
                    OverwriteKind::Member => o.name.clone(),
                }),
            ADD_NEXT => "Next role or member".into(),
            ADD => "Add".into(),
            STATUS => match &v.mode {
                Mode::Audit if v.audit_loading => "Loading the audit log\u{2026}".into(),
                Mode::Audit if v.audit_loaded => {
                    if v.audit_filter > 0 || v.audit_channel > 0 {
                        "No matching events.".into()
                    } else {
                        "No changes yet.".into()
                    }
                }
                Mode::Permissions(_) => "Loading permissions\u{2026}".into(),
                Mode::Member => "There are no roles below your highest role to give.".into(),
                _ => String::new(),
            },
            MORE if v.audit_loading => "Loading\u{2026}".into(),
            MORE => "Load more".into(),
            FILTER_PREV => "Previous event filter".into(),
            FILTER => permissions::AUDIT_CATEGORIES
                .get(v.audit_filter)
                .map_or("All events", |(_, label)| *label)
                .into(),
            FILTER_NEXT => "Next event filter".into(),
            CH_FILTER_PREV => "Previous channel filter".into(),
            CH_FILTER => v
                .audit_channel
                .checked_sub(1)
                .and_then(|i| v.detail.channels.get(i))
                .map_or_else(|| "All channels".into(), |ch| format!("#{}", ch.name)),
            CH_FILTER_NEXT => "Next channel filter".into(),
            k if (SWATCH..SWATCH + 8).contains(&k) => {
                let color = permissions::SWATCHES[usize::from(k - SWATCH)];
                let selected = if v.color == Some(color) {
                    ", selected"
                } else {
                    ""
                };
                format!("Color {}{selected}", permissions::hex(color))
            }
            k if (ROW..PERM).contains(&k) => {
                let Some(role) = v.roles().nth(usize::from((k - ROW) / 4)) else {
                    return String::new();
                };
                match (k - ROW) % 4 {
                    ROW_NAME => match role_count(&v.detail, role) {
                        Some(count) => format!("{} \u{b7} {count}", role.name),
                        None => role.name.clone(),
                    },
                    ROW_OPEN if v.editable(role) => "Edit".into(),
                    ROW_OPEN => "View".into(),
                    ROW_UP => format!("Move {} up", role.name),
                    _ => format!("Move {} down", role.name),
                }
            }
            k if (PERM..ASSIGN).contains(&k) => {
                perms()
                    .get(usize::from(k - PERM))
                    .map_or_else(String::new, |p| {
                        let on = if v.bits & p.flag() != 0 { "on" } else { "off" };
                        format!("{}, {on}", p.label)
                    })
            }
            k if (ASSIGN..OVERWRITE).contains(&k) => v
                .assignable()
                .get(usize::from(k - ASSIGN))
                .map_or_else(String::new, |role| {
                    let held = v
                        .member
                        .as_ref()
                        .is_some_and(|m| m.role_ids.contains(&role.id));
                    format!("{}, {}", role.name, if held { "on" } else { "off" })
                }),
            k if (OVERWRITE..OVERWRITE_NAME).contains(&k) => {
                let (o, b, s) = (
                    usize::from((k - OVERWRITE) / 40),
                    (k - OVERWRITE) % 40 / 4,
                    usize::from((k - OVERWRITE) % 4),
                );
                let (Some(item), Some(setting)) =
                    (v.listed().get(o).cloned(), Setting::ALL.get(s).copied())
                else {
                    return String::new();
                };
                let flag = 1u64 << b;
                let selected = if item.setting(flag) == setting {
                    ", selected"
                } else {
                    ""
                };
                format!(
                    "{}: {}{selected}",
                    permissions::label(flag),
                    setting.label()
                )
            }
            k if (OVERWRITE_NAME..OVERWRITE_REMOVE).contains(&k) => v
                .listed()
                .get(usize::from(k - OVERWRITE_NAME))
                .map_or_else(String::new, |o| match o.kind {
                    OverwriteKind::Role => o.name.clone(),
                    OverwriteKind::Member => format!("{} \u{b7} Member", o.name),
                }),
            k if (OVERWRITE_REMOVE..OVERWRITE_LABEL).contains(&k) => v
                .listed()
                .get(usize::from(k - OVERWRITE_REMOVE))
                .map_or_else(String::new, |o| format!("Remove {}", o.name)),
            k if (OVERWRITE_LABEL..AUDIT).contains(&k) => {
                permissions::label(1u64 << ((k - OVERWRITE_LABEL) % 10)).into()
            }
            k if (AUDIT..AUDIT_CHANGE).contains(&k) => v
                .audit
                .get(usize::from(k - AUDIT))
                .map_or_else(String::new, |e| {
                    format!(
                        "{}, {}",
                        permissions::audit_sentence(e),
                        permissions::audit_time(e)
                    )
                }),
            k if k >= AUDIT_CHANGE => {
                let (e, c) = (
                    usize::from((k - AUDIT_CHANGE) / 32),
                    usize::from((k - AUDIT_CHANGE) % 32),
                );
                v.audit
                    .get(e)
                    .and_then(|e| e.changes.get(c))
                    .map_or_else(String::new, permissions::change_line)
            }
            _ => String::new(),
        }
    }

    /// Whether `p` takes clicks and the keyboard.
    fn roles_button(&self, p: Part) -> bool {
        let v = self.roles_view();
        match p {
            Part::Close | Part::Cancel | Part::Primary => true,
            Part::Field => v
                .editing()
                .is_some_and(|role| v.editable(role) && !role.everyone),
            Part::Roles(k) => !is_text(k),
            _ => false,
        }
    }

    pub fn roles_enabled(&self, p: Part) -> bool {
        let Some(v) = self.roles.as_deref() else {
            // Space settings' openers.
            return matches!(p, Part::Roles(_)) && !self.busy;
        };
        if !self.roles_button(p) || self.part_rect(p).is_none() {
            return false;
        }
        let held = v.held();
        let editable = v.editing().is_some_and(|role| v.editable(role));
        let manage = v.can(permissions::MANAGE_ROLES);
        match p {
            Part::Close | Part::Cancel | Part::Field => true,
            Part::Primary => !v.busy,
            Part::Roles(k) => match k {
                BACK | TEMPLATE_PREV | TEMPLATE_NEXT => true,
                CREATE | DELETE => !v.busy,
                COLOR_NONE => editable,
                COLOR_CUSTOM => editable && v.color_picker.is_none(),
                READ_ONLY => {
                    manage
                        && !v.busy
                        && held & permissions::SEND_MESSAGES != 0
                        && v.listed()
                            .first()
                            .is_some_and(|o| o.setting(permissions::SEND_MESSAGES) != Setting::Deny)
                }
                ADD_PREV | ADD_NEXT | ADD => manage && !v.candidates().is_empty(),
                MORE | FILTER_PREV | FILTER_NEXT | CH_FILTER_PREV | CH_FILTER_NEXT => {
                    !v.audit_loading
                }
                k if (SWATCH..SWATCH + 8).contains(&k) => editable,
                k if (ROW..PERM).contains(&k) => {
                    let row = usize::from((k - ROW) / 4);
                    match (k - ROW) % 4 {
                        ROW_UP => !v.busy && v.moved(row, true).is_some(),
                        ROW_DOWN => !v.busy && v.moved(row, false).is_some(),
                        _ => true,
                    }
                }
                k if (PERM..ASSIGN).contains(&k) => {
                    editable
                        && !v.busy
                        && perms()
                            .get(usize::from(k - PERM))
                            .is_some_and(|p| held & p.flag() != 0)
                }
                k if (ASSIGN..OVERWRITE).contains(&k) => !v.busy,
                k if (OVERWRITE..OVERWRITE_NAME).contains(&k) => {
                    manage && !v.busy && held & (1u64 << ((k - OVERWRITE) % 40 / 4)) != 0
                }
                k if (OVERWRITE_REMOVE..OVERWRITE_LABEL).contains(&k) => manage && !v.busy,
                k if (AUDIT..AUDIT_CHANGE).contains(&k) => v
                    .audit
                    .get(usize::from(k - AUDIT))
                    .is_some_and(|e| !e.changes.is_empty()),
                _ => true,
            },
            _ => false,
        }
    }

    pub fn roles_hit(&self, x: f32, y: f32) -> Option<Part> {
        let inside = |(rx, ry, rw, rh): Rect| x >= rx && x < rx + rw && y >= ry && y < ry + rh;
        self.parts
            .iter()
            .find(|(p, r)| {
                self.roles_button(*p) && inside(*r) && (!in_body(*p) || inside(self.body))
            })
            .map(|(p, _)| *p)
    }

    /// Moves the keyboard focus to `p`, scrolling it into view.
    pub fn roles_focus(&mut self, p: Part) {
        if !self.roles_button(p) || self.part_rect(p).is_none() {
            return;
        }
        if let Some(v) = &mut self.roles {
            v.focus = p;
        }
        if in_body(p)
            && let Some((_, y, _, h)) = self.part_rect(p)
        {
            if y < self.body.1 {
                self.scroll -= self.body.1 - y;
            } else if y + h > self.body.1 + self.body.3 {
                self.scroll += y + h - self.body.1 - self.body.3;
            }
        }
    }

    pub fn relayout_roles(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        let cw = (w - 32.0).clamp(300.0, 560.0);
        let inner = cw - 2.0 * PAD;
        let v = self.roles_view();
        let mode = v.mode.clone();
        let text_h = |s: &str, format: &IDWriteTextFormat, tw: f32| -> Result<f32> {
            Ok(height(&layout(g, s, format, tw.max(1.0))?))
        };
        let button_w =
            |s: &str| -> Result<f32> { Ok(width(&layout(g, s, &g.formats.button, 1e6)?) + 24.0) };
        let mut parts: Vec<(Part, Rect)> = Vec::new();
        let mut x0 = 0.0;
        if matches!(mode, Mode::Edit(_)) {
            parts.push((Part::Roles(BACK), (0.0, -2.0, STEP, STEP)));
            x0 = STEP + 8.0;
        }
        let closable = !matches!(mode, Mode::Confirm(_));
        let close_w = if closable { 40.0 } else { 0.0 };
        let title_w = inner - x0 - close_w;
        let th = text_h(
            &self.roles_name(Part::Title),
            &g.formats.dialog_title,
            title_w,
        )?
        .max(28.0);
        parts.push((Part::Title, (x0, 0.0, title_w, th)));
        let mut y = th + 12.0;
        let body_top = y;
        let text = |parts: &mut Vec<(Part, Rect)>,
                    y: &mut f32,
                    k: u16,
                    format: &IDWriteTextFormat|
         -> Result<()> {
            let s = self.roles_slot_name(v, k);
            if s.is_empty() {
                return Ok(());
            }
            let sh = text_h(&s, format, inner)?;
            parts.push((Part::Roles(k), (0.0, *y, inner, sh)));
            *y += sh + 8.0;
            Ok(())
        };
        let error = self.error.clone().filter(|e| !e.is_empty());
        let place_error = |parts: &mut Vec<(Part, Rect)>, y: &mut f32| -> Result<()> {
            if let Some(e) = &error {
                let eh = text_h(e, &g.formats.error, inner)?;
                parts.push((Part::Error, (0.0, *y, inner, eh)));
                *y += eh + 8.0;
            }
            Ok(())
        };
        match &mode {
            Mode::Roles => {
                text(&mut parts, &mut y, NOTE, &g.formats.direct_note)?;
                y += 4.0;
                if v.can(permissions::MANAGE_ROLES) {
                    let create = button_w("Creating\u{2026}")?.max(112.0);
                    let tw = (inner - 2.0 * STEP - 16.0 - create - 8.0).max(80.0);
                    parts.push((Part::Roles(TEMPLATE_PREV), (0.0, y, STEP, BUTTON_H)));
                    parts.push((Part::Roles(TEMPLATE), (STEP + 8.0, y, tw, BUTTON_H)));
                    parts.push((
                        Part::Roles(TEMPLATE_NEXT),
                        (STEP + 16.0 + tw, y, STEP, BUTTON_H),
                    ));
                    parts.push((Part::Roles(CREATE), (inner - create, y, create, BUTTON_H)));
                    y += BUTTON_H + 12.0;
                }
                place_error(&mut parts, &mut y)?;
                let open_w = button_w("View")?.max(button_w("Edit")?);
                for (k, role) in v.roles().enumerate() {
                    let base = ROW + 4 * k as u16;
                    let by = y + (ROW_H - 30.0) / 2.0;
                    let mut right = inner - open_w;
                    parts.push((Part::Roles(base + ROW_OPEN), (right, by, open_w, 30.0)));
                    if v.editable(role) && !role.everyone {
                        right -= 36.0;
                        parts.push((Part::Roles(base + ROW_DOWN), (right, by, 30.0, 30.0)));
                        right -= 36.0;
                        parts.push((Part::Roles(base + ROW_UP), (right, by, 30.0, 30.0)));
                    }
                    parts.push((Part::Roles(base + ROW_NAME), (0.0, y, right - 8.0, ROW_H)));
                    y += ROW_H;
                }
            }
            Mode::Edit(_) => {
                let role = v.editing().cloned();
                if let Some(role) = role {
                    let editable = v.editable(&role);
                    if !role.everyone {
                        parts.push((Part::Roles(NAME_LABEL), (0.0, y, inner, 20.0)));
                        y += 24.0;
                        parts.push((Part::Field, (0.0, y, inner, CONTROL_H)));
                        y += CONTROL_H + 12.0;
                        parts.push((Part::Roles(COLOR_LABEL), (0.0, y, inner, 20.0)));
                        y += 24.0;
                        let mut x = 0.0;
                        for i in 0..permissions::SWATCHES.len().min(8) as u16 {
                            parts.push((Part::Roles(SWATCH + i), (x, y, 28.0, 28.0)));
                            x += 34.0;
                        }
                        let nw = button_w("No color")?;
                        parts.push((Part::Roles(COLOR_NONE), (x, y, nw, 28.0)));
                        x += nw + 8.0;
                        let cw = button_w("Custom")?;
                        if x + cw > inner {
                            x = 0.0;
                            y += 34.0;
                        }
                        parts.push((Part::Roles(COLOR_CUSTOM), (x, y, cw, 28.0)));
                        y += 28.0 + 16.0;
                    }
                    let all = perms();
                    for (scope, head) in
                        [(Scope::Space, SPACE_HEAD), (Scope::Channel, CHANNEL_HEAD)]
                    {
                        text(&mut parts, &mut y, head, &g.formats.direct_name)?;
                        for (k, p) in all.iter().enumerate().filter(|(_, p)| p.scope == scope) {
                            let tw = inner - CHECK - 12.0;
                            let lh = text_h(&p.label, &g.formats.direct_name, tw)?;
                            let dh = text_h(&p.description, &g.formats.direct_note, tw)?;
                            let rh = (lh + dh + 14.0).max(36.0);
                            parts.push((Part::Roles(PERM + k as u16), (0.0, y, inner, rh)));
                            y += rh;
                        }
                        y += 10.0;
                    }
                    if !editable {
                        text(&mut parts, &mut y, READ_ONLY_NOTE, &g.formats.direct_note)?;
                    } else {
                        place_error(&mut parts, &mut y)?;
                        y += 4.0;
                        if !role.everyone {
                            let dw = button_w("Delete role")?;
                            parts.push((Part::Roles(DELETE), (0.0, y, dw, BUTTON_H)));
                        }
                        let pw = button_w("Saving\u{2026}")?.max(112.0);
                        parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
                        y += BUTTON_H;
                    }
                }
            }
            Mode::Confirm(_) => {
                let nh = text_h(permissions::DELETE_ROLE_NOTE, &g.formats.dialog_note, inner)?;
                parts.push((Part::Note, (0.0, y, inner, nh)));
                y += nh + 12.0;
                place_error(&mut parts, &mut y)?;
                y += 8.0;
                let pw = button_w("Deleting\u{2026}")?.max(112.0);
                let cw = button_w("Cancel")?;
                parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
                parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
                y += BUTTON_H;
            }
            Mode::Member => {
                text(&mut parts, &mut y, NOTE, &g.formats.direct_note)?;
                place_error(&mut parts, &mut y)?;
                let assignable = v.assignable();
                if assignable.is_empty() {
                    text(&mut parts, &mut y, STATUS, &g.formats.direct_note)?;
                }
                for k in 0..assignable.len() {
                    parts.push((Part::Roles(ASSIGN + k as u16), (0.0, y, inner, 40.0)));
                    y += 40.0;
                }
            }
            Mode::Audit => {
                let half = if v.detail.channels.is_empty() {
                    inner
                } else {
                    (inner - 8.0) / 2.0
                };
                let fw = (half - 2.0 * (STEP + 6.0)).max(60.0);
                parts.push((Part::Roles(FILTER_PREV), (0.0, y, STEP, BUTTON_H)));
                parts.push((Part::Roles(FILTER), (STEP + 6.0, y, fw, BUTTON_H)));
                parts.push((
                    Part::Roles(FILTER_NEXT),
                    (STEP + 6.0 + fw + 6.0, y, STEP, BUTTON_H),
                ));
                if !v.detail.channels.is_empty() {
                    let ox = half + 8.0;
                    parts.push((Part::Roles(CH_FILTER_PREV), (ox, y, STEP, BUTTON_H)));
                    parts.push((Part::Roles(CH_FILTER), (ox + STEP + 6.0, y, fw, BUTTON_H)));
                    parts.push((
                        Part::Roles(CH_FILTER_NEXT),
                        (ox + STEP + 6.0 + fw + 6.0, y, STEP, BUTTON_H),
                    ));
                }
                y += BUTTON_H + 10.0;
                place_error(&mut parts, &mut y)?;
                if v.audit.is_empty() {
                    text(&mut parts, &mut y, STATUS, &g.formats.direct_note)?;
                }
                for (k, e) in v.audit.iter().enumerate().take(AUDIT_LIMIT) {
                    let tw = inner - 28.0;
                    let sh = text_h(&permissions::audit_sentence(e), &g.formats.direct_name, tw)?;
                    let wh = text_h(&permissions::audit_time(e), &g.formats.direct_note, tw)?;
                    let rh = sh + wh + 14.0;
                    parts.push((Part::Roles(AUDIT + k as u16), (0.0, y, inner, rh)));
                    y += rh;
                    if v.expanded.contains(&e.id) {
                        for (c, change) in e.changes.iter().enumerate().take(CHANGE_LIMIT) {
                            let line = permissions::change_line(change);
                            let lh = text_h(&line, &g.formats.direct_note, inner - 24.0)?;
                            let slot = AUDIT_CHANGE + 32 * k as u16 + c as u16;
                            parts.push((Part::Roles(slot), (24.0, y, inner - 24.0, lh)));
                            y += lh + 4.0;
                        }
                        y += 6.0;
                    }
                }
                if v.audit_next.is_some() {
                    y += 8.0;
                    let mw = button_w("Load more")?;
                    parts.push((Part::Roles(MORE), (0.0, y, mw, BUTTON_H)));
                    y += BUTTON_H;
                }
            }
            Mode::Permissions(_) => {
                text(&mut parts, &mut y, NOTE, &g.formats.direct_note)?;
                place_error(&mut parts, &mut y)?;
                if v.overwrites.is_none() {
                    if error.is_none() {
                        text(&mut parts, &mut y, STATUS, &g.formats.direct_note)?;
                    }
                } else {
                    let manage = v.can(permissions::MANAGE_ROLES);
                    if manage {
                        let rw = button_w("Make read-only")?;
                        parts.push((Part::Roles(READ_ONLY), (0.0, y, rw, BUTTON_H)));
                        y += BUTTON_H + 8.0;
                        if !v.candidates().is_empty() {
                            let aw = button_w("Add")?;
                            let cw = (inner - 2.0 * STEP - 16.0 - aw - 8.0).max(80.0);
                            parts.push((Part::Roles(ADD_PREV), (0.0, y, STEP, BUTTON_H)));
                            parts.push((Part::Roles(ADD_CHOICE), (STEP + 8.0, y, cw, BUTTON_H)));
                            parts.push((
                                Part::Roles(ADD_NEXT),
                                (STEP + 16.0 + cw, y, STEP, BUTTON_H),
                            ));
                            parts.push((Part::Roles(ADD), (inner - aw, y, aw, BUTTON_H)));
                            y += BUTTON_H;
                        }
                        y += 12.0;
                    }
                    let remove_w = button_w("Remove")?;
                    let group_w = 3.0 * TOGGLE_W;
                    for (o, _) in v.listed().iter().enumerate() {
                        let o16 = o as u16;
                        let name_w = if manage && o > 0 {
                            parts.push((
                                Part::Roles(OVERWRITE_REMOVE + o16),
                                (inner - remove_w, y, remove_w, 30.0),
                            ));
                            inner - remove_w - 8.0
                        } else {
                            inner
                        };
                        parts.push((Part::Roles(OVERWRITE_NAME + o16), (0.0, y, name_w, 30.0)));
                        y += 36.0;
                        for p in permissions::in_scope(Scope::Channel) {
                            let b = p.bit as u16;
                            let lw = inner - group_w - 12.0;
                            let lh = text_h(&p.label, &g.formats.dialog_note, lw)?.max(28.0);
                            parts.push((
                                Part::Roles(OVERWRITE_LABEL + 10 * o16 + b),
                                (0.0, y, lw, lh),
                            ));
                            for s in 0..3u16 {
                                let x = inner - group_w + f32::from(s) * TOGGLE_W;
                                parts.push((
                                    Part::Roles(OVERWRITE + 40 * o16 + 4 * b + s),
                                    (x, y, TOGGLE_W, 28.0),
                                ));
                            }
                            y += lh + 6.0;
                        }
                        y += 14.0;
                    }
                }
            }
        }
        // Everything under the title scrolls in the body.
        let full = y;
        let room = (h - 2.0 * PAD - body_top - 48.0).max(80.0);
        let body_h = (full - body_top).min(room);
        let card_h = body_top + body_h + 2.0 * PAD;
        let (cx, cy) = (
            ((w - cw) / 2.0).round(),
            crate::overlay::stable_top(&mut self.top, w, h, card_h, 24.0),
        );
        self.card = (cx, cy, cw, card_h);
        self.body = (cx + PAD, cy + PAD + body_top, inner, body_h);
        self.scroll = self.scroll.clamp(0.0, (full - body_top - body_h).max(0.0));
        let scroll = self.scroll;
        for (p, r) in &mut parts {
            r.0 += cx + PAD;
            r.1 += cy + PAD;
            if in_body(*p) {
                r.1 -= scroll;
            }
        }
        if closable {
            parts.push((Part::Close, (cx + cw - 48.0, cy + 14.0, 32.0, 32.0)));
        }
        self.parts = parts;
        if let Some((fx, fy, fw, fh)) = self.part_rect(Part::Field) {
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, fw - 2.0 * FIELD_PAD_X)?;
            self.field_origin = (fx + FIELD_PAD_X, fy + (fh - LINE) / 2.0);
        }
        let focus = self.roles_view().focus;
        if self.part_rect(focus).is_none() || !self.roles_button(focus) {
            let first = self
                .parts
                .iter()
                .map(|(p, _)| *p)
                .find(|p| self.roles_button(*p) && *p != Part::Close && *p != Part::Field)
                .unwrap_or(Part::Close);
            if let Some(v) = &mut self.roles {
                v.focus = first;
            }
        }
        Ok(())
    }

    pub fn draw_roles(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let v = self.roles_view();
        let (bx, by, bw, bh) = self.body;
        for &(p, (x, y, w, h)) in &self.parts {
            let clip = in_body(p);
            if clip {
                unsafe {
                    dc.PushAxisAlignedClip(
                        &rect(bx, by, bx + bw, by + bh),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
            }
            let drawn = self.draw_roles_part(g, dc, v, p, (x, y, w, h));
            if clip {
                unsafe { dc.PopAxisAlignedClip() };
            }
            drawn?;
        }
        Ok(())
    }

    fn draw_roles_part(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        v: &View,
        p: Part,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let state = if !self.roles_button(p) {
            1
        } else if !self.roles_enabled(p) {
            0
        } else if self.pressed == Some(p) {
            3
        } else if self.hover == Some(p) {
            2
        } else {
            1
        };
        let name = self.roles_name(p);
        let draw = |s: &str, format: &IDWriteTextFormat, brush, tx: f32, ty: f32, tw: f32| {
            let l = layout(g, s, format, tw.max(1.0))?;
            crate::text::draw(dc, &l, tx, ty, brush);
            Ok::<f32, windows::core::Error>(height(&l))
        };
        let r = rect(x, y, x + w, y + h);
        match p {
            Part::Title => {
                draw(&name, &g.formats.dialog_title, &g.brushes.text, x, y, w)?;
            }
            Part::Close | Part::Roles(BACK) => {
                if state > 1 {
                    fill_round(dc, r, 8.0, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    if p == Part::Close {
                        Icon::Close
                    } else {
                        Icon::ChevronLeft
                    },
                    rect(x + 8.0, y + 8.0, x + w - 8.0, y + h - 8.0),
                    if state > 1 {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            Part::Field => self.draw_field(g, dc, (x, y, w, h))?,
            Part::Cancel => draw_button(g, dc, &name, (x, y, w, h), Tone::Secondary, state)?,
            Part::Primary => draw_button(
                g,
                dc,
                &name,
                (x, y, w, h),
                if matches!(v.mode, Mode::Confirm(_)) {
                    Tone::Danger
                } else {
                    Tone::Primary
                },
                state,
            )?,
            Part::Error => {
                draw(&name, &g.formats.error, &g.brushes.error, x, y, w)?;
            }
            Part::Note => {
                draw(&name, &g.formats.dialog_note, &g.brushes.muted, x, y, w)?;
            }
            Part::Roles(k) => self.draw_roles_slot(g, dc, v, k, &name, state, (x, y, w, h))?,
            _ => {}
        }
        if v.focus == p && p != Part::Field && self.roles_button(p) && !matches!(p, Part::Close) {
            stroke_round(
                dc,
                rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                12.0,
                &g.brushes.terracotta,
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_roles_slot(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        v: &View,
        k: u16,
        name: &str,
        state: u8,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let r = rect(x, y, x + w, y + h);
        let text = |s: &str, format: &IDWriteTextFormat, brush, tx: f32, ty: f32, tw: f32| {
            let l = layout(g, s, format, tw.max(1.0))?;
            crate::text::draw(dc, &l, tx, ty, brush);
            Ok::<f32, windows::core::Error>(height(&l))
        };
        let dot = |color: Option<u32>, cx: f32, cy: f32| -> Result<()> {
            let d = rect(cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0);
            match color {
                Some(c) => fill_round(dc, d, 5.0, &g.solid(c)?),
                None => stroke_round(dc, d, 5.0, &g.brushes.border),
            }
            Ok(())
        };
        // A check box at the row's left, lit when on.
        let check = |on: bool, enabled: bool| -> Result<()> {
            let b = rect(x + 2.0, y + 9.0, x + 2.0 + CHECK, y + 9.0 + CHECK);
            if on {
                fill_round(dc, b, 5.0, &g.solid(crate::theme::terracotta())?);
                icons::draw(
                    dc,
                    Icon::Check,
                    rect(b.left + 2.0, b.top + 2.0, b.right - 2.0, b.bottom - 2.0),
                    0xFF_FF_FF,
                    if enabled { 1.0 } else { 0.5 },
                );
            } else {
                stroke_round(dc, b, 5.0, &g.brushes.border);
            }
            Ok(())
        };
        let hover = |dc: &ID2D1DeviceContext| {
            if state > 1 {
                fill_round(dc, r, 10.0, &g.brushes.hover);
            }
        };
        match k {
            NOTE | STATUS | READ_ONLY_NOTE => {
                text(name, &g.formats.direct_note, &g.brushes.muted, x, y, w)?;
            }
            NAME_LABEL | COLOR_LABEL => {
                text(name, &g.formats.dialog_note, &g.brushes.text, x, y, w)?;
            }
            SPACE_HEAD | CHANNEL_HEAD => {
                text(name, &g.formats.direct_name, &g.brushes.text, x, y, w)?;
            }
            TEMPLATE | ADD_CHOICE | FILTER | CH_FILTER => {
                stroke_round(dc, r, 10.0, &g.brushes.border);
                let l = layout(g, name, &g.formats.button, (w - 16.0).max(1.0))?;
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - width(&l)) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    &g.brushes.text,
                );
            }
            TEMPLATE_PREV | TEMPLATE_NEXT | ADD_PREV | ADD_NEXT | FILTER_PREV | FILTER_NEXT
            | CH_FILTER_PREV | CH_FILTER_NEXT => {
                fill_round(
                    dc,
                    r,
                    10.0,
                    if state > 1 {
                        &g.brushes.hover
                    } else {
                        &g.brushes.surface
                    },
                );
                stroke_round(dc, r, 10.0, &g.brushes.border);
                let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                icons::draw(
                    dc,
                    if matches!(k, TEMPLATE_PREV | ADD_PREV | FILTER_PREV | CH_FILTER_PREV) {
                        Icon::ChevronLeft
                    } else {
                        Icon::ChevronRight
                    },
                    rect(cx - 8.0, cy - 8.0, cx + 8.0, cy + 8.0),
                    crate::theme::text(),
                    if state == 0 { 0.4 } else { 1.0 },
                );
            }
            CREATE => draw_button(g, dc, name, (x, y, w, h), Tone::Primary, state)?,
            DELETE => draw_button(g, dc, name, (x, y, w, h), Tone::DangerOutline, state)?,
            COLOR_NONE => {
                draw_button(g, dc, "No color", (x, y, w, h), Tone::Secondary, state)?;
                if v.color.is_none() {
                    stroke_round(
                        dc,
                        rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                        12.0,
                        &g.brushes.terracotta,
                    );
                }
            }
            COLOR_CUSTOM => {
                draw_button(g, dc, "Custom", (x, y, w, h), Tone::Secondary, state)?;
                if let Some(rgb) = v.color
                    && !permissions::SWATCHES.contains(&rgb)
                {
                    stroke_round(
                        dc,
                        rect(x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0),
                        12.0,
                        &g.solid(rgb)?,
                    );
                }
            }
            k if (SWATCH..SWATCH + 8).contains(&k) => {
                let color = permissions::SWATCHES[usize::from(k - SWATCH)];
                fill_round(dc, r, h / 2.0, &g.solid(color)?);
                if v.color == Some(color) {
                    stroke_round(
                        dc,
                        rect(x - 3.0, y - 3.0, x + w + 3.0, y + h + 3.0),
                        h / 2.0 + 3.0,
                        &g.brushes.text,
                    );
                }
            }
            k if (ROW..PERM).contains(&k) => {
                let row = usize::from((k - ROW) / 4);
                let Some(role) = v.roles().nth(row) else {
                    return Ok(());
                };
                match (k - ROW) % 4 {
                    ROW_NAME => {
                        dot(role.color, x + 6.0, y + h / 2.0)?;
                        let l = layout(g, &role.name, &g.formats.direct_name, (w - 20.0).max(1.0))?;
                        let lh = height(&l);
                        if let Some(rgb) = role.color {
                            let brush = g.solid(rgb)?;
                            crate::text::draw(dc, &l, x + 20.0, y + (h - lh) / 2.0, &brush);
                        } else {
                            crate::text::draw(
                                dc,
                                &l,
                                x + 20.0,
                                y + (h - lh) / 2.0,
                                &g.brushes.text,
                            );
                        }
                        if let Some(count) = role_count(&v.detail, role) {
                            let tx = x + 20.0 + width(&l) + 10.0;
                            text(
                                &count,
                                &g.formats.direct_note,
                                &g.brushes.muted,
                                tx,
                                y + (h - lh) / 2.0 + 1.0,
                                (x + w - tx).max(1.0),
                            )?;
                        }
                    }
                    ROW_OPEN => {
                        let label = if v.editable(role) { "Edit" } else { "View" };
                        draw_button(g, dc, label, (x, y, w, h), Tone::Secondary, state)?
                    }
                    ROW_UP => draw_button(g, dc, "\u{2191}", (x, y, w, h), Tone::Secondary, state)?,
                    _ => draw_button(g, dc, "\u{2193}", (x, y, w, h), Tone::Secondary, state)?,
                }
            }
            k if (PERM..ASSIGN).contains(&k) => {
                let Some(p) = perms().get(usize::from(k - PERM)).copied() else {
                    return Ok(());
                };
                hover(dc);
                check(v.bits & p.flag() != 0, state != 0)?;
                let tx = x + CHECK + 12.0;
                let tw = w - CHECK - 12.0;
                let brush = if state == 0 {
                    &g.brushes.muted
                } else {
                    &g.brushes.text
                };
                let lh = text(&p.label, &g.formats.direct_name, brush, tx, y + 7.0, tw)?;
                text(
                    &p.description,
                    &g.formats.direct_note,
                    &g.brushes.muted,
                    tx,
                    y + 7.0 + lh,
                    tw,
                )?;
            }
            k if (ASSIGN..OVERWRITE).contains(&k) => {
                let roles = v.assignable();
                let Some(role) = roles.get(usize::from(k - ASSIGN)) else {
                    return Ok(());
                };
                hover(dc);
                let on = v
                    .member
                    .as_ref()
                    .is_some_and(|m| m.role_ids.contains(&role.id));
                check(on, state != 0)?;
                let tx = x + CHECK + 14.0;
                dot(role.color, tx + 5.0, y + 18.0)?;
                text(
                    &role.name,
                    &g.formats.direct_name,
                    &g.brushes.text,
                    tx + 18.0,
                    y + 9.0,
                    w - (tx + 18.0 - x),
                )?;
            }
            k if (OVERWRITE..OVERWRITE_NAME).contains(&k) => {
                let (o, b, s) = (
                    usize::from((k - OVERWRITE) / 40),
                    (k - OVERWRITE) % 40 / 4,
                    usize::from((k - OVERWRITE) % 4),
                );
                let listed = v.listed();
                let (Some(item), Some(setting)) = (listed.get(o), Setting::ALL.get(s).copied())
                else {
                    return Ok(());
                };
                let selected = item.setting(1u64 << b) == setting;
                // A segmented control: the chosen state lit in Caper green.
                let radius = 8.0;
                if selected {
                    fill_round(dc, r, radius, &g.solid(crate::theme::accent_surface())?);
                    stroke_round(dc, r, radius, &g.brushes.terracotta);
                } else {
                    if state > 1 {
                        fill_round(dc, r, radius, &g.brushes.hover);
                    }
                    stroke_round(dc, r, radius, &g.brushes.border);
                }
                let brush = match (selected, setting) {
                    (true, Setting::Deny) => &g.brushes.error,
                    (true, _) => &g.brushes.text,
                    _ => &g.brushes.muted,
                };
                let l = layout(g, setting.label(), &g.formats.direct_note, w)?;
                crate::text::draw(
                    dc,
                    &l,
                    x + (w - width(&l)) / 2.0,
                    y + (h - height(&l)) / 2.0,
                    brush,
                );
            }
            k if (OVERWRITE_NAME..OVERWRITE_REMOVE).contains(&k) => {
                let listed = v.listed();
                let Some(item) = listed.get(usize::from(k - OVERWRITE_NAME)) else {
                    return Ok(());
                };
                let mut tx = x;
                if item.kind == OverwriteKind::Role {
                    dot(
                        v.detail.role(&item.id).and_then(|role| role.color),
                        x + 6.0,
                        y + h / 2.0,
                    )?;
                    tx += 20.0;
                }
                let l = layout(g, name, &g.formats.direct_name, (x + w - tx).max(1.0))?;
                crate::text::draw(dc, &l, tx, y + (h - height(&l)) / 2.0, &g.brushes.text);
            }
            k if (OVERWRITE_REMOVE..OVERWRITE_LABEL).contains(&k) => {
                draw_button(g, dc, "Remove", (x, y, w, h), Tone::Secondary, state)?
            }
            k if (OVERWRITE_LABEL..AUDIT).contains(&k) => {
                text(name, &g.formats.dialog_note, &g.brushes.text, x, y + 4.0, w)?;
            }
            k if (AUDIT..AUDIT_CHANGE).contains(&k) => {
                let Some(e) = v.audit.get(usize::from(k - AUDIT)) else {
                    return Ok(());
                };
                hover(dc);
                let tw = w - 28.0;
                let sh = text(
                    &permissions::audit_sentence(e),
                    &g.formats.direct_name,
                    &g.brushes.text,
                    x,
                    y + 7.0,
                    tw,
                )?;
                text(
                    &permissions::audit_time(e),
                    &g.formats.direct_note,
                    &g.brushes.muted,
                    x,
                    y + 7.0 + sh,
                    tw,
                )?;
                if !e.changes.is_empty() {
                    let (cx, cy) = (x + w - 12.0, y + 7.0 + sh / 2.0);
                    icons::draw(
                        dc,
                        if v.expanded.contains(&e.id) {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        rect(cx - 7.0, cy - 7.0, cx + 7.0, cy + 7.0),
                        crate::theme::text_muted(),
                        1.0,
                    );
                }
            }
            k if k >= AUDIT_CHANGE => {
                text(name, &g.formats.direct_note, &g.brushes.muted, x, y, w)?;
            }
            _ => draw_button(g, dc, name, (x, y, w, h), Tone::Secondary, state)?,
        }
        Ok(())
    }
}

/// "3 members", once every member is loaded; "Everyone" for `@everyone`.
fn role_count(detail: &SpaceDetail, role: &Role) -> Option<String> {
    if role.everyone {
        return Some("Everyone".into());
    }
    let complete = detail
        .member_count
        .is_none_or(|count| usize::try_from(count).is_ok_and(|n| n <= detail.members.len()));
    complete.then(|| {
        let n = detail
            .members
            .iter()
            .filter(|m| m.role_ids.contains(&role.id))
            .count();
        format!("{n} {}", if n == 1 { "member" } else { "members" })
    })
}

impl App {
    /// Space settings' Roles, Audit log or a member's Roles, or Channel
    /// settings' Permissions (`k`, an opener's slot), as their own card.
    pub fn open_roles(&mut self, k: u16) {
        let channel = self
            .dialog
            .as_ref()
            .and_then(|d| d.settings_channel())
            .map(|c| c.id.clone());
        let member = (k >= ENTRY_MEMBER)
            .then(|| {
                self.dialog
                    .as_ref()?
                    .inviting
                    .as_deref()?
                    .members
                    .get(usize::from(k - ENTRY_MEMBER))
                    .cloned()
            })
            .flatten();
        let Some(live) = &mut self.live else { return };
        let Some(detail) = live.space_detail().cloned() else {
            return;
        };
        let me = live.account_id.clone().unwrap_or_default();
        let rank = live.rank();
        let mode = match (k, channel, &member) {
            (ENTRY_AUDIT, ..) => Mode::Audit,
            (ENTRY_PERMISSIONS, Some(channel), _) => Mode::Permissions(channel),
            (_, _, Some(_)) => Mode::Member,
            _ => Mode::Roles,
        };
        live.roles_opened();
        let mut v = View::new(mode.clone(), detail, me, rank);
        v.member = member;
        match mode {
            Mode::Audit => {
                v.audit_loading = true;
                live.roles(RolesOperation::LoadAudit {
                    before: None,
                    action: None,
                    channel_id: None,
                });
            }
            Mode::Permissions(channel) => {
                live.roles(RolesOperation::LoadOverwrites { channel });
            }
            _ => {}
        }
        // Close goes back to the settings it came from.
        v.back = self.dialog.take().map(Box::new);
        let mut d = Dialog::new(Kind::Roles, None, Composer::default());
        d.roles = Some(Box::new(v));
        self.open_dialog(d);
        self.events |= EV_FOCUS;
    }

    /// Clicks, Enter and UIA Invoke on the card's parts.
    /// Receives a chosen custom role color from `ChooseColorW`.
    pub fn poll_roles_color(&mut self) {
        let chosen = self
            .dialog
            .as_mut()
            .and_then(|d| d.roles.as_deref_mut())
            .and_then(|v| {
                let res = v.color_picker.as_ref()?.try_recv().ok()?;
                v.color_picker = None;
                Some(res)
            });
        let Some(picked) = chosen else { return };
        if let Some([r, g, b]) = picked
            && let Some(v) = self.dialog.as_mut().and_then(|d| d.roles.as_deref_mut())
        {
            let rgb = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            v.color = (rgb > 0).then_some(rgb);
        }
        self.dialog_changed();
    }

    pub fn roles_activate(&mut self, p: Part) {
        let Some(d) = &mut self.dialog else { return };
        if !d.roles_enabled(p) {
            return;
        }
        d.roles_focus(p);
        d.field.focused = p == Part::Field;
        d.error = None;
        let Some(v) = d.roles.as_deref_mut() else {
            return;
        };
        let mut send: Option<RolesOperation> = None;
        match (p, v.mode.clone()) {
            (Part::Close, _) => return self.roles_back(),
            (Part::Cancel, Mode::Confirm(id)) => v.mode = Mode::Edit(id),
            (Part::Cancel, _) => return self.roles_back(),
            (Part::Field, _) => {}
            (Part::Primary, Mode::Confirm(id)) => {
                send = Some(RolesOperation::DeleteRole { role: id })
            }
            (Part::Primary, Mode::Edit(id)) => {
                let Some(role) = v.detail.role(&id).cloned() else {
                    return;
                };
                let name = String::from_utf16_lossy(&d.field.text).trim().to_owned();
                if !role.everyone && name.is_empty() {
                    d.error = Some("Give the role a name.".into());
                } else if name.chars().count() > 100 {
                    d.error = Some("Role names are at most 100 characters.".into());
                } else {
                    let name = (!role.everyone && name != role.name).then_some(name);
                    let color = (!role.everyone && v.color != role.color).then_some(v.color);
                    let permissions = (v.bits != role.permissions).then_some(v.bits);
                    if name.is_some() || color.is_some() || permissions.is_some() {
                        send = Some(RolesOperation::UpdateRole {
                            role: id,
                            name,
                            color,
                            permissions,
                        });
                    }
                }
            }
            (Part::Roles(k), mode) => {
                let templates = &permissions::catalog().templates;
                match k {
                    BACK => {
                        v.mode = Mode::Roles;
                        d.field.focused = false;
                    }
                    TEMPLATE_PREV => {
                        v.template = (v.template + templates.len()) % (templates.len() + 1);
                    }
                    TEMPLATE_NEXT => v.template = (v.template + 1) % (templates.len() + 1),
                    CREATE => {
                        let template = v.template.checked_sub(1).and_then(|i| templates.get(i));
                        send = Some(RolesOperation::CreateRole {
                            // A template names the role when the name is empty.
                            name: if template.is_some() {
                                String::new()
                            } else {
                                "New role".into()
                            },
                            color: None,
                            template: template.map(|t| t.key.clone()),
                        });
                    }
                    COLOR_NONE => v.color = None,
                    COLOR_CUSTOM => {
                        let (tx, rx) = channel();
                        v.color_picker = Some(rx);
                        let window = self.hwnd.0 as isize;
                        let rgb = v.color.unwrap_or(0x638E46);
                        let (r, g, b) = ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
                        std::thread::spawn(move || {
                            let owner = HWND(window as _);
                            let mut colors = [COLORREF(0xFFFFFF); 16];
                            let mut picker = CHOOSECOLORW {
                                lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
                                hwndOwner: owner,
                                rgbResult: COLORREF(
                                    u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
                                ),
                                lpCustColors: colors.as_mut_ptr(),
                                Flags: CC_RGBINIT | CC_FULLOPEN,
                                ..Default::default()
                            };
                            let chosen = unsafe { ChooseColorW(&mut picker) }.as_bool();
                            let c = picker.rgbResult.0;
                            let _ = tx.send(chosen.then_some([
                                c as u8,
                                (c >> 8) as u8,
                                (c >> 16) as u8,
                            ]));
                            unsafe {
                                let _ = PostMessageW(
                                    Some(owner),
                                    crate::live::WM_LIVE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        });
                    }
                    DELETE => {
                        if let Mode::Edit(id) = mode {
                            v.mode = Mode::Confirm(id);
                        }
                    }
                    READ_ONLY => {
                        if let (Mode::Permissions(channel), Some(mut everyone)) =
                            (mode, v.listed().first().cloned())
                        {
                            everyone.make_read_only();
                            send = Some(RolesOperation::SetOverwrite {
                                channel,
                                kind: everyone.kind,
                                id: everyone.id,
                                allow: everyone.allow,
                                deny: everyone.deny,
                            });
                        }
                    }
                    ADD_PREV | ADD_NEXT => {
                        let n = v.candidates().len().max(1);
                        v.choice = if k == ADD_PREV {
                            (v.choice + n - 1) % n
                        } else {
                            (v.choice + 1) % n
                        };
                    }
                    ADD => {
                        if let Some(item) = v.candidates().get(v.choice).cloned() {
                            v.added.push(item);
                            v.choice = 0;
                        }
                    }
                    MORE => {
                        v.audit_loading = true;
                        let action = permissions::AUDIT_CATEGORIES
                            .get(v.audit_filter)
                            .map(|(k, _)| *k)
                            .filter(|k| !k.is_empty())
                            .map(str::to_owned);
                        let channel_id = v
                            .audit_channel
                            .checked_sub(1)
                            .and_then(|i| v.detail.channels.get(i))
                            .map(|ch| ch.id.clone());
                        if let Some(live) = &mut self.live {
                            live.roles(RolesOperation::LoadAudit {
                                before: v.audit_next.clone(),
                                action,
                                channel_id,
                            });
                        }
                    }
                    FILTER_PREV | FILTER_NEXT | CH_FILTER_PREV | CH_FILTER_NEXT => {
                        let n_cat = permissions::AUDIT_CATEGORIES.len();
                        let n_ch = v.detail.channels.len() + 1;
                        match k {
                            FILTER_PREV => v.audit_filter = (v.audit_filter + n_cat - 1) % n_cat,
                            FILTER_NEXT => v.audit_filter = (v.audit_filter + 1) % n_cat,
                            CH_FILTER_PREV => v.audit_channel = (v.audit_channel + n_ch - 1) % n_ch,
                            _ => v.audit_channel = (v.audit_channel + 1) % n_ch,
                        }
                        v.audit.clear();
                        v.audit_next = None;
                        v.audit_loading = true;
                        v.audit_loaded = false;
                        v.expanded.clear();
                        let action = permissions::AUDIT_CATEGORIES
                            .get(v.audit_filter)
                            .map(|(k, _)| *k)
                            .filter(|k| !k.is_empty())
                            .map(str::to_owned);
                        let channel_id = v
                            .audit_channel
                            .checked_sub(1)
                            .and_then(|i| v.detail.channels.get(i))
                            .map(|ch| ch.id.clone());
                        if let Some(live) = &mut self.live {
                            live.roles(RolesOperation::LoadAudit {
                                before: None,
                                action,
                                channel_id,
                            });
                        }
                    }
                    k if (SWATCH..SWATCH + 8).contains(&k) => {
                        v.color = Some(permissions::SWATCHES[usize::from(k - SWATCH)]);
                    }
                    k if (ROW..PERM).contains(&k) => {
                        let row = usize::from((k - ROW) / 4);
                        match (k - ROW) % 4 {
                            ROW_OPEN => {
                                let id = v.roles().nth(row).map(|role| role.id.clone());
                                if let Some(id) = id {
                                    start_edit(v, &mut d.field, &id);
                                    d.scroll = 0.0;
                                }
                            }
                            ROW_UP | ROW_DOWN => {
                                if let Some(roles) = v.moved(row, (k - ROW) % 4 == ROW_UP) {
                                    send = Some(RolesOperation::OrderRoles { roles });
                                }
                            }
                            _ => {}
                        }
                    }
                    k if (PERM..ASSIGN).contains(&k) => {
                        if let Some(p) = perms().get(usize::from(k - PERM)) {
                            v.bits ^= p.flag();
                        }
                    }
                    k if (ASSIGN..OVERWRITE).contains(&k) => {
                        let role = v
                            .assignable()
                            .get(usize::from(k - ASSIGN))
                            .map(|role| role.id.clone());
                        if let (Some(role), Some(member)) = (role, &v.member) {
                            let mut roles = member.role_ids.clone();
                            if roles.contains(&role) {
                                roles.retain(|id| *id != role);
                            } else {
                                roles.push(role);
                            }
                            send = Some(RolesOperation::SetMemberRoles {
                                member: member.id.clone(),
                                roles,
                            });
                        }
                    }
                    k if (OVERWRITE..OVERWRITE_NAME).contains(&k) => {
                        let (o, b, s) = (
                            usize::from((k - OVERWRITE) / 40),
                            (k - OVERWRITE) % 40 / 4,
                            usize::from((k - OVERWRITE) % 4),
                        );
                        if let (Mode::Permissions(channel), Some(mut item), Some(setting)) = (
                            mode,
                            v.listed().get(o).cloned(),
                            Setting::ALL.get(s).copied(),
                        ) {
                            let flag = 1u64 << b;
                            if item.setting(flag) != setting {
                                item.set(flag, setting);
                                send = Some(RolesOperation::SetOverwrite {
                                    channel,
                                    kind: item.kind,
                                    id: item.id,
                                    allow: item.allow,
                                    deny: item.deny,
                                });
                            }
                        }
                    }
                    k if (OVERWRITE_REMOVE..OVERWRITE_LABEL).contains(&k) => {
                        let item = v.listed().get(usize::from(k - OVERWRITE_REMOVE)).cloned();
                        if let (Mode::Permissions(channel), Some(item)) = (mode, item) {
                            let before = v.added.len();
                            v.added
                                .retain(|added| !(added.kind == item.kind && added.id == item.id));
                            // Saved ones are removed on the server.
                            if before == v.added.len() {
                                send = Some(RolesOperation::SetOverwrite {
                                    channel,
                                    kind: item.kind,
                                    id: item.id,
                                    allow: 0,
                                    deny: 0,
                                });
                            }
                        }
                    }
                    k if (AUDIT..AUDIT_CHANGE).contains(&k) => {
                        if let Some(e) = v.audit.get(usize::from(k - AUDIT)) {
                            let id = e.id.clone();
                            if !v.expanded.remove(&id) {
                                v.expanded.insert(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => return,
        }
        if let Some(operation) = send {
            v.busy = true;
            if let Some(live) = &mut self.live {
                live.roles(operation);
            }
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// Keys on the card: the name field edits; Tab and the arrows move
    /// between its buttons, Enter and Space press the focused one, Escape
    /// leaves the field, a confirmation or the card.
    pub fn roles_key(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let hwnd = self.hwnd;
        let Some(d) = &mut self.dialog else { return };
        let Some(v) = d.roles.as_deref() else { return };
        let (focus, confirm) = (v.focus, matches!(v.mode, Mode::Confirm(_)));
        if d.field.focused && !matches!(vk, VK_TAB | VK_ESCAPE | VK_RETURN) {
            if d.field.edit_key(hwnd, vk, ctrl, shift, false) {
                self.dialog_changed();
            }
            return;
        }
        match vk {
            VK_ESCAPE if d.field.focused => d.field.focused = false,
            VK_ESCAPE if confirm => return self.roles_activate(Part::Cancel),
            VK_ESCAPE => return self.roles_back(),
            VK_RETURN if d.field.focused => return self.roles_activate(Part::Primary),
            VK_RETURN | VK_SPACE => return self.roles_activate(focus),
            VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT => {
                let back = shift && vk == VK_TAB || vk == VK_UP || vk == VK_LEFT;
                let choices: Vec<Part> = d
                    .parts()
                    .filter(|p| d.roles_button(*p) && d.roles_enabled(*p))
                    .collect();
                if choices.is_empty() {
                    return;
                }
                let current = if d.field.focused { Part::Field } else { focus };
                let i = choices.iter().position(|p| *p == current).unwrap_or(0);
                let n = choices.len();
                let next = choices[(i + if back { n - 1 } else { 1 }) % n];
                d.field.focused = next == Part::Field;
                d.roles_focus(next);
            }
            _ => return,
        }
        self.dialog_changed();
        self.events |= EV_FOCUS;
    }

    /// A roles request answered (`Live::roles`); the space it reloaded is
    /// already the open one (`permissions_changed`).
    pub fn roles_update(&mut self, _request: u64, update: RolesUpdate) {
        let Some(d) = self.dialog.as_mut().filter(|d| d.roles.is_some()) else {
            return;
        };
        let Some(v) = d.roles.as_deref_mut() else {
            return;
        };
        match update {
            RolesUpdate::Failed(error) => {
                v.busy = false;
                v.audit_loading = false;
                d.error = Some(if error.trim().is_empty() {
                    "Couldn\u{2019}t save the change. Try again.".into()
                } else {
                    error
                });
            }
            RolesUpdate::Saved(role) => {
                v.busy = false;
                match (v.mode.clone(), role) {
                    // A new role opens in its editor; a saved one shows
                    // what was saved.
                    (Mode::Roles | Mode::Edit(_), Some(id)) => start_edit(v, &mut d.field, &id),
                    (Mode::Confirm(_), _) => v.mode = Mode::Roles,
                    _ => {}
                }
            }
            RolesUpdate::MemberRoles { member, role_ids } => {
                v.busy = false;
                if let Some(m) = v.member.as_mut().filter(|m| m.id == member) {
                    m.role_ids = role_ids;
                }
            }
            RolesUpdate::Overwrites {
                channel,
                overwrites,
            } => {
                if v.mode == Mode::Permissions(channel) {
                    v.busy = false;
                    v.added.retain(|added| {
                        !overwrites
                            .iter()
                            .any(|o| o.kind == added.kind && o.id == added.id)
                    });
                    v.overwrites = Some(overwrites);
                }
            }
            RolesUpdate::Audit { before, page } => {
                if before.is_none() {
                    v.audit = page.entries;
                    v.expanded.clear();
                } else {
                    v.audit.extend(page.entries);
                }
                v.audit_next = page.next;
                v.audit_loading = false;
                v.audit_loaded = true;
            }
        }
        self.dialog_changed();
    }

    /// The open space's bits, roles or members changed: the composer, the
    /// sidebar and voice follow, and open settings take the new bits.
    pub fn permissions_changed(&mut self) {
        self.bar_changed();
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.dirty.layout = true;
        self.dirty.composer = true;
        self.events |= EV_SCREEN | EV_ROWS;
        self.need = true;
        let Some(live) = &mut self.live else { return };
        let Some(detail) = live.space_detail().cloned() else {
            return;
        };
        let me = live.account_id.clone();
        let rank = live.rank();
        let Some(d) = self.dialog.as_mut() else {
            return;
        };
        if let Some(v) = d
            .roles
            .as_deref_mut()
            .filter(|v| v.detail.space.id == detail.space.id)
        {
            v.refresh(detail, rank);
            // Overwrites may have changed too: they load again.
            if let Mode::Permissions(channel) = &v.mode {
                live.roles(RolesOperation::LoadOverwrites {
                    channel: channel.clone(),
                });
            }
        } else if let Some(ip) = d.inviting.as_deref_mut() {
            refresh_people(ip, &detail, me.as_deref(), rank);
        }
        self.dialog_changed();
    }

    /// Close: the settings it was opened from come back with the space as
    /// it now reads, or the card simply closes.
    fn roles_back(&mut self) {
        let back = self
            .dialog
            .as_mut()
            .and_then(|d| d.roles.as_mut())
            .and_then(|v| v.back.take());
        let Some(mut back) = back else {
            return self.dismiss_dialog();
        };
        if let (Some(live), Some(ip)) = (&self.live, back.inviting.as_deref_mut())
            && let Some(detail) = live.space_detail()
        {
            refresh_people(ip, detail, live.account_id.as_deref(), live.rank());
        }
        back.busy = false;
        self.open_dialog(*back);
    }
}

/// Space settings or Channel settings for `detail`'s space take its fresh
/// bits, rank and members' roles.
fn refresh_people(
    ip: &mut crate::invite_people::InvitePeople,
    detail: &SpaceDetail,
    me: Option<&str>,
    rank: i64,
) {
    if ip
        .detail
        .as_ref()
        .is_none_or(|open| open.space.id != detail.space.id)
    {
        return;
    }
    ip.bits = detail.space.bits(me);
    ip.owner = detail.space.is_owner(me);
    ip.rank = rank;
    for m in &mut ip.members {
        if let Some(fresh) = detail.members.iter().find(|f| f.id == m.id) {
            m.role_ids.clone_from(&fresh.role_ids);
        }
    }
    ip.detail = Some(Box::new(detail.clone()));
}
