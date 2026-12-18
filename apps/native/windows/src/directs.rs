//! Direct messages, as in the egui client: the sidebar's "Direct messages"
//! section under the channels ("Message requests" with its count, opening
//! to the requests, then your own DM, then each conversation with its
//! avatar, unread count or dot and its Blocked / Request sent note),
//! opening a DM in place of the channel (no member list), what an empty
//! conversation says, the bar that replaces the composer in a request
//! (Accept, Decline or Block) or a DM you blocked (Unblock), and the
//! "Waiting for @x to accept" note above your own request's composer. The
//! row rules are the shared `caper_client::model::DirectConversation` ones.
//! Each conversation's options button opens its notification menu (on or
//! off, mute for a while or unmute), and a muted one shows a bell-slash.
//! The same menu serves the space (the sidebar header's button: when voice
//! starts, the level, mute) and each channel (its row's button: the level,
//! mute). The account panel's rows ("Notifications" with its unread count,
//! and "Feedback" for the feedback team) share the row type here; the panel
//! (`settings`) places and draws them.
use crate::avatars::Face;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::Icon;
use crate::live::Live;
use crate::overlay::{Dialog, Rect, Tone};
use crate::theme::*;
use crate::{App, text};
use caper_client::model::{DirectConversation, DirectStatus, NotificationLevel};
use caper_client::notifications::Scope;
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// A row and its pitch, egui's 28 + 2.
/// A row: 6 DIPs around its 20 DIP avatar inside the highlight.
const ROW_H: f32 = 32.0;
pub(crate) const PITCH: f32 = 34.0;
/// The gap between the waiting note and what is under it.
const NOTE_GAP: f32 = 6.0;
/// The scheduled messages bar's inner padding.
const BAR_PAD: f32 = 12.0;
/// The gap above the section and its label's height.
const GAP: f32 = 14.0;
const LABEL_H: f32 = 28.0;
/// The avatar's inset in its row, equal to the row's top and bottom ones.
const INSET: f32 = 6.0;
/// The heading's text, on the avatars' left edge (rows start 12 DIPs in).
const LEAD: f32 = 12.0 + INSET;
/// Names, after the avatar column and an 8 DIP gap.
const NAME_X: f32 = INSET + 20.0 + 8.0;

/// What the pointer is over in the section: its heading, the heading's
/// "New direct message" button, a row, or a row's options button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    Heading,
    New,
    Row(usize),
    Options(usize),
}

/// The options menu's entries, as egui's `notification_items` words them;
/// egui's submenus are headings here, with their choices under them.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    /// "When voice starts" (spaces), heading Default (account), On, Off.
    VoiceHeading,
    /// A voice choice, and whether it is the current one.
    Voice(Option<bool>, bool),
    /// "Notifications" (spaces and channels), heading the levels.
    LevelHeading,
    /// A level (None: "Default (…)", named for what it inherits), its
    /// label, and whether it is the current one.
    Level(Option<NotificationLevel>, String, bool),
    /// A DM's "Turn off notifications" while they are on, else "Turn on…".
    Toggle(bool),
    /// "Mute space", "Mute channel" or "Mute conversation", heading the
    /// mute presets.
    MuteHeading(&'static str),
    /// `caper_client::notifications::MUTE_PRESETS` entry `k`.
    Mute(usize),
    Unmute(&'static str),
    /// The space's "Hide muted channels", ticked while it is on.
    HideMuted(bool),
    /// Text only: when the mute ends, "Loading…", or an error (true).
    Note(String, bool),
    /// The menu's last item: "Leave space" (true, in red) or "Leave
    /// channel", opening its confirmation.
    Leave(bool),
    /// The space menu's bulk read item, shown when the space has unread channels.
    MarkSpaceRead,
    /// The space menu's first item: "Browse channels".
    Browse,
    /// "Invite people…", for the open space's owner (the space's menu
    /// and its public channels').
    Invite,
    /// "Copy space icon link", when the open space has a custom icon.
    CopyIconLink,
    /// The owner's "Space settings" and "Channel settings".
    SpaceSettings,
    ChannelSettings,
    /// A group DM's "Group settings" and "Leave group" (in red).
    GroupSettings,
    LeaveGroup,
}

impl MenuItem {
    pub fn label(&self) -> String {
        match self {
            Self::VoiceHeading => "Voice call alerts".into(),
            Self::Voice(None, _) => "Default (account)".into(),
            Self::Voice(Some(true), _) => "On".into(),
            Self::Voice(Some(false), _) => "Off".into(),
            Self::LevelHeading => "Notifications".into(),
            Self::Level(_, label, _) => label.clone(),
            Self::Toggle(true) => "Turn off notifications".into(),
            Self::Toggle(false) => "Turn on notifications".into(),
            Self::MuteHeading(noun) => format!("Mute {noun}"),
            Self::Mute(k) => caper_client::notifications::MUTE_PRESETS
                .get(*k)
                .map_or("", |p| p.0)
                .into(),
            Self::Unmute(noun) => format!("Unmute {noun}"),
            Self::HideMuted(_) => "Hide muted channels".into(),
            Self::Note(text, _) => text.clone(),
            Self::Leave(true) => "Leave space".into(),
            Self::Leave(false) => "Leave channel".into(),
            Self::MarkSpaceRead => "Mark as read".into(),
            Self::Browse => "Browse channels".into(),
            Self::Invite => "Invite people\u{2026}".into(),
            Self::CopyIconLink => "Copy space icon link".into(),
            Self::SpaceSettings => "Space settings".into(),
            Self::ChannelSettings => "Channel settings".into(),
            Self::GroupSettings => "Group settings".into(),
            Self::LeaveGroup => "Leave group".into(),
        }
    }

    /// Whether choosing it changes something.
    pub fn action(&self) -> bool {
        matches!(
            self,
            Self::Toggle(_)
                | Self::Mute(_)
                | Self::Unmute(_)
                | Self::HideMuted(_)
                | Self::Voice(..)
                | Self::Level(..)
                | Self::Leave(_)
                | Self::MarkSpaceRead
                | Self::Browse
                | Self::Invite
                | Self::CopyIconLink
                | Self::SpaceSettings
                | Self::ChannelSettings
                | Self::GroupSettings
                | Self::LeaveGroup
        )
    }

    /// Whether it can be chosen now: the notification choices once the
    /// settings are ready (`enabled`), Browse and Leave always.
    pub fn usable(&self, enabled: bool) -> bool {
        self.action()
            && (enabled
                || matches!(
                    self,
                    Self::Leave(_)
                        | Self::MarkSpaceRead
                        | Self::Browse
                        | Self::Invite
                        | Self::CopyIconLink
                        | Self::SpaceSettings
                        | Self::ChannelSettings
                        | Self::GroupSettings
                        | Self::LeaveGroup
                ))
    }

    /// Whether it is one of a heading's choices (indented under it).
    pub fn choice(&self) -> bool {
        matches!(self, Self::Mute(_) | Self::Voice(..) | Self::Level(..))
    }

    /// Whether it is the current choice (ticked).
    pub fn chosen(&self) -> bool {
        matches!(self, Self::Voice(_, true) | Self::Level(_, _, true))
    }

    /// Its leading icon, as web's menus (Lucide): every item but a
    /// heading's choices and the text-only notes, which sit indented.
    pub fn icon(&self) -> Option<Icon> {
        Some(match self {
            Self::VoiceHeading => Icon::BellRing,
            Self::LevelHeading | Self::Unmute(_) | Self::Toggle(false) => Icon::Bell,
            Self::MuteHeading(_) | Self::Toggle(true) => Icon::BellOff,
            Self::HideMuted(_) => Icon::EyeOff,
            Self::Leave(_) | Self::LeaveGroup => Icon::LogOut,
            Self::MarkSpaceRead => Icon::Check,
            Self::Browse => Icon::Search,
            Self::Invite => Icon::UserPlus,
            Self::CopyIconLink => Icon::Link,
            Self::SpaceSettings | Self::ChannelSettings | Self::GroupSettings => Icon::Settings,
            Self::Voice(..) | Self::Level(..) | Self::Mute(_) | Self::Note(..) => return None,
        })
    }
}

/// The open notification menu (a DM's, a channel's or the space's), by
/// its scope, and the item under the pointer or keyboard.
pub struct DmMenu {
    pub scope: Scope,
    pub hover: Option<usize>,
    /// The rail tile it opened from, beside which it sits.
    pub rail: Option<usize>,
}

const MENU_W: f32 = 232.0;
const MENU_ITEM_H: f32 = 32.0;

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

/// What a row of the section, or of the account panel, is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Direct,
    /// The account panel's "Notifications", opening the inbox, with its
    /// unread count.
    Notifications,
    /// The account panel's "Feedback", for the feedback team.
    Feedback,
    /// "Message requests", open or closed, with the requests' count.
    Requests {
        open: bool,
    },
    /// An incoming request, under "Message requests" while it is open.
    Request,
}

/// One row of the section.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    /// The conversation; None for your own DM before it exists.
    pub id: Option<String>,
    pub name: String,
    /// "you" on your own DM, else Blocked or Request sent; a request's
    /// @username.
    pub note: Option<String>,
    pub own: bool,
    pub unread: bool,
    pub count: Option<u64>,
    pub color: u32,
    pub initials: String,
    pub avatar: crate::avatars::Avatar,
    /// A group's second face (avatar, colour, initials), drawn behind
    /// `avatar` as on web; None for everyone else.
    pub back: Option<(crate::avatars::Avatar, u32, String)>,
    pub active: bool,
    /// The bell-slash label while muted, and why the last notification
    /// change failed.
    pub muted: Option<String>,
    pub error: Option<String>,
}

impl Row {
    /// Whether it has an options menu: another person's conversation.
    pub fn menu(&self) -> bool {
        self.kind == RowKind::Direct && !self.own && self.id.is_some()
    }

    /// Its accessible name, as egui's `channel_button` words it.
    pub fn label(&self) -> String {
        match self.kind {
            RowKind::Requests { .. } => return self.name.clone(),
            // As the other clients: "Feedback, 1 feedback conversation
            // waiting for a reply".
            RowKind::Feedback => {
                return match self.count {
                    Some(n) => format!(
                        "{}, {}",
                        self.name,
                        caper_client::feedback::waiting_label(n)
                    ),
                    None => self.name.clone(),
                };
            }
            RowKind::Notifications => {
                return match self.count {
                    Some(n) => format!("{} \u{b7} {n}", self.name),
                    None => self.name.clone(),
                };
            }
            RowKind::Request => {
                let note = self.note.as_deref().unwrap_or_default();
                return format!("Message request from {} {note}", self.name);
            }
            RowKind::Direct => {}
        }
        let name = match &self.note {
            Some(note) => format!("{} {note}", self.name),
            None => self.name.clone(),
        };
        match (self.count, self.unread) {
            (Some(n), true) => format!("{name}, {n} unread messages"),
            (_, true) => format!("{name}, unread activity"),
            _ => name,
        }
    }
}

impl Live {
    /// `(total_rows, first_menu_row)` matching [`Self::direct_rows`] without
    /// allocating any `Row`s: rows `first_menu_row..total_rows` have `menu() == true`.
    pub fn direct_row_counts(&self) -> (usize, usize) {
        let Some(me) = &self.account_id else {
            return (0, 0);
        };
        let open = self.direct.as_deref();
        let mut has_requests = false;
        let mut request_open = self.requests_open;
        let mut request_rows = 0usize;
        let mut others = 0usize;
        for d in &self.directs {
            if d.status == DirectStatus::Incoming {
                has_requests = true;
                if open == Some(d.id.as_str()) {
                    request_open = true;
                }
                if d.peer.is_some() {
                    request_rows += 1;
                }
            } else if !d.is_with(me) {
                others += 1;
            }
        }
        let mut non_menu = 1;
        if has_requests {
            non_menu += 1;
            if request_open {
                non_menu += request_rows;
            }
        }
        (non_menu + others, non_menu)
    }

    /// The section's rows: "Message requests" (and the requests while it
    /// is open), your own DM, then the others in the server's order.
    pub fn direct_rows(&self) -> Vec<Row> {
        let Some(me) = &self.account_id else {
            return Vec::new();
        };
        let open = self.direct.as_deref();
        let row = |d: Option<&DirectConversation>,
                   name: &str,
                   id: &str,
                   avatar: crate::avatars::Avatar| {
            let p = crate::live::person(id, name, avatar);
            let unread = d.is_some_and(|d| !d.blocked && d.has_unread());
            Row {
                kind: RowKind::Direct,
                id: d.map(|d| d.id.clone()),
                name: name.to_owned(),
                note: None,
                own: false,
                unread,
                count: d.and_then(|d| d.unread_count).filter(|n| unread && *n > 0),
                color: p.color,
                initials: p.initials,
                avatar: p.avatar,
                back: None,
                active: d.is_some_and(|d| open == Some(d.id.as_str())),
                muted: None,
                error: None,
            }
        };
        let mut out = Vec::new();
        let requests: Vec<_> = self
            .directs
            .iter()
            .filter(|d| d.status == DirectStatus::Incoming)
            .collect();
        if !requests.is_empty() {
            // Open while asked, or while one of them is open.
            let shown = self.requests_open || requests.iter().any(|d| open == Some(d.id.as_str()));
            out.push(Row {
                kind: RowKind::Requests { open: shown },
                id: None,
                name: "Message requests".into(),
                note: None,
                own: false,
                unread: false,
                count: Some(requests.len() as u64),
                color: 0,
                initials: String::new(),
                avatar: crate::avatars::Avatar::default(),
                back: None,
                active: false,
                muted: None,
                error: None,
            });
            if shown {
                // Requests never show unread, as in egui.
                out.extend(requests.iter().filter_map(|d| {
                    let peer = d.peer.as_ref()?;
                    Some(Row {
                        kind: RowKind::Request,
                        note: Some(format!("@{}", peer.username)),
                        unread: false,
                        count: None,
                        ..row(Some(d), &peer.display_name, &peer.id, peer.avatar())
                    })
                }));
            }
        }
        let own = self.directs.iter().find(|d| d.is_with(me));
        out.push(Row {
            note: Some("you".into()),
            own: true,
            // egui's own row shows only a dot.
            count: None,
            ..row(own, &self.account_name, me, self.account_avatar.clone())
        });
        out.extend(
            self.directs
                .iter()
                .filter(|d| !d.is_with(me) && d.status != DirectStatus::Incoming)
                .map(|d| {
                    // A muted or blocked DM shows no unread, as in egui.
                    let muted = self.direct_muted(&d.id);
                    let blocked = d.peer_id().is_some_and(|id| self.is_blocked(id));
                    let unread = muted.is_none() && !d.blocked && !blocked && d.has_unread();
                    // A group shows two of its other members, as on web.
                    let faces: Vec<_> = d
                        .group
                        .as_ref()
                        .map(|g| g.faces(Some(me.as_str())))
                        .or_else(|| d.peer.as_ref().map(|p| vec![p]))
                        .unwrap_or_default();
                    let (id, avatar) = faces
                        .first()
                        .map_or((d.id.as_str(), Default::default()), |p| {
                            (p.id.as_str(), p.avatar())
                        });
                    let back = faces.get(1).map(|p| {
                        let face = crate::live::person(&p.id, &p.display_name, p.avatar());
                        (face.avatar, face.color, face.initials)
                    });
                    let mut row = row(Some(d), d.title(), id, avatar);
                    if let Some(front) = faces.first().filter(|_| d.is_group()) {
                        // Initials for the face, not the group's title.
                        let face =
                            crate::live::person(&front.id, &front.display_name, front.avatar());
                        row.initials = face.initials;
                    }
                    Row {
                        note: d.row_suffix(blocked).map(str::to_owned),
                        unread,
                        count: d.unread_count.filter(|n| unread && *n > 0),
                        muted,
                        error: self.direct_notify_error(&d.id),
                        back,
                        ..row
                    }
                }),
        );
        out
    }

    /// The account panel's rows, above your name: "Notifications" with
    /// the unread count, then "Feedback" for the feedback team.
    pub fn inbox_rows(&self) -> Vec<Row> {
        if self.account_id.is_none() {
            return Vec::new();
        }
        let unread = self.activity.unread_count;
        let mut out = vec![Row {
            kind: RowKind::Notifications,
            id: None,
            name: "Notifications".into(),
            note: None,
            own: false,
            unread: false,
            count: (unread > 0).then_some(unread),
            color: 0,
            initials: String::new(),
            avatar: crate::avatars::Avatar::default(),
            back: None,
            active: self.activity.shown,
            muted: None,
            error: None,
        }];
        if self.feedback_team {
            out.push(Row {
                kind: RowKind::Feedback,
                name: "Feedback".into(),
                count: (self.feedback_waiting > 0).then_some(self.feedback_waiting),
                active: self.feedback_shown || self.feedback_visit.is_some(),
                ..out[0].clone()
            });
        }
        out
    }
}

/// Draws the section in the sidebar (sidebar-local DIPs), its label at `top`.
pub fn draw(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    rows: &[Row],
    (top, width): (f32, f32),
    hover: Option<Spot>,
    menu: Option<usize>,
    glow_active: bool,
) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let label = g.layout(&gfx::wide("Direct messages"), &g.formats.section, 10_000.0)?;
    // On the avatars' leading edge.
    text::draw(dc, &label, LEAD, top + GAP + 4.0, &g.brushes.muted);
    // The heading's "+" shows while the heading is hovered, as in egui.
    if matches!(hover, Some(Spot::Heading | Spot::New)) {
        let y = top + GAP;
        let b = rect(width - 40.0, y, width - 12.0, y + 28.0);
        let on = hover == Some(Spot::New);
        if on {
            fill_round(dc, b, RADIUS, &g.brushes.hover);
        }
        let i = rect(b.left + 5.0, b.top + 5.0, b.right - 5.0, b.bottom - 5.0);
        crate::icons::draw(
            dc,
            crate::icons::Icon::Plus,
            i,
            if on {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
    }
    for (k, row) in rows.iter().enumerate() {
        let y = top + GAP + LABEL_H + PITCH * k as f32;
        let r = rect(12.0, y, width - 12.0, y + ROW_H);
        let lit = matches!(hover, Some(Spot::Row(j) | Spot::Options(j)) if j == k);
        if row.active {
            if !glow_active {
                fill_round(dc, r, RADIUS, &g.brushes.selected);
            }
        } else if lit {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        let (cx, cy) = (r.left + INSET + 10.0, y + ROW_H / 2.0);
        if let RowKind::Requests { open } = row.kind {
            draw_requests(g, dc, row, r, open, lit)?;
            continue;
        }
        match &row.back {
            // As web's GroupAvatar: the second face up left, the first in
            // front down right, ringed in the sidebar's colour.
            Some((avatar, color, initials)) => {
                crate::avatars::circle(g, dc, avatar, (cx - 3.0, cy - 3.0, 7.0), *color, initials)?;
                let ring = D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 {
                        X: cx + 3.0,
                        Y: cy + 3.0,
                    },
                    radiusX: 8.5,
                    radiusY: 8.5,
                };
                let edge = g.solid(crate::theme::surface_sidebar())?;
                unsafe { dc.FillEllipse(&ring, &edge) };
                crate::avatars::circle(
                    g,
                    dc,
                    &row.avatar,
                    (cx + 3.0, cy + 3.0, 7.0),
                    row.color,
                    &row.initials,
                )?;
            }
            None => crate::avatars::circle(
                g,
                dc,
                &row.avatar,
                (cx, cy, 10.0),
                row.color,
                &row.initials,
            )?,
        }
        // From the right: the options button while revealed, the unread
        // count or dot, the bell-slash, then the name.
        let mut right = r.right - 8.0;
        if row.menu() && (lit || menu == Some(k)) {
            let b = rect(r.right - 32.0, cy - 12.0, r.right - 8.0, cy + 12.0);
            if hover == Some(Spot::Options(k)) || menu == Some(k) {
                fill_round(dc, b, RADIUS - 4.0, &g.brushes.hover);
            }
            crate::icons::draw(
                dc,
                crate::icons::Icon::More,
                rect(b.left + 4.0, b.top + 4.0, b.right - 4.0, b.bottom - 4.0),
                crate::theme::text(),
                1.0,
            );
            right = b.left - 4.0;
        }
        if let Some(n) = row.count {
            right = badge(g, dc, n, right, cy)? - 8.0;
        } else if row.unread {
            let e = D2D1_ELLIPSE {
                point: windows_numerics::Vector2 {
                    X: right - 6.0,
                    Y: cy,
                },
                radiusX: 3.0,
                radiusY: 3.0,
            };
            unsafe { dc.FillEllipse(&e, &g.brushes.terracotta_bright) };
            right -= 16.0;
        }
        if row.muted.is_some() {
            crate::icons::draw(
                dc,
                crate::icons::Icon::BellOff,
                rect(right - 14.0, cy - 7.0, right, cy + 7.0),
                crate::theme::text_muted(),
                1.0,
            );
            right -= 20.0;
        }
        let x = r.left + NAME_X;
        let format = if row.unread {
            &g.formats.direct_unread
        } else {
            &g.formats.direct_name
        };
        let name = g.layout(&gfx::wide(&row.name), format, (right - x).max(1.0))?;
        unsafe {
            name.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let ellipsis = g.dwrite.CreateEllipsisTrimmingSign(format)?;
            name.SetTrimming(&sign, &ellipsis)?;
        }
        crate::emoji::apply(&name, &row.name, 13.0, 1.0)?;
        let m = gfx::metrics(&name);
        let brush = if row.active || lit || row.unread {
            &g.brushes.text
        } else {
            &g.brushes.muted
        };
        text::draw(dc, &name, x, cy - 1.0 - m.height / 2.0, brush);
        // A failed notification change shows in place of the note.
        if let Some(note) = row.error.as_ref().or(row.note.as_ref()) {
            let nx = x + m.widthIncludingTrailingWhitespace.min(right - x) + 5.0;
            if nx < right {
                let l = g.layout(&gfx::wide(note), &g.formats.direct_note, right - nx)?;
                let nm = gfx::metrics(&l);
                let brush = if row.error.is_some() {
                    &g.brushes.error
                } else {
                    &g.brushes.muted
                };
                text::draw(dc, &l, nx, cy - 1.0 - nm.height / 2.0, brush);
            }
        }
    }
    Ok(())
}

/// A terracotta count ending at `right`, centred on `cy`; returns its
/// left edge.
fn badge(g: &Gfx, dc: &ID2D1DeviceContext, n: u64, right: f32, cy: f32) -> Result<f32> {
    let label = if n > 99 { "99+".into() } else { n.to_string() };
    let l = g.layout(&gfx::wide(&label), &g.formats.badge, 1e6)?;
    let w = gfx::metrics(&l).widthIncludingTrailingWhitespace + 12.0;
    let b = rect(right - w, cy - 9.0, right, cy + 9.0);
    fill_round(dc, b, RADIUS_PILL, &g.brushes.terracotta);
    // The badge format centres its text in the layout's box.
    unsafe {
        l.SetMaxWidth(w)?;
        l.SetMaxHeight(18.0)?;
    }
    text::draw(dc, &l, b.left, b.top, &g.brushes.text);
    Ok(b.left)
}

/// "Message requests": egui's chevron (pointing down while open), the
/// label, and the count at the row's right.
fn draw_requests(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    row: &Row,
    r: D2D_RECT_F,
    open: bool,
    lit: bool,
) -> Result<()> {
    let (cx, cy) = (r.left + INSET + 10.0, (r.top + r.bottom) / 2.0);
    let brush = if lit {
        &g.brushes.text
    } else {
        &g.brushes.muted
    };
    let p = |x: f32, y: f32| windows_numerics::Vector2 { X: x, Y: y };
    let (a, b, c) = if open {
        (
            p(cx - 4.0, cy - 2.0),
            p(cx, cy + 2.0),
            p(cx + 4.0, cy - 2.0),
        )
    } else {
        (
            p(cx - 2.0, cy - 4.0),
            p(cx + 2.0, cy),
            p(cx - 2.0, cy + 4.0),
        )
    };
    unsafe {
        dc.DrawLine(a, b, brush, 1.6, None);
        dc.DrawLine(b, c, brush, 1.6, None);
    }
    let count = g.layout(
        &gfx::wide(&row.count.unwrap_or_default().to_string()),
        &g.formats.direct_note,
        1e6,
    )?;
    let cm = gfx::metrics(&count);
    let right = r.right - 12.0;
    text::draw(
        dc,
        &count,
        right - cm.widthIncludingTrailingWhitespace,
        cy - cm.height / 2.0,
        &g.brushes.muted,
    );
    let x = r.left + NAME_X;
    let name = g.layout(&gfx::wide(&row.name), &g.formats.direct_name, 1e6)?;
    let m = gfx::metrics(&name);
    text::draw(dc, &name, x, cy - 1.0 - m.height / 2.0, brush);
    Ok(())
}

/// Which bar replaces the composer in a DM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    /// An incoming request: Accept, Decline or Block.
    Request,
    /// You blocked the other person: Unblock.
    Blocked,
    /// A channel you haven't joined, open from Browse: Join channel.
    Preview,
    /// A channel without Send messages: a muted line, no composer.
    NoSend,
}

/// What replaces the composer in a DM, as egui's `request_bar` and
/// `blocked_composer`: who it is, the bar's buttons, and why the last
/// answer failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub kind: BarKind,
    pub name: String,
    pub username: String,
    /// The answer in flight: Some(true) while declining.
    pub busy: Option<bool>,
    /// An unblock in flight.
    pub unblocking: bool,
    /// Caper's own accounts can't be blocked: no Block button.
    pub protected: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPart {
    Text,
    Accept,
    Decline,
    Error,
    Block,
    Unblock,
    Join,
}

impl BarPart {
    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether the part is one of the bar's buttons.
    pub fn button(self) -> bool {
        !matches!(self, Self::Text | Self::Error)
    }
}

const BAR_BUTTON_H: f32 = 36.0;

impl Bar {
    pub fn text(&self) -> String {
        match self.kind {
            BarKind::Request => format!("{} (@{}) wants to message you.", self.name, self.username),
            BarKind::Blocked => format!("You blocked @{}.", self.username),
            BarKind::Preview => {
                format!("Preview\nJoin #{} to interact with people here", self.name)
            }
            BarKind::NoSend => caper_client::permissions::SEND_DENIED.into(),
        }
    }

    /// Each part's accessible name (a button's label as drawn).
    pub fn label(&self, part: BarPart) -> String {
        match part {
            BarPart::Text => self.text(),
            // Only the clicked action says it is in progress.
            BarPart::Accept if self.busy == Some(false) => "Accepting\u{2026}".into(),
            BarPart::Accept => "Accept".into(),
            BarPart::Decline if self.busy == Some(true) => "Declining\u{2026}".into(),
            BarPart::Decline => "Decline".into(),
            BarPart::Block => "Block".into(),
            BarPart::Unblock if self.unblocking => "Unblocking\u{2026}".into(),
            BarPart::Unblock => "Unblock".into(),
            BarPart::Join if self.busy.is_some() => "Joining\u{2026}".into(),
            BarPart::Join => "Join channel".into(),
            BarPart::Error => self.error.clone().unwrap_or_default(),
        }
    }

    fn layout_text(&self, g: &Gfx, w: f32) -> Result<IDWriteTextLayout> {
        let text = self.text();
        let l = g.layout(&gfx::wide(&text), &g.formats.dialog_note, w)?;
        if self.kind == BarKind::Request {
            let range = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: gfx::wide(&self.name).len() as u32,
            };
            unsafe {
                l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
                l.SetDrawingEffect(&g.brushes.text, range)?;
            }
        }
        if self.kind == BarKind::Preview {
            // "Preview" and the channel's name stand out, as on web.
            let name = gfx::wide(&format!("#{}", self.name)).len() as u32;
            for range in [
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: 7,
                },
                DWRITE_TEXT_RANGE {
                    startPosition: 13,
                    length: name,
                },
            ] {
                unsafe {
                    l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
                    l.SetDrawingEffect(&g.brushes.text, range)?;
                }
            }
        }
        crate::emoji::apply(&l, &text, 13.0, 1.0)?;
        Ok(l)
    }

    fn button_w(&self, g: &Gfx, part: BarPart) -> Result<f32> {
        let l = g.layout(&gfx::wide(&self.label(part)), &g.formats.button, 1e6)?;
        Ok((gfx::metrics(&l).widthIncludingTrailingWhitespace + 24.0).max(88.0))
    }

    /// The parts' rectangles from the bar's origin for a bar `w` wide, and
    /// its height.
    pub fn layout(&self, g: &Gfx, w: f32) -> Result<(Vec<(BarPart, Rect)>, f32)> {
        let m = gfx::metrics(&self.layout_text(g, w)?);
        let mut parts = Vec::new();
        let mut y;
        match self.kind {
            BarKind::NoSend => {
                parts.push((BarPart::Text, (0.0, 0.0, w, m.height)));
                y = m.height;
            }
            BarKind::Preview => {
                parts.push((BarPart::Text, (0.0, 0.0, w, m.height)));
                y = m.height + 8.0;
                let bw = self.button_w(g, BarPart::Join)?;
                parts.push((BarPart::Join, (0.0, y, bw, BAR_BUTTON_H)));
                y += BAR_BUTTON_H;
            }
            BarKind::Request => {
                parts.push((BarPart::Text, (0.0, 0.0, w, m.height)));
                y = m.height + 8.0;
                let mut x = 0.0;
                let mut buttons = vec![BarPart::Accept, BarPart::Decline];
                if !self.protected {
                    buttons.push(BarPart::Block);
                }
                for part in buttons {
                    let bw = self.button_w(g, part)?;
                    parts.push((part, (x, y, bw, BAR_BUTTON_H)));
                    x += bw + 8.0;
                }
                y += BAR_BUTTON_H;
            }
            BarKind::Blocked => {
                // The note and Unblock on one line, as egui's row, unless
                // the bar is too narrow.
                let tw = m.widthIncludingTrailingWhitespace.ceil() + 1.0;
                let bw = self.button_w(g, BarPart::Unblock)?;
                if tw + 8.0 + bw <= w {
                    let ty = (BAR_BUTTON_H - m.height) / 2.0;
                    parts.push((BarPart::Text, (0.0, ty, tw, m.height)));
                    parts.push((BarPart::Unblock, (tw + 8.0, 0.0, bw, BAR_BUTTON_H)));
                    y = BAR_BUTTON_H;
                } else {
                    parts.push((BarPart::Text, (0.0, 0.0, w, m.height)));
                    y = m.height + 8.0;
                    parts.push((BarPart::Unblock, (0.0, y, bw, BAR_BUTTON_H)));
                    y += BAR_BUTTON_H;
                }
            }
        }
        if let Some(e) = &self.error {
            y += 6.0;
            let l = g.layout(&gfx::wide(e), &g.formats.error, w)?;
            let h = gfx::metrics(&l).height;
            parts.push((BarPart::Error, (0.0, y, w, h)));
            y += h;
        }
        Ok((parts, y))
    }

    pub fn enabled(&self, part: BarPart) -> bool {
        match part {
            BarPart::Accept | BarPart::Decline | BarPart::Block | BarPart::Join => {
                self.busy.is_none()
            }
            BarPart::Unblock => !self.unblocking,
            BarPart::Text | BarPart::Error => true,
        }
    }

    /// Draws the bar `w` wide (bar-local DIPs) over a clear surface.
    pub fn draw(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        w: f32,
        hover: Option<BarPart>,
        pressed: Option<BarPart>,
    ) -> Result<()> {
        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
        let (parts, _) = self.layout(g, w)?;
        for (part, (x, y, pw, ph)) in parts {
            match part {
                BarPart::Text => {
                    let l = self.layout_text(g, pw)?;
                    text::draw(dc, &l, x, y, &g.brushes.muted);
                }
                BarPart::Error => {
                    let l = g.layout(&gfx::wide(&self.label(part)), &g.formats.error, pw)?;
                    text::draw(dc, &l, x, y, &g.brushes.error);
                }
                _ => {
                    let state = if !self.enabled(part) {
                        0
                    } else if pressed == Some(part) && hover == Some(part) {
                        3
                    } else if hover == Some(part) {
                        2
                    } else {
                        1
                    };
                    let tone = if matches!(part, BarPart::Accept | BarPart::Join) {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    };
                    crate::overlay::draw_button(
                        g,
                        dc,
                        &self.label(part),
                        (x, y, pw, ph),
                        tone,
                        state,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl App {
    /// The open DM's bar, which replaces the composer.
    pub fn dm_bar(&self) -> Option<Bar> {
        self.live.as_ref().filter(|_| self.c.is_live())?.dm_bar()
    }

    /// Lays out the waiting note for the composer `bw` wide: its text and
    /// height, or None without one.
    /// Without one, the same place shows `Scheduled for <when>.` briefly
    /// after scheduling a forward, else the scheduled messages bar
    /// (`schedule`) with their list under it, which the height includes.
    pub fn layout_note(&mut self, bw: f32) -> Result<()> {
        let waiting = self
            .live
            .as_ref()
            .filter(|_| self.c.is_live())
            .and_then(Live::waiting_note);
        let bar_label = waiting
            .is_none()
            .then(|| self.schedule_note.clone())
            .flatten()
            .map(|t| (t, false))
            .or_else(|| {
                waiting
                    .is_none()
                    .then(|| self.scheduled_bar_label())
                    .flatten()
                    .map(|t| (t, true))
            });
        let (text, bar) = match (waiting, bar_label) {
            (Some(t), _) => (Some(t), false),
            (None, Some((t, bar))) => (Some(t), bar),
            (None, None) => (None, false),
        };
        self.note_bar = bar;
        self.note = match text {
            Some(t) => {
                // The bar is a 32-DIP button with its clock and chevron.
                let width = if bar { bw - 2.0 * BAR_PAD - 40.0 } else { bw };
                let l = self
                    .g
                    .layout(&gfx::wide(&t), &self.g.formats.dialog_note, width)?;
                let h = gfx::metrics(&l).height;
                let h = if bar {
                    self.layout_scheduled_list(bw, Some((h + 12.0).max(32.0)))?
                } else {
                    self.layout_scheduled_list(bw, None)?;
                    h
                };
                Some((t, h))
            }
            None => {
                self.layout_scheduled_list(bw, None)?;
                None
            }
        };
        Ok(())
    }

    /// The note's height and the gap under it; 0 without a note.
    pub fn note_h(&self) -> f32 {
        self.note.as_ref().map_or(0.0, |(_, h)| h + NOTE_GAP)
    }

    /// The waiting note's rectangle, above the reply and the composer.
    pub fn note_rect(&self) -> Option<Rect> {
        let (_, h) = self.note.as_ref()?;
        let (bx, by, bw, _) = self.box_rect();
        Some((bx, by - self.reply_h() - NOTE_GAP - h, bw, *h))
    }

    /// Draws the waiting note `w` wide over a clear surface.
    /// The scheduled messages bar (`bar`, with their list) is a neutral
    /// raised button, lit under the pointer, with a clock before its label
    /// and a chevron after, pointing up while the list is open, which shows
    /// under it.
    pub fn draw_note(
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        note: &str,
        w: f32,
        bar: Option<&crate::schedule::Inline>,
    ) -> Result<()> {
        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
        let Some(list) = bar else {
            let l = g.layout(&gfx::wide(note), &g.formats.dialog_note, w)?;
            text::draw(dc, &l, 0.0, 0.0, &g.brushes.muted);
            return Ok(());
        };
        let l = g.layout(
            &gfx::wide(note),
            &g.formats.dialog_note,
            w - 2.0 * BAR_PAD - 40.0,
        )?;
        let h = (gfx::metrics(&l).height + 12.0).max(32.0);
        let r = rect(0.5, 0.5, w - 0.5, h - 0.5);
        fill_round(dc, r, RADIUS, &g.brushes.surface);
        if list.bar_hover {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        stroke_round(dc, r, RADIUS, &g.brushes.border);
        let cy = h / 2.0;
        crate::icons::draw(
            dc,
            crate::icons::Icon::Clock,
            rect(BAR_PAD, cy - 7.0, BAR_PAD + 14.0, cy + 7.0),
            text_muted(),
            1.0,
        );
        text::draw(
            dc,
            &l,
            BAR_PAD + 22.0,
            cy - gfx::metrics(&l).height / 2.0,
            &g.brushes.text,
        );
        // Up while the list is open, as web's chevron turns.
        let open = list.is_open();
        let centre = windows_numerics::Vector2 {
            X: w - BAR_PAD - 7.0,
            Y: cy,
        };
        let mut before = windows_numerics::Matrix3x2::default();
        unsafe {
            dc.GetTransform(&mut before);
            if open {
                dc.SetTransform(
                    &(windows_numerics::Matrix3x2::rotation_around(180.0, centre) * before),
                );
            }
        }
        crate::icons::draw(
            dc,
            crate::icons::Icon::ChevronDown,
            rect(w - BAR_PAD - 14.0, cy - 7.0, w - BAR_PAD, cy + 7.0),
            text_muted(),
            1.0,
        );
        unsafe { dc.SetTransform(&before) };
        list.draw(g, dc)
    }

    /// The bar's parts in client DIPs.
    pub fn bar_parts(&self) -> Vec<(BarPart, Rect)> {
        let Some(bar) = self.dm_bar() else {
            return Vec::new();
        };
        let (bx, by, bw, _) = self.box_rect();
        bar.layout(&self.g, bw).map_or_else(
            |_| Vec::new(),
            |(parts, _)| {
                parts
                    .into_iter()
                    .map(|(p, (x, y, w, h))| (p, (bx + x, by + y, w, h)))
                    .collect()
            },
        )
    }

    /// The bar's enabled button under (x, y).
    pub fn bar_at(&self, x: f32, y: f32) -> Option<BarPart> {
        let bar = self.dm_bar()?;
        self.bar_parts()
            .into_iter()
            .find(|(p, (l, t, w, h))| {
                p.button() && bar.enabled(*p) && x >= *l && x < l + w && y >= *t && y < t + h
            })
            .map(|(p, _)| p)
    }

    /// A click (or UIA Invoke) on one of the bar's buttons. Block asks
    /// first, as egui's `confirm_block`.
    pub fn bar_activate(&mut self, part: BarPart) {
        if !self.dm_bar().is_some_and(|b| b.enabled(part)) {
            return;
        }
        if part == BarPart::Block {
            if let Some((account, request)) = self.live.as_ref().and_then(Live::block_target) {
                self.open_dialog(crate::overlay::Dialog::block(account, request));
            }
            return;
        }
        if let Some(live) = &mut self.live {
            match part {
                BarPart::Accept => live.answer_request(true),
                BarPart::Decline => live.answer_request(false),
                BarPart::Unblock => live.unblock_open(),
                BarPart::Join => live.join_channel(),
                BarPart::Block | BarPart::Text | BarPart::Error => return,
            }
        }
        self.bar_changed();
    }

    /// The bar appeared, went, or its state changed: the composer's slot
    /// is laid out and drawn again.
    pub fn bar_changed(&mut self) {
        if self.dm_bar().is_some() {
            self.set_composer_focus(false);
        }
        self.dirty.layout = true;
        self.dirty.composer = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }

    pub fn track_bar_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.bar_at(x, y));
        if hover != self.bar_hover {
            self.bar_hover = hover;
            self.dirty.composer = true;
            self.need = true;
        }
    }

    /// The section's rows (none without a live account).
    pub fn direct_rows(&self) -> Vec<Row> {
        self.live
            .as_ref()
            .filter(|_| self.c.is_live())
            .map_or_else(Vec::new, Live::direct_rows)
    }

    /// The section's top, under the channels and channel invitations.
    pub fn directs_top(&self) -> f32 {
        // Under the channels and their invitations.
        self.invites_top() + self.invites_h()
    }

    /// Row `k`'s rectangle in client DIPs.
    pub fn direct_rect(&self, k: usize) -> Rect {
        (
            RAIL_W + 12.0,
            self.directs_top() + GAP + LABEL_H + PITCH * k as f32,
            self.sidebar_w() - 24.0,
            ROW_H,
        )
    }

    /// The section's label and rows, for UI Automation.
    pub fn directs_rect(&self, n: usize) -> Rect {
        (
            RAIL_W,
            self.directs_top() + GAP,
            self.sidebar_w(),
            LABEL_H + PITCH * n as f32,
        )
    }

    /// The heading's "New direct message" button.
    pub fn new_direct_rect(&self) -> Rect {
        (
            RAIL_W + self.sidebar_w() - 40.0,
            self.directs_top() + GAP,
            28.0,
            28.0,
        )
    }

    pub fn direct_at(&self, x: f32, y: f32) -> Option<Spot> {
        if x < RAIL_W || x >= RAIL_W + self.sidebar_w() {
            return None;
        }
        // Above the section (over the channels) nothing here is hit: no
        // rows to build on every pointer move.
        let top = self.directs_top() + GAP;
        if y < top {
            return None;
        }
        let (n, first_menu) = self
            .live
            .as_ref()
            .filter(|_| self.c.is_live())
            .map_or((0, 0), Live::direct_row_counts);
        let inside = |(l, t, w, h): Rect| x >= l && x < l + w && y >= t && y < t + h;
        if n == 0 {
            return None;
        }
        if inside(self.new_direct_rect()) {
            return Some(Spot::New);
        }
        if inside((RAIL_W, top, self.sidebar_w(), LABEL_H)) {
            return Some(Spot::Heading);
        }
        // Row rects from one layout: `direct_rect` lays out every channel
        // above the DMs each call.
        let (x0, y0, w, h) = self.direct_rect(0);
        if x < x0 || x >= x0 + w || y < y0 {
            return None;
        }
        let k = ((y - y0) / PITCH).floor() as usize;
        if k >= n {
            return None;
        }
        let ry = y0 + PITCH * k as f32;
        if y >= ry + h {
            return None;
        }
        if k >= first_menu {
            let options = (x0 + w - 32.0, ry + (ROW_H - 24.0) / 2.0, 24.0, 24.0);
            if inside(options) {
                return Some(Spot::Options(k));
            }
        }
        Some(Spot::Row(k))
    }

    /// Row `k`'s options button (client DIPs), shown while it is hovered.
    pub fn direct_options_rect(&self, k: usize) -> Rect {
        let (x, y, w, _) = self.direct_rect(k);
        (x + w - 32.0, y + (ROW_H - 24.0) / 2.0, 24.0, 24.0)
    }

    /// The row whose options menu is open.
    pub fn dm_menu_row(&self) -> Option<usize> {
        let Scope::Direct(id) = &self.dm_menu.as_ref()?.scope else {
            return None;
        };
        self.direct_rows()
            .iter()
            .position(|r| r.id.as_ref() == Some(id))
    }

    /// The open menu's items and whether they can change now.
    pub fn dm_menu_items(&self) -> (bool, Vec<MenuItem>) {
        let (Some(m), Some(live)) = (&self.dm_menu, &self.live) else {
            return (false, Vec::new());
        };
        let (enabled, mut items) = live.notify_menu(&m.scope);
        // A rail tile's: the same items for any listed space.
        if let (Some(_), Scope::Space(id)) = (m.rail, &m.scope) {
            let Some(invite) = live.listed_can(id, caper_client::permissions::CREATE_INVITES)
            else {
                return (false, Vec::new());
            };
            let mut pos = 0;
            if live.space_has_unread(id) {
                items.insert(pos, MenuItem::MarkSpaceRead);
                pos += 1;
            }
            items.insert(pos, MenuItem::Browse);
            pos += 1;
            if invite {
                items.insert(pos, MenuItem::Invite);
                pos += 1;
            }
            if live.space_icon_url(&m.scope).is_some() {
                items.insert(pos, MenuItem::CopyIconLink);
            }
            if live.listed_can(id, caper_client::permissions::SETTINGS) == Some(true) {
                items.push(MenuItem::SpaceSettings);
            }
            // Its owner can't leave it.
            if !live.owns_listed_space(id) {
                items.push(MenuItem::Leave(true));
            }
            return (enabled, items);
        }
        // The space's opens with Mark as read (when unread) / Browse channels
        // and ends with leaving it, as egui's (an owner can't leave a space).
        if let Scope::Space(id) = &m.scope {
            let mut pos = 0;
            if live.space_has_unread(id) {
                items.insert(pos, MenuItem::MarkSpaceRead);
                pos += 1;
            }
            items.insert(pos, MenuItem::Browse);
            pos += 1;
            let invite = live.can_invite(&m.scope);
            if invite {
                items.insert(pos, MenuItem::Invite);
                pos += 1;
            }
            if live.space_icon_url(&m.scope).is_some() {
                items.insert(pos, MenuItem::CopyIconLink);
            }
        }
        if matches!(m.scope, Scope::Channel { .. }) && live.can_invite(&m.scope) {
            items.push(MenuItem::Invite);
        }
        // The owner's Channel settings come before Leave channel, and Space
        // settings where others have Leave space, as on web.
        let manage = live.can_manage(&m.scope);
        match &m.scope {
            Scope::Channel { .. } => {
                if manage {
                    items.push(MenuItem::ChannelSettings);
                }
                items.push(MenuItem::Leave(false));
            }
            Scope::Space(_) => {
                if manage {
                    items.push(MenuItem::SpaceSettings);
                }
                if live.can_leave_space() {
                    items.push(MenuItem::Leave(true));
                }
            }
            // A group's, after its notification items, as on web.
            Scope::Direct(id) if live.is_group(id) => {
                items.push(MenuItem::GroupSettings);
                items.push(MenuItem::LeaveGroup);
            }
            _ => {}
        }
        (enabled, items)
    }

    /// The menu (client DIPs), beside its row, kept in the window.
    pub fn dm_menu_rect(&self) -> Rect {
        let h = self.dm_menu_items().1.len() as f32 * MENU_ITEM_H + 12.0;
        let y = self.dm_menu_anchor().unwrap_or(0.0);
        let rail = self.dm_menu.as_ref().and_then(|m| m.rail);
        (
            match rail {
                Some(i) => {
                    let (x, _, w, _) = Self::space_rect(i);
                    x + w + 8.0
                }
                None => RAIL_W + self.sidebar_w() - 8.0,
            },
            y.min(self.h - 8.0 - h).max(8.0),
            MENU_W,
            h,
        )
    }

    pub fn dm_item_rect(&self, k: usize) -> Rect {
        let (x, y, w, _) = self.dm_menu_rect();
        (
            x + 6.0,
            y + 6.0 + k as f32 * MENU_ITEM_H,
            w - 12.0,
            MENU_ITEM_H,
        )
    }

    /// Opens or closes row `k`'s options menu.
    pub fn toggle_dm_menu(&mut self, k: usize) {
        let scope = self
            .direct_rows()
            .get(k)
            .filter(|r| r.menu())
            .and_then(|r| r.id.clone())
            .map(Scope::Direct);
        self.toggle_scope_menu(scope);
    }

    /// Opens `scope`'s notification menu, or closes it when it is the open
    /// one; opening loads the settings, as egui's menus do.
    pub fn toggle_scope_menu(&mut self, scope: Option<Scope>) {
        let same = scope.is_some() && self.dm_menu.as_ref().map(|m| &m.scope) == scope.as_ref();
        self.dm_menu = match scope {
            Some(scope) if !same => {
                if let Some(live) = &mut self.live {
                    live.load_notifications();
                }
                Some(DmMenu {
                    scope,
                    hover: None,
                    rail: None,
                })
            }
            _ => None,
        };
        self.dm_menu_changed();
        self.events |= crate::EV_FOCUS;
    }

    /// Opens or closes rail tile `i`'s menu: the space name's, beside it.
    pub fn toggle_rail_menu(&mut self, i: usize) {
        let open = self.dm_menu.as_ref().is_some_and(|m| m.rail == Some(i));
        let id = self.ids.spaces.get(i).cloned();
        let listed = id.as_ref().is_some_and(|id| {
            self.c.is_live()
                && self
                    .live
                    .as_ref()
                    .is_some_and(|live| live.listed_can(id, 0).is_some())
        });
        self.dm_menu = match id {
            Some(id) if listed && !open => {
                if let Some(live) = &mut self.live {
                    live.load_notifications();
                }
                Some(DmMenu {
                    scope: Scope::Space(id),
                    hover: None,
                    rail: Some(i),
                })
            }
            _ => None,
        };
        self.dm_menu_changed();
        self.events |= crate::EV_FOCUS;
    }

    /// Runs a rail menu's Browse, Invite, Space settings or Leave once its
    /// space is the open one.
    pub fn run_rail_action(&mut self) {
        let ready = self.rail_action.as_ref().is_some_and(|(id, _)| {
            self.ids.spaces.get(self.c.space) == Some(id)
                && self.live.as_ref().and_then(|live| live.detail_space_id()) == Some(id.as_str())
        });
        if !ready {
            return;
        }
        let Some((id, item)) = self.rail_action.take() else {
            return;
        };
        match item {
            MenuItem::Browse => self.open_browse(),
            MenuItem::Invite => self.open_invite_people(None),
            MenuItem::SpaceSettings => self.open_manage_space(),
            MenuItem::Leave(_) => {
                if let Some(leave) = self
                    .live
                    .as_ref()
                    .and_then(|l| l.leave_target(&Scope::Space(id)))
                {
                    self.open_dialog(crate::overlay::Dialog::leave(leave));
                }
            }
            _ => {}
        }
    }

    /// The open space's notification scope, in a live account.
    pub fn space_scope(&self) -> Option<Scope> {
        self.live.as_ref()?;
        if !self.c.is_live() {
            return None;
        }
        Some(Scope::Space(self.ids.spaces.get(self.c.space)?.clone()))
    }

    /// Space `i`'s bell-slash label while it is muted (the rail's badge).
    pub fn space_muted(&self, i: usize) -> Option<String> {
        let live = self.live.as_ref().filter(|_| self.c.is_live())?;
        live.muted(&Scope::Space(self.ids.spaces.get(i)?.clone()))
    }

    /// Channel `i`'s notification scope, in a live account.
    pub fn channel_scope(&self, i: usize) -> Option<Scope> {
        let Some(Scope::Space(space)) = self.space_scope() else {
            return None;
        };
        Some(Scope::Channel {
            space,
            channel: self.ids.channels.get(i)?.clone(),
        })
    }

    /// The sidebar header's space options button (client DIPs).
    pub fn space_options_rect(&self) -> Rect {
        (
            RAIL_W + self.sidebar_w() - 40.0 - if self.is_narrow() { 44.0 } else { 0.0 },
            13.0,
            28.0,
            28.0,
        )
    }

    /// Channel `i`'s options button (client DIPs), shown while its row is
    /// hovered.
    pub fn channel_options_rect(&self, i: usize) -> Rect {
        let (x, y, w, h) = self.channel_rect(i);
        (x + w - 30.0, y + (h - 24.0) / 2.0, 24.0, 24.0)
    }

    /// The top of what the open menu sits beside: its DM or channel row,
    /// or the sidebar header; None once that is no longer shown.
    fn dm_menu_anchor(&self) -> Option<f32> {
        let here = |space: &String| self.ids.spaces.get(self.c.space) == Some(space);
        let menu = self.dm_menu.as_ref()?;
        if let Some(i) = menu.rail {
            return (i < self.ids.spaces.len()).then(|| Self::space_rect(i).1);
        }
        match &menu.scope {
            Scope::Direct(_) => self.dm_menu_row().map(|k| self.direct_rect(k).1),
            Scope::Channel { space, channel } if here(space) => self
                .ids
                .channels
                .iter()
                .position(|c| c == channel)
                .map(|i| self.channel_rect(i).1),
            Scope::Space(space) if here(space) => Some(HEADER_H - 6.0),
            _ => None,
        }
    }

    /// Whether (x, y) is on the button that opened the open menu.
    fn on_menu_button(&self, x: f32, y: f32) -> bool {
        if let Some(i) = self.dm_menu.as_ref().and_then(|m| m.rail) {
            return contains(Self::space_rect(i), x, y);
        }
        match self.dm_menu.as_ref().map(|m| &m.scope) {
            Some(Scope::Direct(_)) => {
                matches!(self.direct_at(x, y), Some(Spot::Options(k)) if Some(k) == self.dm_menu_row())
            }
            Some(Scope::Channel { channel, .. }) => self
                .ids
                .channels
                .iter()
                .position(|c| c == channel)
                .is_some_and(|i| contains(self.channel_options_rect(i), x, y)),
            Some(Scope::Space(_)) => contains(self.space_options_rect(), x, y),
            _ => false,
        }
    }

    pub fn close_dm_menu(&mut self) {
        if self.dm_menu.take().is_some() {
            self.dm_menu_changed();
            self.events |= crate::EV_FOCUS;
        }
    }

    pub fn dm_menu_changed(&mut self) {
        self.dirty.dm_menu = true;
        self.dirty.sidebar = true;
        self.events |= crate::EV_SCREEN;
        self.need = true;
    }

    /// Chooses item `k`; the menu closes, as egui's does.
    pub fn dm_menu_activate(&mut self, k: usize) {
        let (enabled, items) = self.dm_menu_items();
        let Some(item) = items.get(k).filter(|i| i.usable(enabled)) else {
            return;
        };
        let Some(scope) = self.dm_menu.as_ref().map(|m| m.scope.clone()) else {
            return;
        };
        // A rail tile's Browse, Invite, Space settings and Leave open its
        // space first, then run (`run_rail_action`).
        let rail = self.dm_menu.as_ref().and_then(|m| m.rail);
        if let (Some(i), Scope::Space(id)) = (rail, &scope)
            && matches!(
                item,
                MenuItem::Browse | MenuItem::Invite | MenuItem::SpaceSettings | MenuItem::Leave(_)
            )
        {
            self.rail_action = Some((id.clone(), item.clone()));
            self.dm_menu = None;
            self.dm_menu_changed();
            self.select_space(i);
            return self.run_rail_action();
        }
        if *item == MenuItem::MarkSpaceRead {
            self.dm_menu = None;
            self.dm_menu_changed();
            if let (Scope::Space(space), Some(live)) = (&scope, self.live.as_mut()) {
                live.mark_space_read(space);
                // Its rail badge and channel dots clear at once.
                self.dirty.rail = true;
                self.dirty.sidebar = true;
                self.events |= crate::EV_ROWS;
                self.need = true;
            }
            return;
        }
        if *item == MenuItem::Browse {
            self.dm_menu = None;
            self.dm_menu_changed();
            return self.open_browse();
        }
        if *item == MenuItem::Invite {
            self.dm_menu = None;
            self.dm_menu_changed();
            let channel = match scope {
                Scope::Channel { channel, .. } => Some(channel),
                _ => None,
            };
            return self.open_invite_people(channel);
        }
        if *item == MenuItem::CopyIconLink {
            self.dm_menu = None;
            self.dm_menu_changed();
            if let Some(url) = self.live.as_ref().and_then(|l| l.space_icon_url(&scope)) {
                crate::set_clipboard(self.hwnd, &crate::gfx::wide(&url));
            }
            return;
        }
        if *item == MenuItem::SpaceSettings {
            self.dm_menu = None;
            self.dm_menu_changed();
            return self.open_manage_space();
        }
        if *item == MenuItem::ChannelSettings {
            self.dm_menu = None;
            self.dm_menu_changed();
            if let Scope::Channel { channel, .. } = &scope {
                self.open_channel_settings(channel);
            }
            return;
        }
        if let (MenuItem::GroupSettings | MenuItem::LeaveGroup, Scope::Direct(id)) = (item, &scope)
        {
            let leave = *item == MenuItem::LeaveGroup;
            self.dm_menu = None;
            self.dm_menu_changed();
            return self.open_group_settings(id, leave);
        }
        if let MenuItem::Leave(_) = item {
            self.dm_menu = None;
            self.dm_menu_changed();
            if let Some(leave) = self.live.as_ref().and_then(|l| l.leave_target(&scope)) {
                self.open_dialog(crate::overlay::Dialog::leave(leave));
            }
            return;
        }
        // Hide muted channels stays open, as web's checkbox, so the list
        // can be watched changing under it.
        let keep = matches!(item, MenuItem::HideMuted(_));
        if let Some(live) = &mut self.live {
            live.menu_choose(&scope, item);
        }
        if !keep {
            self.dm_menu = None;
        }
        self.dm_menu_changed();
        self.mutes_changed();
    }

    /// Input while a conversation's options menu is open.
    pub fn dm_menu_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
    ) -> Option<Option<LRESULT>> {
        let done = Some(Some(LRESULT(0)));
        let (enabled, items) = self.dm_menu_items();
        let hit = (0..items.len())
            .find(|&k| contains(self.dm_item_rect(k), x, y))
            .filter(|&k| items[k].usable(enabled));
        let inside = contains(self.dm_menu_rect(), x, y);
        // The open row's own button only closes it.
        let own = self.on_menu_button(x, y);
        let m = self.dm_menu.as_mut()?;
        match msg {
            WM_MOUSEMOVE => {
                if hit != m.hover {
                    m.hover = hit;
                    self.dirty.dm_menu = true;
                    self.need = true;
                }
                if inside { done } else { None }
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click (such as toggling Hide muted channels straight back off)
            // arrives as WM_LBUTTONDBLCLK.
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(k) = hit {
                    self.dm_menu_activate(k);
                    return done;
                }
                if inside {
                    return done;
                }
                self.close_dm_menu();
                if own { done } else { None }
            }
            WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_MBUTTONDBLCLK
                if inside =>
            {
                done
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let choices: Vec<usize> = (0..items.len()).filter(|&k| items[k].action()).collect();
                let at = m.hover.and_then(|h| choices.iter().position(|&c| c == h));
                let n = choices.len();
                match vk {
                    VK_ESCAPE => {
                        self.close_dm_menu();
                        return done;
                    }
                    VK_DOWN if n > 0 => m.hover = Some(choices[at.map_or(0, |p| (p + 1) % n)]),
                    VK_UP if n > 0 => {
                        m.hover = Some(choices[at.map_or(n - 1, |p| (p + n - 1) % n)])
                    }
                    VK_RETURN | VK_SPACE => {
                        if let Some(k) = m.hover {
                            self.dm_menu_activate(k);
                        }
                        return done;
                    }
                    _ => return done,
                }
                self.dirty.dm_menu = true;
                self.events |= crate::EV_FOCUS;
                self.need = true;
                done
            }
            WM_MOUSEWHEEL => {
                self.close_dm_menu();
                None
            }
            WM_SETCURSOR if inside => {
                let cursor = if hit.is_some() { IDC_HAND } else { IDC_ARROW };
                unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
                Some(Some(LRESULT(1)))
            }
            _ => None,
        }
    }

    /// Redraws the options menu when it or the sidebar changed.
    pub fn draw_dm_menu(&mut self) -> Result<()> {
        if !(std::mem::take(&mut self.dirty.dm_menu) || self.dirty.sidebar) {
            return Ok(());
        }
        if self.dm_menu_anchor().is_none() {
            return self.dm_menu_p.offset(-100_000.0, 0.0);
        }
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let (enabled, items) = self.dm_menu_items();
        let hover = self.dm_menu.as_ref().and_then(|m| m.hover);
        let (mx, my, mw, mh) = self.dm_menu_rect();
        let g = &self.g;
        self.dm_menu_p.ensure(g, px(mw), px(mh))?;
        self.dm_menu_p.offset((mx * s).round(), (my * s).round())?;
        self.dm_menu_p.draw(s, |dc| {
            unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
            let r = rect(0.5, 0.5, mw - 0.5, mh - 0.5);
            fill_round(dc, r, RADIUS_POPOVER, &g.brushes.surface);
            stroke_round(dc, r, RADIUS_POPOVER, &g.brushes.border);
            for (k, item) in items.iter().enumerate() {
                let (x, y, w, h) = (6.0, 6.0 + k as f32 * MENU_ITEM_H, mw - 12.0, MENU_ITEM_H);
                let live = item.usable(enabled);
                if live && hover == Some(k) {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                }
                // Each item's icon leads, labels line up after it; choices
                // sit under their heading, the current one ticked.
                let cy = y + h / 2.0;
                let indent = if item.choice() { 48.0 } else { 32.0 };
                let danger = matches!(
                    item,
                    MenuItem::Note(_, true) | MenuItem::Leave(true) | MenuItem::LeaveGroup
                );
                let color = if danger {
                    crate::theme::error()
                } else if live {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                };
                if let Some(icon) = item.icon() {
                    crate::icons::draw(
                        dc,
                        icon,
                        rect(x + 8.0, cy - 8.0, x + 24.0, cy + 8.0),
                        color,
                        1.0,
                    );
                }
                if item.chosen() {
                    crate::icons::draw(
                        dc,
                        Icon::Check,
                        rect(x + 30.0, cy - 7.0, x + 44.0, cy + 7.0),
                        crate::theme::text(),
                        if live { 1.0 } else { 0.5 },
                    );
                }
                // A checkbox item's tick at the end, as web's.
                let check = matches!(item, MenuItem::HideMuted(_));
                if let MenuItem::HideMuted(true) = item {
                    crate::icons::draw(
                        dc,
                        Icon::Check,
                        rect(x + w - 24.0, cy - 8.0, x + w - 8.0, cy + 8.0),
                        crate::theme::text(),
                        if live { 1.0 } else { 0.5 },
                    );
                }
                let room = w - indent - if check { 30.0 } else { 6.0 };
                let l = g.layout(
                    &gfx::wide(&item.label()),
                    &g.formats.dialog_note,
                    room.max(1.0),
                )?;
                let lm = gfx::metrics(&l);
                let brush = match item {
                    _ if danger => &g.brushes.error,
                    _ if !live => &g.brushes.muted,
                    _ => &g.brushes.text,
                };
                text::draw(dc, &l, x + indent, y + (h - lm.height) / 2.0, brush);
            }
            Ok(())
        })
    }

    pub fn direct_click(&mut self, spot: Spot) {
        match spot {
            Spot::New => self.open_start_direct(),
            Spot::Row(k) => self.open_direct_row(k),
            Spot::Options(k) => self.toggle_dm_menu(k),
            Spot::Heading => {}
        }
    }

    /// Opens row `k`'s DM (your own is created first when it is new), or
    /// opens or closes "Message requests".
    pub fn open_direct_row(&mut self, k: usize) {
        let Some(row) = self.direct_rows().into_iter().nth(k) else {
            return;
        };
        if !matches!(row.kind, RowKind::Requests { .. }) {
            self.set_browsing(false);
        }
        let Some(live) = &mut self.live else { return };
        match (row.kind, row.own, row.id) {
            (RowKind::Requests { open }, ..) => {
                live.requests_open = !open;
                self.dirty.sidebar = true;
                self.events |= crate::EV_ROWS;
                self.need = true;
            }
            (_, true, _) => live.open_self_direct(),
            (_, false, Some(id)) => live.open_direct(id),
            (_, false, None) => {}
        }
    }

    /// The members column's width: none in a DM, as in egui.
    pub fn members_w(&self) -> f32 {
        let hidden = if self.is_narrow() {
            !self.narrow.members || !self.chat_shown()
        } else {
            self.members_hidden
        };
        if self.c.direct.is_some() || !self.c.has_conversation() || hidden {
            0.0
        } else {
            self.member_width()
        }
    }

    /// The open DM's name or note changed.
    pub fn direct_head_changed(&mut self) {
        let head = self.live.as_ref().and_then(Live::direct_head);
        if self.c.direct != head && self.c.direct.is_some() {
            self.c.direct = head;
            self.dirty.header = true;
            self.dirty.composer = true;
            self.need = true;
        }
    }

    /// "No messages yet." and its note in an empty live conversation,
    /// centred in the history.
    pub fn flush_empty_squishy(&mut self) {
        if let Some((squishes, flings)) = self.empty_squishy_batcher.take()
            && let Some(l) = &self.live
        {
            l.report_squishes(squishes, flings);
        }
    }

    fn set_empty_squishy_timer(&mut self, on: bool) {
        if self.empty_squishy_timer == on {
            return;
        }
        self.empty_squishy_timer = on;
        unsafe {
            if on {
                let _ = SetTimer(Some(self.hwnd), crate::TIMER_EMPTY_SQUISHY, 16, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), crate::TIMER_EMPTY_SQUISHY);
            }
        }
        if !on {
            self.empty_squishy_last = None;
        }
    }

    pub fn empty_squishy_tick(&mut self) {
        if self.empty_squishy_bounds.is_none() {
            self.set_empty_squishy_timer(false);
            return;
        }
        let inactive =
            unsafe { IsIconic(self.hwnd).as_bool() || GetForegroundWindow() != self.hwnd };
        if inactive {
            self.set_empty_squishy_timer(false);
            return;
        }
        let now = std::time::Instant::now();
        let dt = self
            .empty_squishy_last
            .replace(now)
            .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32());
        self.empty_squishy
            .set_reduced_motion(!crate::files::motion());
        if self.empty_squishy.is_idle_at_rest() {
            self.flush_empty_squishy();
            self.set_empty_squishy_timer(false);
            // Reduced motion may have just settled its pose: drawn once more.
            self.empty_drawn = None;
            self.need = true;
            return;
        }
        self.empty_squishy.step(dt);
        if let Some((squishes, flings)) = self.empty_squishy_batcher.tick(dt)
            && let Some(l) = &self.live
        {
            l.report_squishes(squishes, flings);
        }
        self.empty_drawn = None;
        self.need = true;
    }

    pub fn empty_squishy_hit(&self, x: f32, y: f32) -> bool {
        let Some((bx, by, bw, bh)) = self.empty_squishy_bounds else {
            return false;
        };
        x >= bx && x <= bx + bw && y >= by && y <= by + bh
    }

    /// The empty stage's "Message <owner>" button is under (`x`, `y`).
    pub fn empty_message_hit(&self, x: f32, y: f32) -> bool {
        self.empty_message_bounds
            .is_some_and(|(bx, by, bw, bh)| x >= bx && x < bx + bw && y >= by && y < by + bh)
    }

    /// Where the empty stage's "Message <owner>" button is drawn, if shown.
    pub fn empty_message_rect(&self) -> Option<Rect> {
        self.empty_message_bounds
    }

    /// Primary action drawn on the empty stage / solo empty channel:
    /// Message <owner>, Create your first space, or Invite people.
    fn empty_action(&self) -> Option<(Icon, String)> {
        let live = self.live.as_ref()?;
        if !self.c.has_conversation() {
            if let Some(owner) = live.space_owner_to_message() {
                return Some((
                    Icon::MessageCircle,
                    format!("Message {}", owner.display_name),
                ));
            }
            if live.has_no_spaces() {
                return Some((Icon::Plus, "Create your first space".into()));
            }
        } else if live.solo_space_can_invite() {
            return Some((Icon::UserPlus, "Invite people".into()));
        }
        None
    }

    /// Its label, as drawn.
    pub fn empty_message_name(&self) -> String {
        self.empty_action()
            .map_or_else(String::new, |(_, label)| label)
    }

    /// Activates the empty stage's primary action button.
    pub fn message_space_owner(&mut self) {
        self.set_browsing(false);
        if !self.c.has_conversation() {
            if self
                .live
                .as_ref()
                .and_then(Live::space_owner_to_message)
                .is_some()
            {
                if let Some(live) = &mut self.live {
                    live.message_space_owner();
                }
            } else if self.live.as_ref().is_some_and(Live::has_no_spaces) {
                self.open_dialog(Dialog::create_space());
            }
        } else if self.live.as_ref().is_some_and(Live::solo_space_can_invite) {
            self.open_invite_people(self.ids.open.clone());
        }
        self.need = true;
    }

    pub fn empty_squishy_move(&mut self, x: f32, y: f32) -> bool {
        let hover = self.empty_message_hit(x, y);
        if hover != self.empty_message_hover {
            self.empty_message_hover = hover;
            self.empty_drawn = None;
            self.need = true;
        }
        let Some(bounds) = self.empty_squishy_bounds else {
            return false;
        };
        let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
        let dragging = self.empty_squishy.pressed;
        if dragging || self.empty_squishy_hit(x, y) {
            self.empty_squishy.move_pointer(nx, ny);
            self.empty_drawn = None;
            self.need = true;
        } else if self.empty_squishy.hovering {
            self.empty_squishy.leave_pointer();
            self.empty_drawn = None;
            self.need = true;
        }
        dragging
    }

    pub fn empty_squishy_leave(&mut self) {
        if std::mem::take(&mut self.empty_message_hover) {
            self.empty_drawn = None;
            self.need = true;
        }
        if self.empty_squishy.hovering {
            self.empty_squishy.leave_pointer();
            self.empty_drawn = None;
            self.need = true;
        }
    }

    pub fn empty_squishy_down(&mut self, x: f32, y: f32) -> bool {
        let Some(bounds) = self.empty_squishy_bounds else {
            return false;
        };
        if !self.empty_squishy_hit(x, y) {
            return false;
        }
        let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
        self.empty_squishy.press(nx, ny);
        caper_client::voice::play_squishy_sound(
            caper_client::squishy::SquishySound::Squish,
            self.empty_squishy.pokes,
        );
        self.empty_drawn = None;
        self.need = true;
        true
    }

    pub fn empty_squishy_up(&mut self) -> bool {
        if !self.empty_squishy.pressed {
            return false;
        }
        let flung = self.empty_squishy.release();
        caper_client::voice::play_squishy_sound(
            caper_client::squishy::SquishySound::for_release(self.empty_squishy.mood),
            self.empty_squishy.pokes,
        );
        // A squish counts when it is let go, so a press-and-drag is one squish.
        if let Some((squishes, flings)) = self.empty_squishy_batcher.record(1, u32::from(flung))
            && let Some(l) = &self.live
        {
            l.report_squishes(squishes, flings);
        }
        self.empty_drawn = None;
        self.need = true;
        true
    }

    pub fn draw_empty(&mut self) -> Result<()> {
        let shown = self.live.is_some() && self.c.is_live() && self.c.messages.is_empty();
        if !shown {
            self.set_empty_squishy_timer(false);
            self.flush_empty_squishy();
            self.empty_drawn = None;
            self.empty_message_bounds = None;
            // Bounds mark a panel on screen. `empty_drawn` only caches its
            // last frame, and the caper's animation clears it, so it can't
            // say whether the panel still needs moving away.
            if self.empty_squishy_bounds.take().is_none() {
                return Ok(());
            }
            return self.empty_p.hide();
        }
        let scene_key = self
            .live
            .as_ref()
            .and_then(Live::channel_id)
            .map(str::to_owned)
            .unwrap_or_else(|| "empty-stage".to_owned());
        if self.empty_squishy_key.as_deref() != Some(scene_key.as_str()) {
            self.flush_empty_squishy();
            self.empty_squishy = caper_client::squishy::SquishyCaper::new(!crate::files::motion());
            self.empty_squishy_key = Some(scene_key);
            self.empty_drawn = None;
        }
        let inactive =
            unsafe { IsIconic(self.hwnd).as_bool() || GetForegroundWindow() != self.hwnd };
        self.set_empty_squishy_timer(!inactive && !self.empty_squishy.is_idle_at_rest());
        let (title, note) = self.c.empty_text();
        // Primary CTA under the empty-state note: Message <owner>, Create your first space, or Invite people.
        let action = self.empty_action();
        let message = action.as_ref().map(|(_, label)| label.clone());
        let action_icon = action.as_ref().map(|(icon, _)| *icon);
        let lw = self.list_w();
        let vh = self.vh();
        // Unchanged text, place and scale, and a caper that hasn't moved
        // (its handlers clear `empty_drawn`): the last frame stands.
        let key = (
            (title, note),
            [lw, self.list_x(), vh, self.history_y(), self.scale],
            message,
            self.empty_message_hover,
        );
        if self.empty_drawn.as_ref() == Some(&key) {
            return Ok(());
        }
        let note = key.0.1.clone();
        let message = key.2.clone();
        let hover = key.3;
        self.empty_drawn = Some(key);
        let s = self.scale;
        let g = &self.g;
        let w = (lw - 48.0).max(40.0);
        let t = title
            .map(|t| g.layout(&gfx::wide(t), &g.formats.message, w))
            .transpose()?;
        let n = g.layout(&gfx::wide(&note), &g.formats.head, w)?;
        for l in t.iter().chain([&n]) {
            unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        }
        const CAPER_SIZE: f32 = 144.0;
        let caper_h = CAPER_SIZE + 4.0;
        let th = t.as_ref().map_or(0.0, |l| gfx::metrics(l).height + 4.0);
        let text_h = caper_h + th + gfx::metrics(&n).height;
        const BUTTON_H: f32 = 38.0;
        const BUTTON_GAP: f32 = 18.0;
        let button_w = match &message {
            Some(label) => {
                let l = crate::overlay::layout(g, label, &g.formats.button, w)?;
                (crate::overlay::width(&l) + crate::overlay::BUTTON_ICON_W + 32.0).min(w)
            }
            None => 0.0,
        };
        let h = text_h
            + if message.is_some() {
                BUTTON_GAP + BUTTON_H
            } else {
                0.0
            };
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let panel_x = self.list_x() + 24.0;
        let panel_y = self.history_y() + (vh - h) / 2.0;
        let left = ((w - CAPER_SIZE) / 2.0).max(0.0);
        self.empty_squishy_bounds = Some((panel_x + left, panel_y, CAPER_SIZE, CAPER_SIZE));
        let button = (
            (w - button_w) / 2.0,
            text_h + BUTTON_GAP,
            button_w,
            BUTTON_H,
        );
        self.empty_message_bounds = message.is_some().then_some((
            panel_x + button.0,
            panel_y + button.1,
            button.2,
            button.3,
        ));
        self.empty_p.ensure(g, px(w), px(h))?;
        self.empty_p
            .offset((panel_x * s).round(), (panel_y * s).round())?;
        let squishy = &self.empty_squishy;
        self.empty_p.draw(s, |dc| {
            unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
            crate::squishy::draw(g, dc, (left, 0.0, CAPER_SIZE, CAPER_SIZE), squishy)?;
            if let Some(t) = &t {
                text::draw(dc, t, 0.0, caper_h, &g.brushes.text);
            }
            text::draw(dc, &n, 0.0, caper_h + th, &g.brushes.muted);
            if let (Some(icon), Some(label)) = (action_icon, &message) {
                crate::overlay::draw_icon_button(
                    g,
                    dc,
                    icon,
                    label,
                    button,
                    Tone::Primary,
                    if hover { 2 } else { 1 },
                )?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_labels_read_like_eguis() {
        let row = Row {
            kind: RowKind::Direct,
            id: Some("dm".into()),
            name: "Maya".into(),
            note: None,
            own: false,
            unread: true,
            count: Some(3),
            color: 0,
            initials: "M".into(),
            avatar: crate::avatars::Avatar::default(),
            back: None,
            active: false,
            muted: None,
            error: None,
        };
        assert_eq!(row.label(), "Maya, 3 unread messages");
        let row = Row {
            count: None,
            note: Some("Request sent".into()),
            ..row
        };
        assert_eq!(row.label(), "Maya Request sent, unread activity");
        let row = Row {
            unread: false,
            note: Some("you".into()),
            ..row
        };
        assert_eq!(row.label(), "Maya you");
        let row = Row {
            kind: RowKind::Request,
            note: Some("@maya".into()),
            ..row
        };
        assert_eq!(row.label(), "Message request from Maya @maya");
        let row = Row {
            kind: RowKind::Notifications,
            name: "Notifications".into(),
            count: Some(2),
            ..row
        };
        assert_eq!(row.label(), "Notifications \u{b7} 2");
    }
}
