#![allow(non_upper_case_globals)]
//! UI Automation provider: a fragment tree of the space rail, channels, the
//! realized message rows, members and the composer. Providers are
//! lightweight handles (a node id); every call reads the live app state on
//! the UI thread, so nothing is mirrored per frame.
//!
//! The composer implements Value and Text/Text2 (value, caret, selection,
//! bounding rectangles). Each message row implements Text too, over its
//! plain text: screen readers can read it by character, word and line, find
//! its bounds and select in it (the selection is the history's selection).
use crate::actions::{PPart, Tool};
use crate::attachment_editor::Part as EPart;
use crate::forward::Control as FPart;
use crate::gifs::GPart;
use crate::list::Action;
use crate::list::ForwardPart;
use crate::member_search::Part as SPartM;
use crate::overlay::{Kind, Part as DPart};
use crate::pins::Part as PinPart;
use crate::profile::PPart as CPart;
use crate::settings::SPart;
use crate::signin::Part;
use crate::thread::Part as TPart;
use crate::viewer::{Part as MPart, Viewer};
use crate::{App, composer::Composer, gfx};
use caper_client::notifications::Status;
use std::cell::Cell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;
use windows::core::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    Root,
    Rail,
    Space(usize),
    Channels,
    Channel(usize),
    /// The sidebar's direct messages and their rows.
    Directs,
    Direct(usize),
    /// The section heading's "New direct message".
    NewDirect,
    /// The request or blocked bar in place of the composer, and its parts.
    Bar(crate::directs::BarPart),
    /// The recording bar in place of the composer, and its parts.
    Rec(crate::recording::RPart),
    /// "Waiting for @x to accept" above the composer (or `Scheduled for
    /// …`, or the scheduled messages bar).
    Waiting,
    /// The scheduled messages list under that bar: a row's text, field
    /// and buttons (`schedule::Inline`'s slots).
    Scheduled(u16),
    /// Who is typing, above the composer: a polite live region, as web's
    /// `role="status"`.
    Typing,
    /// Row `i`'s failed reaction text, an assertive live region before its
    /// Retry reaction and Dismiss.
    ReactionError(usize),
    /// A part of Settings, which replaces the tree while shown.
    Settings(crate::settings::SPart),
    /// Row `k`'s options button, and the conversation menu it opens with
    /// its items.
    DirectOptions(usize),
    /// The sidebar header's space options and each channel's options
    /// button, which open the same notification menu.
    SpaceOptions,
    ChannelOptions(usize),
    DmMenu,
    DmItem(usize),
    /// The account panel's Notifications and Feedback rows, above the
    /// account row.
    Inbox(usize),
    /// The account footer's gear (Settings), your avatar ("Do Not
    /// Disturb"), its menu and the menu's items.
    Gear,
    Me,
    /// The account bar's Mute, Deafen and device chevrons.
    Audio(crate::settings::FootButton),
    /// The header's Show/Hide member list button.
    MembersToggle,
    /// The header's Search bar / button.
    SearchButton,
    /// The header's Pins button, and the Pins dialog's parts, which replace
    /// the tree while shown.
    PinsButton,
    /// The header's Group settings, in a group DM.
    GroupButton,
    /// The header's Call in a DM that can hold one.
    CallButton,
    /// An incoming call card's Decline or Accept (`ring`).
    Ring(crate::ring::Part),
    Pins(crate::pins::Part),
    /// "Update available" above the footer (`updates`).
    UpdateDock,
    AccountMenu,
    AccountItem(usize),
    History,
    Row(usize),
    /// A row's reaction chip or its error's Retry/Dismiss button.
    Control(usize, Action),
    Members,
    Member(usize),
    /// A large space's Show more members, after its last member.
    MemberMore,
    /// The member list's Search members, its field and Clear and close.
    MemberSearch(SPartM),
    Resize(crate::panes::Pane),
    Narrow(crate::narrow::Part),
    Composer,
    /// A part of the sign-in form, which replaces the tree while shown.
    Sign(Part),
    /// The open message menu and its items.
    Menu,
    MenuItem(usize),
    /// A part of the open dialog, which replaces the tree while shown.
    Dialog(DPart),
    /// Profile editing has its own identities, separate from message dialogs.
    ProfileEdit(DPart),
    ForwardDialog(DPart),
    AttachmentEditor(EPart),
    /// The media viewer (its panel) and its parts, which replace the tree while shown.
    Viewer(MPart),
    /// A row's hover-toolbar control, reachable without hovering.
    Tool(usize, Tool),
    MenuClose,
    /// The reaction picker and its parts.
    Picker,
    Pick(PPart),
    /// The composer's GIF picker and its parts.
    Gifs,
    Gif(GPart),
    /// "Replying to …" above the composer, and its Cancel reply.
    Reply,
    ReplyCancel,
    /// The history's head: "Load older messages" and its other states.
    Older,
    /// The history's foot after View original: Load newer messages.
    Newer,
    /// "You're viewing older messages", floating over the history's
    /// bottom (`jump`): its label (text) and its Jump to latest button.
    JumpLabel,
    Jump,
    /// "3 unread messages", floating over the history's top
    /// (`unread_banner`): its label (text) and its two buttons.
    UnreadLabel,
    Unread(crate::unread_banner::Part),
    /// The empty stage's "Message <owner>" button, when the space has no
    /// channels to browse.
    EmptyMessage,
    /// View original on row `i`'s quote.
    Original(usize),
    /// Row `i`'s "(edited)" marker, which opens its message history.
    Edited(usize),
    /// Person `k` named on join line `i`, which opens their profile card.
    Joiner(usize, usize),
    /// Row `i`'s attachment `k`.
    File(usize, usize),
    Video(crate::video::Control),
    /// Row `i`'s link preview part `k` (a link, image or player).
    Embed(usize, usize),
    /// Row `i`'s hidden text spoiler `k` (its index in `list::Row::spoilers`),
    /// a button that reveals it, as web's.
    Spoiler(usize, usize),
    Forward(usize, ForwardPart),
    /// The composer box's Attach files and its staged files' controls.
    BoxPart(crate::uploads::Part),
    /// The thread beside the conversation, and its parts.
    Thread,
    ThreadPart(TPart),
    /// A channel's Join, or your call's card and its buttons.
    Voice(crate::call::VPart),
    /// An invited space's rail tile, Join with invite link, or a
    /// private channel invitation in the sidebar.
    Invite(crate::invites::Spot),
    /// The open profile card and its parts.
    Profile,
    ProfilePart(crate::profile::PPart),
    /// A composer's `:`/`@` suggestions and their rows.
    Suggest,
    Suggestion(usize),
}

fn na() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as _).into()
}

fn with<R>(f: impl FnOnce(&mut App) -> Result<R>) -> Result<R> {
    crate::with_app(f).unwrap_or_else(|| Err(na()))
}

/// The editable field behind a node: the sign-in field or the composer.
fn field(a: &App, id: Id) -> &Composer {
    if let (Id::AttachmentEditor(EPart::Field), Some(e)) = (id, &a.attachment_editor) {
        return &e.field;
    }
    if let (Id::Pick(_), Some(p)) = (id, &a.picker) {
        return &p.search;
    }
    if let (Id::Gif(_), Some(p)) = (id, &a.gifs) {
        return &p.search;
    }
    if let (Id::ThreadPart(TPart::Field), Some(t)) = (id, &a.thread) {
        return &t.composer;
    }
    if let (Id::ProfilePart(CPart::Field), Some(c)) = (id, &a.profile) {
        return &c.field;
    }
    if let (Id::MemberSearch(_), Some(s)) = (id, &a.member_search) {
        return &s.field;
    }
    match (id, &a.signin, &a.dialog) {
        (Id::Dialog(p) | Id::ProfileEdit(p) | Id::ForwardDialog(p), _, Some(d)) => d.field_for(p),
        (Id::Sign(_), Some(s), _) => s.field(),
        _ => &a.composer,
    }
}

fn field_mut(a: &mut App, id: Id) -> &mut Composer {
    if let (Id::AttachmentEditor(EPart::Field), Some(e)) = (id, &mut a.attachment_editor) {
        return &mut e.field;
    }
    if let (Id::Dialog(p) | Id::ProfileEdit(p) | Id::ForwardDialog(p), Some(d)) =
        (id, &mut a.dialog)
    {
        return d.field_for_mut(p);
    }
    if let (Id::Pick(_), Some(p)) = (id, &mut a.picker) {
        return &mut p.search;
    }
    if let (Id::Gif(_), Some(p)) = (id, &mut a.gifs) {
        return &mut p.search;
    }
    if let (Id::ThreadPart(TPart::Field), Some(t)) = (id, &mut a.thread) {
        return &mut t.composer;
    }
    if let (Id::ProfilePart(CPart::Field), Some(c)) = (id, &mut a.profile) {
        return &mut c.field;
    }
    if let (Id::MemberSearch(_), Some(s)) = (id, &mut a.member_search) {
        return &mut s.field;
    }
    match (id, &mut a.signin) {
        (Id::Sign(_), Some(s)) => s.field_mut(),
        _ => &mut a.composer,
    }
}

fn field_changed(a: &mut App, id: Id, text: bool) {
    if matches!(id, Id::AttachmentEditor(_)) {
        a.attachment_editor_changed();
    } else if matches!(
        id,
        Id::Dialog(_) | Id::ProfileEdit(_) | Id::ForwardDialog(_)
    ) {
        a.dialog_changed();
    } else if matches!(id, Id::Pick(_)) {
        a.picker_changed(text);
    } else if matches!(id, Id::Gif(_)) {
        a.gifs_changed(text);
    } else if matches!(id, Id::Sign(_)) {
        a.signin_changed(text);
    } else if matches!(id, Id::ThreadPart(_)) {
        a.thread_composer_changed();
    } else if matches!(id, Id::ProfilePart(_)) {
        a.profile_changed();
    } else if matches!(id, Id::MemberSearch(_)) {
        a.member_search_changed(text);
    } else {
        a.composer_changed();
    }
}

/// The node of the focused text field, while one is focused.
pub fn focused(a: &App) -> Option<Id> {
    if let Some(s) = &a.settings {
        return s.focus.map(Id::Settings);
    }
    if let Some(v) = &a.viewer {
        return Some(Id::Viewer(v.focus));
    }
    if let Some(p) = &a.pins {
        return p.focus.map(Id::Pins);
    }
    if let Some(e) = &a.attachment_editor {
        return Some(Id::AttachmentEditor(e.focus));
    }
    if let Some(p) = a.picker.as_ref().filter(|_| a.dialog_emoji_open()) {
        return p.search.focused.then_some(Id::Pick(PPart::Search));
    }
    if let Some(p) = a.gifs.as_ref().filter(|_| a.inbox_gifs_open()) {
        return p.search.focused.then_some(Id::Gif(GPart::Search));
    }
    if let Some(d) = &a.dialog {
        if let Some(f) = &d.forwarding {
            return Some(Id::ForwardDialog(f.focus));
        }
        if let Some(e) = &d.profile_edit {
            return Some(Id::ProfileEdit(e.focus));
        }
        if let Some(v) = &d.reactors {
            return Some(Id::Dialog(v.focus));
        }
        if let Some(v) = &d.schedule {
            return Some(Id::Dialog(v.focus));
        }
        if let Some(v) = &d.roles {
            return Some(Id::Dialog(if d.field.focused {
                DPart::Field
            } else {
                v.focus
            }));
        }
        if let Some(k) = d.number_focus() {
            return Some(Id::Dialog(DPart::Number(k)));
        }
        if let Some(p) = d.button {
            return Some(Id::Dialog(p));
        }
        return d.field.focused.then_some(Id::Dialog(DPart::Field));
    }
    // An open menu takes the keys, so it has focus: the highlighted item,
    // or the menu before one is.
    if let Some(m) = &a.menu {
        return Some(m.hover.map_or(Id::Menu, Id::MenuItem));
    }
    if let Some(m) = &a.account_menu {
        return Some(m.hover.map_or(Id::AccountMenu, Id::AccountItem));
    }
    if let Some(m) = &a.dm_menu {
        return Some(m.hover.map_or(Id::DmMenu, Id::DmItem));
    }
    if let Some(p) = &a.picker {
        return p.search.focused.then_some(Id::Pick(PPart::Search));
    }
    if a.gifs.as_ref().is_some_and(|p| p.search.focused) {
        return Some(Id::Gif(GPart::Search));
    }
    if a.thread.as_ref().is_some_and(|t| t.composer.focused) {
        return Some(Id::ThreadPart(TPart::Field));
    }
    if let Some(c) = &a.profile {
        return c.key_focus.map(Id::ProfilePart);
    }
    if a.member_search.as_ref().is_some_and(|s| s.field.focused) {
        return Some(Id::MemberSearch(SPartM::Field));
    }
    if let Some(p) = a.panes.focus {
        return Some(Id::Resize(p));
    }
    if let Some(p) = a.narrow.focus.filter(|p| a.narrow_rect(*p).is_some()) {
        return Some(Id::Narrow(p));
    }
    if !a.composer.focused
        && let Some(c) = a.video_focus()
    {
        return Some(Id::Video(c));
    }
    if !a.composer.focused
        && let Some(p) = a.call_ui.focus
    {
        return Some(Id::Voice(p));
    }
    if !a.composer.focused
        && let Some(part) = a.focused_thread_part()
    {
        return Some(Id::ThreadPart(part));
    }
    if a.signin.is_none() && a.jump_kb && a.jump_rect().is_some() {
        return Some(Id::Jump);
    }
    if a.signin.is_none()
        && let Some(p) = a.unread_kb.filter(|_| a.unread_rect().is_some())
    {
        return Some(Id::Unread(p));
    }
    if a.signin.is_none()
        && let Some((i, action)) = a.kb_control()
    {
        return Some(Id::Control(i, action));
    }
    if let Some(s) = &a.signin {
        return s.field().focused.then_some(Id::Sign(Part::Field));
    }
    if let Some(k) = a.scheduled_list.focus.filter(|_| a.note_bar) {
        return Some(if k == crate::schedule::BAR {
            Id::Waiting
        } else {
            Id::Scheduled(k)
        });
    }
    if a.composer.focused {
        return Some(Id::Composer);
    }
    // The channel or DM picked by pointer keeps focus, as web's link does;
    // otherwise the keys scroll the history (after a click in it).
    let side = a.side_focus.map(|s| match s {
        crate::Side::Channel(i) => Id::Channel(i),
        crate::Side::Direct(k) => Id::Direct(k),
        crate::Side::Inbox(k) => Id::Inbox(k),
        crate::Side::Space(i) => Id::Space(i),
    });
    side.filter(|&id| exists(a, id))
        .or_else(|| (a.c.has_conversation() && exists(a, Id::History)).then_some(Id::History))
}

fn children(a: &App, id: Id) -> Vec<Id> {
    if !surface_shown(a, id) {
        return Vec::new();
    }
    if let Some(v) = &a.viewer {
        return match id {
            Id::Root => vec![Id::Viewer(MPart::Panel)],
            Id::Viewer(MPart::Panel) => v
                .parts()
                .filter(|p| *p != MPart::Panel)
                .map(Id::Viewer)
                .collect(),
            _ => Vec::new(),
        };
    }
    if let Some(p) = &a.pins {
        let parts = p.parts();
        return match id {
            Id::Root => parts
                .iter()
                .filter(|q| !matches!(q, PinPart::Go(_)))
                .map(|q| Id::Pins(*q))
                .collect(),
            Id::Pins(PinPart::Card(k)) if parts.contains(&PinPart::Go(k)) => {
                vec![Id::Pins(PinPart::Go(k))]
            }
            _ => Vec::new(),
        };
    }
    if let (Id::Root, Some(e)) = (id, &a.attachment_editor) {
        return e.parts().map(Id::AttachmentEditor).collect();
    }
    // Settings (the Caper Clicker) can open over the sign-in form.
    if let (Id::Root, Some(s)) = (id, &a.settings) {
        return s.parts().into_iter().map(Id::Settings).collect();
    }
    if let (Id::Root, Some(s)) = (id, &a.signin) {
        return s.parts().map(Id::Sign).collect();
    }
    if let (Id::Root, Some(d)) = (id, &a.dialog) {
        if d.forwarding.is_some() {
            let mut ids: Vec<_> = d.parts().map(Id::ForwardDialog).collect();
            ids.dedup();
            return ids;
        }
        if d.kind == Kind::Profile {
            return d.parts().map(Id::ProfileEdit).collect();
        }
        // A dialog's emoji or GIF picker reads before it.
        let picker = a.dialog_emoji_open().then_some(Id::Picker);
        let gifs = a.inbox_gifs_open().then_some(Id::Gifs);
        return picker
            .into_iter()
            .chain(gifs)
            .chain(d.parts().map(Id::Dialog))
            .collect();
    }
    match id {
        Id::Root => {
            // First, so a point on the card finds it before what it covers.
            let mut out: Vec<Id> = a
                .suggest
                .as_ref()
                .map(|_| Id::Suggest)
                .into_iter()
                .chain(a.menu.as_ref().map(|_| Id::Menu))
                .chain(a.profile.as_ref().map(|_| Id::Profile))
                .collect();
            if a.profile_emoji_open() { out.insert(0, Id::Picker); }
            // An incoming call's card floats over the rest.
            if a.ring_rect().is_some() {
                out.insert(0, Id::Ring(crate::ring::Part::Accept));
                out.insert(0, Id::Ring(crate::ring::Part::Decline));
            }
            out.extend(a.narrow_parts().into_iter().map(Id::Narrow));
            if a.members_w() > 0.0 && !a.members_tiled() { out.push(Id::Members); }
            out.extend(crate::panes::Pane::ALL.into_iter().filter(|&p| a.pane_rect(p).is_some()).map(Id::Resize));
            out.extend([Id::Rail, Id::Channels]);
            if !a.direct_rows().is_empty() {
                out.push(Id::Directs);
            }
            out.push(Id::History);
            out.extend(a.thread.as_ref().map(|_| Id::Thread));
            if a.note.is_some() {
                out.push(Id::Waiting);
                if a.note_bar {
                    out.extend(a.scheduled_list.parts().map(Id::Scheduled));
                }
            }
            if a.typing_label().is_some() {
                out.push(Id::Typing);
            }
            if a.reply.is_some() || a.edit_bar.is_some() {
                out.extend([Id::Reply, Id::ReplyCancel]);
            }
            if a.c.has_conversation() {
                out.extend(a.box_parts().into_iter().map(Id::BoxPart));
            }
            if a.dm_bar().is_some() {
                out.extend(a.bar_parts().into_iter().map(|(p, _)| Id::Bar(p)));
            } else if a.rec().is_some() {
                out.extend(a.rec_parts().into_iter().map(|(p, _)| Id::Rec(p)));
            } else if a.c.has_conversation() {
                out.push(Id::Composer);
            }
            if a.call_button_rect().is_some() {
                out.push(Id::CallButton);
            }
            if a.group_button_rect().is_some() {
                out.push(Id::GroupButton);
            }
            if a.search_button_rect().is_some() {
                out.push(Id::SearchButton);
            }
            if a.pins_button_rect().is_some() {
                out.push(Id::PinsButton);
            }
            if a.members_toggle_rect().is_some() {
                out.push(Id::MembersToggle);
            }
            if a.members_w() > 0.0 && a.members_tiled() {
                out.push(Id::Members);
            }
            out.extend(a.voice_parts().into_iter().map(Id::Voice));
            if a.update_dock_rect().is_some() {
                out.push(Id::UpdateDock);
            }
            if a.foot_shown() {
                out.push(Id::Me);
                out.extend(a.visible_foot_buttons().iter().copied().map(Id::Audio));
                out.push(Id::Gear);
            }
            out.extend(a.account_menu.as_ref().map(|_| Id::AccountMenu));
            out.extend(a.dm_menu.as_ref().map(|_| Id::DmMenu));
            if !a.profile_emoji_open() { out.extend(a.picker.as_ref().map(|_| Id::Picker)); }
            out.extend(a.gifs.as_ref().map(|_| Id::Gifs));
            out.retain(|id| surface_shown(a, *id));
            out
        }
        Id::Gifs => a
            .gifs
            .as_ref()
            .map_or_else(Vec::new, |p| p.parts().into_iter().map(Id::Gif).collect()),
        Id::AccountMenu => a.account_items().into_iter()
            .map(Id::AccountItem)
            .collect(),
        Id::DmMenu => (0..a.dm_menu_items().1.len()).map(Id::DmItem).collect(),
        Id::Profile => a
            .profile_parts()
            .into_iter()
            .map(|(p, _)| Id::ProfilePart(p))
            .collect(),
        Id::Suggest => (0..a.suggest.as_ref().map_or(0, |s| s.choices.len()))
            .map(Id::Suggestion)
            .collect(),
        Id::Menu => a.menu.as_ref().map_or_else(Vec::new, |m| {
            std::iter::once(Id::MenuClose)
                .chain((0..m.items.len()).map(Id::MenuItem))
                .collect()
        }),
        Id::Picker => a
            .picker
            .as_ref()
            .map_or_else(Vec::new, |p| p.parts().into_iter().map(Id::Pick).collect()),
        Id::Rail => (0..a.c.spaces.len())
            .map(Id::Space)
            .chain(
                a.invite_spots()
                    .into_iter()
                    .filter(|s| !s.in_sidebar())
                    .map(Id::Invite),
            )
            .chain((0..a.inbox_rows().len()).map(Id::Inbox))
            .collect(),
        Id::Channels => a
            .space_scope()
            .map(|_| Id::SpaceOptions)
            .into_iter()
            .chain((0..a.c.channels.len()).filter(|&i| a.channel_shown(i)).flat_map(|i| {
                std::iter::once(Id::Channel(i))
                    .chain(
                        a.join_action(i)
                            .map(|_| Id::Voice(crate::call::VPart::Join(i))),
                    )
                    .chain(a.channel_scope(i).map(|_| Id::ChannelOptions(i)))
            }))
            .chain(
                a.invite_spots()
                    .into_iter()
                    .filter(|s| s.in_sidebar())
                    .map(Id::Invite),
            )
            .collect(),
        Id::Directs => std::iter::once(Id::NewDirect)
            .chain(a.direct_rows().iter().enumerate().flat_map(|(k, r)| {
                std::iter::once(Id::Direct(k)).chain(r.menu().then_some(Id::DirectOptions(k)))
            }))
            .collect(),
        Id::History => a
            .unread_rect()
            .into_iter()
            .flat_map(|_| {
                use crate::unread_banner::Part;
                [Id::UnreadLabel, Id::Unread(Part::Jump), Id::Unread(Part::Read)]
            })
            .chain(
                a.head_rect()
                    .filter(|(_, y, _, h)| *y + *h > a.history_y())
                    .map(|_| Id::Older),
            )
            .chain(a.visible_rows().map(Id::Row).filter(|&id| exists(a, id)))
            .chain(a.foot_rect().map(|_| Id::Newer))
            .chain(a.jump_rect().into_iter().flat_map(|_| [Id::JumpLabel, Id::Jump]))
            .chain(a.empty_message_rect().map(|_| Id::EmptyMessage))
            .collect(),
        Id::Members => [SPartM::Open, SPartM::Field, SPartM::Close]
            .into_iter()
            .filter(|p| a.member_search_rect(*p).is_some())
            .map(Id::MemberSearch)
            .chain(a.shown_members().into_iter().map(Id::Member))
            .chain(a.member_more_rect().map(|_| Id::MemberMore))
            .collect(),
        // The error's text reads before its Retry reaction and Dismiss.
        Id::Row(i) => a
            .row_controls(i)
            .into_iter()
            .flat_map(|(action, _)| {
                let error = (action == Action::Retry).then_some(Id::ReactionError(i));
                error.into_iter().chain([Id::Control(i, action)])
            })
            .chain(a.tools(i).into_iter().map(|t| Id::Tool(i, t.tool)))
            .chain(a.quote_link_rect(i).map(|_| Id::Original(i)))
            .chain(
                a.rows
                    .hidden_spoilers(i)
                    .into_iter()
                    .map(move |k| Id::Spoiler(i, k)),
            )
            .chain(a.edited_rect(i).map(|_| Id::Edited(i)))
            .chain((0..a.joiner_count(i)).map(move |k| Id::Joiner(i, k)))
            .chain(a.file_ids(i).into_iter().map(move |k| Id::File(i, k)))
            .chain(a.video_controls(false,i).into_iter().map(Id::Video))
            .chain((0..a.embed_parts(i).len()).map(move |k| Id::Embed(i, k)))
            .chain({
                let mut parts: Vec<_> = a.forward_parts(false, i).into_iter().map(|(p, _, _)| Id::Forward(i, p)).collect();
                parts.dedup();
                parts
            })
            .collect(),
        Id::Thread => a
            .thread_parts()
            .into_iter()
            .filter(|p| !matches!(p, TPart::Chip(..) | TPart::Add(_) | TPart::Spoiler(..) | TPart::Forward(..) | TPart::Tool(..)))
            .map(Id::ThreadPart)
            .collect(),
        Id::ThreadPart(TPart::Row(i)) => a
            .thread_parts()
            .into_iter()
            .filter(|p| {
                matches!(p, TPart::Chip(r, _) | TPart::Add(r) | TPart::Spoiler(r, _) | TPart::Forward(r, _) | TPart::Tool(r, _) if *r == i)
            })
            .map(Id::ThreadPart)
            .chain(a.video_controls(true,i).into_iter().map(Id::Video))
            .collect(),
        _ => Vec::new(),
    }
}

fn parent(id: Id) -> Option<Id> {
    Some(match id {
        Id::Root => return None,
        Id::Video(c) => {
            if c.thread {
                Id::ThreadPart(TPart::Row(c.row))
            } else {
                Id::Row(c.row)
            }
        }
        Id::Viewer(MPart::Panel) => Id::Root,
        Id::Viewer(_) => Id::Viewer(MPart::Panel),
        Id::Pins(PinPart::Go(k)) => Id::Pins(PinPart::Card(k)),
        Id::Space(_) | Id::Inbox(_) => Id::Rail,
        Id::Invite(s) if s.in_sidebar() => Id::Channels,
        Id::Invite(_) => Id::Rail,
        Id::Channel(_)
        | Id::ChannelOptions(_)
        | Id::SpaceOptions
        | Id::Voice(crate::call::VPart::Join(_)) => Id::Channels,
        Id::Direct(_) | Id::NewDirect | Id::DirectOptions(_) => Id::Directs,
        Id::AccountItem(_) => Id::AccountMenu,
        Id::DmItem(_) => Id::DmMenu,
        Id::Row(_) => Id::History,
        Id::Control(i, _) | Id::Tool(i, _) | Id::ReactionError(i) => Id::Row(i),
        Id::Older
        | Id::Newer
        | Id::JumpLabel
        | Id::Jump
        | Id::UnreadLabel
        | Id::Unread(_)
        | Id::EmptyMessage => Id::History,
        Id::Original(i)
        | Id::Edited(i)
        | Id::Joiner(i, _)
        | Id::File(i, _)
        | Id::Embed(i, _)
        | Id::Spoiler(i, _)
        | Id::Forward(i, _) => Id::Row(i),
        Id::MenuItem(_) | Id::MenuClose => Id::Menu,
        Id::ProfilePart(_) => Id::Profile,
        Id::Suggestion(_) => Id::Suggest,
        Id::Pick(_) => Id::Picker,
        Id::Gif(_) => Id::Gifs,
        Id::Member(_) | Id::MemberSearch(_) | Id::MemberMore => Id::Members,
        Id::ThreadPart(
            TPart::Chip(i, _)
            | TPart::Add(i)
            | TPart::Spoiler(i, _)
            | TPart::Forward(i, _)
            | TPart::Tool(i, _),
        ) => Id::ThreadPart(TPart::Row(i)),
        Id::ThreadPart(_) => Id::Thread,
        _ => Id::Root,
    })
}

/// Hidden shell layers are absent, including stale providers kept by clients.
fn surface_shown(a: &App, id: Id) -> bool {
    match id {
        Id::Rail
        | Id::Channels
        | Id::Directs
        | Id::Inbox(_)
        | Id::Gear
        | Id::Me
        | Id::Audio(_)
        | Id::UpdateDock
        | Id::Voice(crate::call::VPart::Join(_)) => a.navigation_shown(),
        Id::Voice(_) => a.navigation_shown() || a.inline_voice_error(),
        Id::History
        | Id::Composer
        | Id::BoxPart(_)
        | Id::Reply
        | Id::ReplyCancel
        | Id::Waiting
        | Id::Scheduled(_)
        | Id::Typing
        | Id::Bar(_)
        | Id::Rec(_)
        | Id::MembersToggle
        | Id::GroupButton
        | Id::CallButton
        | Id::SearchButton
        | Id::PinsButton => {
            a.chat_shown() && !a.narrow.menu && !(a.is_narrow() && a.members_w() > 0.0)
        }
        Id::Members => a.members_w() > 0.0,
        Id::Thread => a.thread_shown(),
        Id::Narrow(p) => a.narrow_rect(p).is_some(),
        _ => parent(id).is_none_or(|p| p == Id::Root || surface_shown(a, p)),
    }
}

fn exists(a: &App, id: Id) -> bool {
    if !surface_shown(a, id) {
        return false;
    }
    if let Some(v) = &a.viewer {
        return match id {
            Id::Root => true,
            Id::Viewer(p) => v.part_rect(p).is_some(),
            _ => false,
        };
    }
    if let Some(p) = &a.pins {
        return match id {
            Id::Root => true,
            Id::Pins(q) => p.parts().contains(&q),
            _ => false,
        };
    }
    if a.attachment_editor.is_some() && !matches!(id, Id::Root | Id::AttachmentEditor(_)) {
        return false;
    }
    // Settings replaces the tree while shown.
    if a.settings.is_some() && !matches!(id, Id::Root | Id::Settings(_)) {
        return false;
    }
    match id {
        Id::Row(i) => a.visible_rows().contains(&i),
        Id::Control(i, action) => {
            a.visible_rows().contains(&i) && a.row_controls(i).iter().any(|(c, _)| *c == action)
        }
        Id::ReactionError(i) => a.visible_rows().contains(&i) && a.row_error(i).is_some(),
        Id::Channel(i) => i < a.c.channels.len() && a.channel_shown(i),
        Id::ChannelOptions(i) => a.channel_scope(i).is_some(),
        Id::SpaceOptions => a.space_scope().is_some(),
        Id::Composer => a.c.has_conversation() && a.signin.is_none() && a.dialog.is_none(),
        Id::Members => a.members_w() > 0.0 && a.signin.is_none() && a.dialog.is_none(),
        Id::Voice(crate::call::VPart::Join(i)) => a.join_action(i).is_some(),
        Id::Voice(p) => a.voice_parts().contains(&p),
        Id::Directs | Id::NewDirect => !a.direct_rows().is_empty(),
        Id::Bar(p) => a.bar_parts().iter().any(|(q, _)| *q == p),
        Id::Rec(p) => a.rec_parts().iter().any(|(q, _)| *q == p),
        Id::Waiting => a.note.is_some(),
        Id::Scheduled(k) => a.note_bar && a.scheduled_list.has(k),
        Id::Typing => a.typing_label().is_some(),
        Id::Settings(p) => a.settings.as_ref().is_some_and(|s| s.parts().contains(&p)),
        Id::Gear | Id::Me => a.foot_shown(),
        Id::Audio(b) => a.visible_foot_buttons().contains(&b),
        Id::Inbox(k) => k < a.inbox_rows().len(),
        Id::MembersToggle => a.members_toggle_rect().is_some() && a.dialog.is_none(),
        Id::SearchButton => a.search_button_rect().is_some() && a.dialog.is_none(),
        Id::PinsButton => a.pins_button_rect().is_some() && a.dialog.is_none(),
        Id::GroupButton => a.group_button_rect().is_some() && a.dialog.is_none(),
        Id::CallButton => a.call_button_rect().is_some() && a.dialog.is_none(),
        Id::Ring(p) => a.ring_part_rect(p).is_some() && a.dialog.is_none(),
        Id::Pins(_) => false,
        Id::UpdateDock => a.update_dock_rect().is_some(),
        Id::AccountMenu => a.account_menu.is_some(),
        Id::DirectOptions(k) => a
            .direct_rows()
            .get(k)
            .is_some_and(crate::directs::Row::menu),
        Id::DmMenu => a.dm_menu.is_some(),
        Id::DmItem(k) => a.dm_menu.is_some() && k < a.dm_menu_items().1.len(),
        Id::AccountItem(k) => a.account_menu.is_some() && a.account_items().contains(&k),
        Id::Direct(k) => k < a.direct_rows().len(),
        Id::Member(i) => a.shown_members().contains(&i),
        Id::MemberMore => a.member_more_rect().is_some(),
        Id::MemberSearch(p) => a.member_search_rect(p).is_some(),
        Id::Resize(p) => a.pane_rect(p).is_some(),
        Id::Narrow(p) => a.narrow_rect(p).is_some(),
        Id::Space(i) => i < a.c.spaces.len(),
        Id::Invite(s) => a.invite_spots().contains(&s),
        Id::Sign(p) => a.signin.as_ref().is_some_and(|s| s.part_rect(p).is_some()),
        Id::Dialog(p) => a.dialog.as_ref().is_some_and(|d| d.part_rect(p).is_some()),
        Id::ForwardDialog(p) => a
            .dialog
            .as_ref()
            .is_some_and(|d| d.forwarding.is_some() && d.part_rect(p).is_some()),
        Id::ProfileEdit(p) => a
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == Kind::Profile && d.part_rect(p).is_some()),
        Id::AttachmentEditor(p) => a
            .attachment_editor
            .as_ref()
            .is_some_and(|e| e.part_rect(p).is_some()),
        Id::Menu => a.menu.is_some() && a.dialog.is_none(),
        Id::Profile => a.profile.is_some() && a.dialog.is_none(),
        Id::Suggest => a.suggest.is_some(),
        Id::Suggestion(k) => a.suggest.as_ref().is_some_and(|s| k < s.choices.len()),
        Id::ProfilePart(p) => a.dialog.is_none() && a.profile_parts().iter().any(|(q, _)| *q == p),
        Id::MenuItem(k) => a.dialog.is_none() && a.menu.as_ref().is_some_and(|m| k < m.items.len()),
        Id::MenuClose => a.menu.is_some() && a.dialog.is_none(),
        Id::Tool(i, t) => {
            a.dialog.is_none()
                && a.visible_rows().contains(&i)
                && a.tools(i).iter().any(|s| s.tool == t)
        }
        Id::Picker => a.picker.is_some() && (a.dialog.is_none() || a.dialog_emoji_open()),
        Id::Gifs => a.gifs.is_some() && (a.dialog.is_none() || a.inbox_gifs_open()),
        Id::Gif(part) => {
            (a.dialog.is_none() || a.inbox_gifs_open())
                && a.gifs.as_ref().is_some_and(|p| p.parts().contains(&part))
        }
        Id::Pick(part) => {
            (a.dialog.is_none() || a.dialog_emoji_open())
                && a.picker.as_ref().is_some_and(|p| p.parts().contains(&part))
        }
        Id::Reply | Id::ReplyCancel => {
            (a.reply.is_some() || a.edit_bar.is_some()) && a.dialog.is_none()
        }
        Id::Older => a.dialog.is_none() && a.head_rect().is_some(),
        Id::Newer => a.dialog.is_none() && a.foot_rect().is_some(),
        Id::JumpLabel | Id::Jump => a.dialog.is_none() && a.jump_rect().is_some(),
        Id::UnreadLabel | Id::Unread(_) => a.dialog.is_none() && a.unread_rect().is_some(),
        Id::EmptyMessage => a.dialog.is_none() && a.empty_message_rect().is_some(),
        Id::Original(i) => a.dialog.is_none() && a.quote_link_rect(i).is_some(),
        Id::Forward(i, p) => {
            a.dialog.is_none() && a.forward_parts(false, i).iter().any(|(q, _, _)| *q == p)
        }
        Id::Edited(i) => a.dialog.is_none() && a.edited_rect(i).is_some(),
        Id::Joiner(i, k) => a.dialog.is_none() && a.joiner_rect(i, k).is_some(),
        Id::File(i, k) => a.dialog.is_none() && a.file_rect(i, k).is_some(),
        Id::Video(c) => a.dialog.is_none() && a.video_rect(c).is_some(),
        Id::BoxPart(p) => {
            a.c.has_conversation()
                && a.dialog.is_none()
                && a.signin.is_none()
                && a.box_parts().contains(&p)
        }
        Id::Embed(i, k) => a.dialog.is_none() && a.embed_rect(i, k).is_some(),
        Id::Spoiler(i, k) => {
            a.dialog.is_none()
                && a.visible_rows().contains(&i)
                && a.rows.hidden_spoilers(i).contains(&k)
        }
        Id::Thread => a.thread.is_some() && a.dialog.is_none() && a.signin.is_none(),
        Id::ThreadPart(p) => {
            a.dialog.is_none() && a.signin.is_none() && a.thread_parts().contains(&p)
        }
        _ => (a.signin.is_none() && a.dialog.is_none()) || id == Id::Root,
    }
}

fn name(a: &App, id: Id) -> String {
    let c = &a.c;
    match id {
        Id::Resize(p) => p.name().into(),
        Id::Narrow(p) => a.narrow_name(p),
        Id::Viewer(p) => a.viewer.as_ref().map_or_else(String::new, |v| v.label(p)),
        Id::AttachmentEditor(p) => a
            .attachment_editor
            .as_ref()
            .map_or_else(String::new, |e| e.label(p)),
        Id::Root => "Caper".into(),
        Id::Rail => "Spaces".into(),
        Id::Space(i) => {
            let (unread, mentions) = a.badges().0.get(i).copied().unwrap_or_default();
            let mut n = c.spaces[i].name.clone();
            if c.spaces[i].official {
                n.push_str(", official");
            }
            if unread {
                n.push_str(", unread messages");
            }
            if mentions > 0 {
                let unit = if mentions == 1 { "mention" } else { "mentions" };
                n.push_str(&format!(", {mentions} {unit}"));
            }
            if let Some(label) = a.space_muted(i) {
                n.push_str(&format!(", {label}"));
            }
            if let Some(connected) = a.space_voice(i) {
                n.push_str(if connected {
                    ", Connected to voice in this space"
                } else {
                    ", Voice active in this space"
                });
            }
            n
        }
        Id::Channels => c
            .spaces
            .get(c.space)
            .map_or_else(|| "Channels".into(), |s| format!("Channels in {}", s.name)),
        Id::Channel(i) => format!(
            "{}{}{}{}",
            c.channels[i].name,
            if c.channels[i].private {
                ", private"
            } else {
                ""
            },
            if a.badges().1.get(i).copied().unwrap_or(false) {
                ", unread activity"
            } else {
                ""
            },
            a.channel_voice(i)
                .map_or_else(String::new, |(n, names)| format!(", {n} in voice: {names}"))
        ),
        Id::Directs => "Direct messages".into(),
        Id::NewDirect => "New direct message".into(),
        Id::Invite(s) => a.invite_name(s),
        Id::Bar(p) => a.dm_bar().map_or_else(String::new, |b| b.label(p)),
        Id::Rec(p) => a.rec_label(p),
        Id::Waiting => a.note.as_ref().map_or_else(String::new, |(t, _)| t.clone()),
        Id::Scheduled(k) => a.scheduled_list.name(k),
        Id::Typing => a.typing_label().unwrap_or_default(),
        Id::Settings(p) => a.settings.as_ref().map_or_else(String::new, |s| s.name(p)),
        Id::Gear => "User Settings".into(),
        Id::Me => {
            let account = a.live.as_ref().map_or("", |l| l.account_name.as_str());
            match a.live.as_ref().map(crate::live::Live::status) {
                Some(Status::DoNotDisturb) => format!("{account}, {}", a.pause_heading()),
                Some(status @ (Status::Idle | Status::Invisible)) => {
                    format!("{account}, {}", status.label())
                }
                _ => format!("{account}, profile and status"),
            }
        }
        Id::Audio(b) => a.foot_button_name(b),
        Id::AccountMenu => a.account_menu_name(),
        Id::SearchButton => "Search".into(),
        Id::PinsButton => "Pins".into(),
        Id::GroupButton => "Group settings".into(),
        Id::CallButton => a.call_button_name(),
        Id::Ring(p) => a.ring_name(p),
        Id::Pins(PinPart::Card(k)) => a.pins.as_ref().map_or_else(String::new, |p| {
            row_name(&p.c, k, p.rows.row(k).map(crate::list::Row::spoken))
        }),
        Id::Pins(q) => a.pins.as_ref().map_or_else(String::new, |p| p.name(q)),
        Id::MembersToggle => if a.members_hidden {
            "Show member list"
        } else {
            "Hide member list"
        }
        .into(),
        Id::UpdateDock => "Update available".into(),
        Id::DirectOptions(k) => a.direct_rows().get(k).map_or_else(String::new, |r| {
            format!("Conversation options for {}", r.name)
        }),
        Id::DmMenu => match a.dm_menu.as_ref().map(|m| &m.scope) {
            Some(caper_client::notifications::Scope::Space(_)) => "Space options",
            Some(caper_client::notifications::Scope::Channel { .. }) => "Channel options",
            _ => "Conversation options",
        }
        .into(),
        Id::Voice(p) => a.voice_name(p),
        // egui's names for these buttons.
        // The official Caper space's check reads with its name.
        Id::SpaceOptions => a.c.spaces.get(a.c.space).map_or_else(
            || " actions".into(),
            |s| {
                let official = if s.official { ", official" } else { "" };
                format!("{}{official} actions", s.name)
            },
        ),
        Id::ChannelOptions(i) => format!(
            "Channel options for {}",
            a.c.channels.get(i).map_or("", |c| c.name.as_str())
        ),
        Id::DmItem(k) => a
            .dm_menu_items()
            .1
            .get(k)
            .map_or_else(String::new, crate::directs::MenuItem::label),
        Id::AccountItem(k) if a.account_item_default(k) => {
            format!("{}, Default", a.account_item_label(k))
        }
        Id::AccountItem(k) => a.account_item_label(k),
        Id::Direct(k) => a
            .direct_rows()
            .get(k)
            .map_or_else(String::new, crate::directs::Row::label),
        Id::Inbox(k) => a
            .inbox_rows()
            .get(k)
            .map_or_else(String::new, crate::directs::Row::label),
        Id::History if !c.has_conversation() => {
            let (title, note) = c.empty_text();
            format!("{}. {note}", title.unwrap_or_default())
        }
        Id::History => format!("Messages in {}", c.place()),
        Id::Row(i) => row_name(c, i, a.rows.row(i).map(crate::list::Row::spoken)),
        // Each chip as the egui client labels it.
        Id::Control(i, Action::Chip(k)) => chip_name(c, i, k),
        Id::Thread => a.thread_name(),
        Id::ThreadPart(TPart::Row(i)) => a.thread.as_ref().map_or_else(String::new, |t| {
            row_name(&t.c, i, t.rows.row(i).map(crate::list::Row::spoken))
        }),
        Id::ThreadPart(TPart::Chip(i, k)) => a
            .thread
            .as_ref()
            .map_or_else(String::new, |t| chip_name(&t.c, i, k)),
        Id::ThreadPart(p) => a.thread_part_name(p),
        Id::Control(_, Action::Add) => "Add reaction".into(),
        Id::Control(_, Action::Retry) => crate::list::RETRY_REACTION.into(),
        Id::ReactionError(i) => a.row_error(i).map(|(e, _)| e).unwrap_or_default(),
        Id::Control(_, Action::Dismiss) => "Dismiss".into(),
        // A search names what it found, including that nothing matched.
        // A large space names everyone in it, and what its search found.
        Id::Members if a.paging.is_some() => {
            let shown = a.shown_members();
            match a.members_note(&shown) {
                Some(note) => format!("Members, {}, {note}", a.member_count()),
                None if a.member_search.is_some() => {
                    format!("Members, {}, {} match", a.member_count(), shown.len())
                }
                None => format!("Members, {}", a.member_count()),
            }
        }
        Id::Members => match a.shown_members().len() {
            n if n == c.listed_members => format!("Members, {}", c.members.len()),
            0 => format!("Members, {}", crate::member_search::NO_MATCH),
            n => format!("Members, {n} of {} match", c.listed_members),
        },
        Id::MemberSearch(p) => App::member_search_name(p).into(),
        // Past the members a large space watches: no status to read.
        Id::Member(i) if a.unwatched_member(i) => format!(
            "{}, {}",
            c.members[i].name,
            caper_client::member_pages::MORE_MEMBERS
        ),
        Id::Member(i) => format!(
            "{}, {}",
            c.members[i].name,
            if c.presence {
                c.members[i].presence.label()
            } else {
                "status unavailable"
            }
        ),
        Id::MemberMore => if a.paging.as_ref().is_some_and(|p| p.more == Some(true)) {
            caper_client::member_pages::LOADING
        } else {
            caper_client::member_pages::SHOW_MORE
        }
        .into(),
        Id::Composer => format!("Message {}", c.place()),
        Id::Menu => a
            .menu
            .as_ref()
            .map_or("Message actions", |m| m.title)
            .into(),
        Id::Profile => {
            a.profile_view()
                .map_or_else(String::new, |v| match (v.profile.me, v.username()) {
                    (true, _) => format!("Your profile, {}", v.profile.title()),
                    (false, Some(u)) if v.profile.display_name.is_some() => {
                        format!("Profile of {} @{u}", v.profile.title())
                    }
                    _ => format!("Profile of {}", v.profile.title()),
                })
        }
        Id::ProfilePart(p) => a.profile_part_name(p),
        Id::Suggest => "Suggestions".into(),
        Id::Suggestion(k) => a
            .suggest
            .as_ref()
            .and_then(|s| s.choices.get(k))
            .map_or_else(String::new, |c| match c.lines() {
                (title, Some(detail)) => format!("{title}, {detail}"),
                (title, None) => title,
            }),
        Id::MenuClose => "Close message actions".into(),
        Id::Tool(_, t) => t.label(),
        Id::Picker => a
            .picker
            .as_ref()
            .map_or("Add a reaction", |p| p.title())
            .into(),
        Id::Gifs => "GIFs and stickers".into(),
        Id::Gif(part) => a.gifs.as_ref().map_or_else(String::new, |p| p.name(part)),
        Id::Pick(part) => a.picker.as_ref().map_or_else(String::new, |p| p.name(part)),
        Id::Reply => {
            if a.edit_bar.is_some() {
                "Editing message".into()
            } else {
                a.reply.as_ref().map_or_else(String::new, |r| {
                    format!("Replying to {}: {}", r.target.author.name, r.target.text)
                })
            }
        }
        Id::ReplyCancel => if a.edit_bar.is_some() {
            "Cancel editing"
        } else {
            "Cancel reply"
        }
        .into(),
        Id::Newer => a.foot_head().label.into(),
        Id::JumpLabel => a.jump.text(),
        Id::Jump => a.jump.name(),
        Id::UnreadLabel => a.unread_banner().map(|b| b.text()).unwrap_or_default(),
        Id::Unread(crate::unread_banner::Part::Jump) => a
            .unread_banner()
            .map(|b| b.button().to_owned())
            .unwrap_or_default(),
        Id::Unread(crate::unread_banner::Part::Read) => {
            caper_client::unread_banner::MARK_READ.into()
        }
        Id::EmptyMessage => a.empty_message_name(),
        Id::Original(_) => "View original".into(),
        Id::Forward(i, p) => a
            .forward_parts(false, i)
            .into_iter()
            .find(|(q, _, _)| *q == p)
            .map_or_else(String::new, |(_, _, name)| name),
        Id::Edited(_) => "Message history".into(),
        Id::Joiner(i, k) => a.joiner_name(i, k),
        Id::File(i, k) => a.file_label(i, k),
        Id::Video(c) => a.video_name(c),
        Id::BoxPart(p) => a.box_part_label(p),
        Id::Embed(i, k) => a.embed_label(i, k),
        Id::Spoiler(..) => "Spoiler, reveal".into(),
        Id::Older => match a.live.as_ref().map(crate::live::Live::older) {
            Some(crate::live::Older::Failed) => "Couldn\u{2019}t load older messages. Retry".into(),
            Some(state) => crate::list::head_label(state).0.into(),
            None => String::new(),
        },
        Id::MenuItem(k) => a
            .menu
            .as_ref()
            .and_then(|m| m.items.get(k))
            .map_or_else(String::new, |item| item.label().into()),
        Id::ProfileEdit(p) => a
            .dialog
            .as_ref()
            .map_or_else(String::new, |d| d.profile_name(p)),
        Id::ForwardDialog(p) => a
            .dialog
            .as_ref()
            .map_or_else(String::new, |d| d.forward_name(p)),
        Id::Dialog(p) => {
            let Some(d) = &a.dialog else {
                return String::new();
            };
            if d.kind == Kind::Reactions {
                return d.reactor_name(p);
            }
            if d.schedule.is_some() {
                return d.schedule_name(p);
            }
            if d.roles.is_some() || matches!(p, DPart::Roles(_)) {
                return d.roles_name(p);
            }
            if d.kind == Kind::TypingStatus
                && let Some(name) = d.typing_part_name(p)
            {
                return name;
            }
            if d.kind == Kind::InboxReply
                && let Some(name) = d.inbox_part_name(p)
            {
                return name;
            }
            match p {
                DPart::Title => d.title(),
                DPart::Note => d.note(),
                DPart::Field | DPart::Label if d.kind == Kind::Category => "Category name".into(),
                DPart::Emoji | DPart::EmojiRemove => d.category_part_name(p),
                DPart::Heading(_) | DPart::Line(_) | DPart::DeleteOpen
                    if d.kind == Kind::Category =>
                {
                    d.category_part_name(p)
                }
                DPart::CategoryLabel => "Category".into(),
                DPart::CategoryChoice(k) => d.category_choice_name(k),
                DPart::EmojiForm(k) => d.emoji_form_name(k),
                DPart::SpaceEmoji(k) => d.space_emoji_name(k),
                DPart::SpaceIcon(k) => d.space_icon_text(k),
                DPart::Field if d.kind == Kind::AddEmoji => "Emoji name".into(),
                DPart::Field | DPart::Label if d.kind == Kind::StartDirect => "To".into(),
                DPart::Field if d.is_search() => {
                    "Search messages, photos, videos, and files".into()
                }
                DPart::Field if d.shortcut_help() => "Search shortcuts".into(),
                DPart::Field if d.switcher() => "Find a conversation".into(),
                DPart::Field if d.kind == Kind::Browse => "Search channels".into(),
                DPart::Field if d.kind == Kind::JoinInvite => "Invite link".into(),
                DPart::Field if d.kind == Kind::InvitePeople => "Exact username".into(),
                DPart::Line(k) if d.kind == Kind::Update => d.update_line(k),
                DPart::Line(k) if d.kind == Kind::Official => d.official_line(k),
                DPart::Preview if d.kind == Kind::Official => d.official_heading_label(),
                DPart::Release => d.update_version(),
                DPart::Changes => caper_client::updates::CHANGES_LABEL.into(),
                DPart::Heading(k) => d.invite_heading(k),
                DPart::Line(_) if d.kind == Kind::StartDirect => {
                    caper_client::model::EXISTING_GROUP_NOTE.into()
                }
                DPart::Line(k) => d.invite_line(k),
                DPart::Link => d.invite_link_name(),
                DPart::Copy => d.copy_label().into(),
                DPart::More => "More invite options".into(),
                DPart::LinkAction(k) if d.kind == Kind::StartDirect => d.start_action_label(k),
                DPart::LinkAction(k) => crate::overlay::Dialog::link_action_label(k).into(),
                DPart::Invitee(k) => d.invitee_name(k),
                DPart::CancelInvite(_) => "Cancel invite".into(),
                DPart::Loading if d.kind == Kind::InvitePeople => d.loading_text().into(),
                DPart::Retry if d.kind == Kind::InvitePeople => d.retry_label().into(),
                DPart::Label if d.kind == Kind::InvitePeople => d.manage_label().into(),
                DPart::Hint if d.kind == Kind::InvitePeople => d.manage_hint(),
                DPart::SaveName => "Save name".into(),
                DPart::Vanity(k) => d.vanity_name(k),
                DPart::VanityText(k) => d.vanity_text(k),
                DPart::Member(k) if d.kind == Kind::StartDirect => d.chosen_name(k),
                DPart::Member(k) => d.member_name(k),
                DPart::Unsaved => crate::space_settings::UNSAVED.into(),
                DPart::Reset => "Reset".into(),
                DPart::SaveChanges => d.save_changes_label().into(),
                DPart::ManageRow(k) => d.browse_manage_name(k),
                DPart::SearchControl(slot) => d.search_control_name(slot),
                DPart::RemoveMember(k) if d.kind == Kind::StartDirect => d
                    .chosen
                    .get(k)
                    .map_or_else(|| "Remove".into(), |p| format!("Remove {}", p.display_name)),
                DPart::RemoveMember(_) => "Remove".into(),
                DPart::DeleteOpen => d.delete_label().into(),
                DPart::Field | DPart::Label
                    if matches!(d.kind, Kind::CreateSpace | Kind::CreateChannel) =>
                {
                    d.create_label().into()
                }
                DPart::Guide => crate::manage::GUIDE.into(),
                DPart::Toggle => "Private channel".into(),
                DPart::Preview => d.preview_label(),
                DPart::Hint if d.kind == Kind::Browse => d.browse_empty().into(),
                DPart::Channel(k) => d.browse_row_name(k),
                DPart::Field => "Message".into(),
                DPart::Hint if matches!(d.kind, Kind::Invitation | Kind::CreateChannel) => {
                    d.hint_text()
                }
                DPart::Error => d.error.clone().unwrap_or_default(),
                DPart::Reload => "Discard draft and load latest".into(),
                DPart::Cancel => d.cancel_label().into(),
                DPart::Primary => d.primary_label().into(),
                // web's Dialog names its X "Close {title}".
                DPart::Close if d.kind != Kind::History => format!("Close {}", d.title()),
                DPart::Custom
                | DPart::Number(_)
                | DPart::Unit(_)
                | DPart::Landing
                | DPart::LandingChoice(_)
                | DPart::CreateLink
                | DPart::LinkRow(_)
                | DPart::LinkCopy(_)
                | DPart::LinkRevoke(_) => d.custom_name(p),
                DPart::Suggest(k) => d.suggestion_name(k),
                DPart::Version(k) if d.version_selected(k) => {
                    format!("{}, selected", d.history_text(p))
                }
                _ => d.history_text(p),
            }
        }
        Id::Sign(p) => {
            let Some(s) = &a.signin else {
                return String::new();
            };
            match p {
                Part::Title => s.title().into(),
                Part::Field => s.field_name().into(),
                Part::Message => s.message().unwrap_or_default().into(),
                Part::Primary => s.primary_label().into(),
                Part::OtherEmail => "Use a different email".into(),
                Part::Resend => s.resend_label(),
                Part::Clicker => "Caper Clicker".into(),
            }
        }
    }
}

/// A message row's name: its reply, pin and thread context, author, time
/// and text, as the egui client's accessibility labels read.
fn row_name(c: &crate::model::Conversation, i: usize, text: Option<String>) -> String {
    let m = &c.messages[i];
    let mut text = text.unwrap_or_default();
    // A join line reads as its sentence and time.
    if m.join.is_some() {
        return format!("{text}, {}", m.time);
    }
    // An image-only message would otherwise read "Maya, 10:56 AM: ".
    if text.trim().is_empty() {
        text = m
            .attachments
            .iter()
            .map(|a| crate::files::spoken(a, &m.revealed))
            .collect::<Vec<_>>()
            .join(", ");
    }
    let mut name = String::new();
    // egui's divider is its own label; here it leads the first unread row.
    if m.unread {
        name.push_str("New messages. ");
    }
    if let Some(call) = &m.call {
        name.push_str(&format!("{} {}", call.text(), m.time));
        return name;
    }
    if let Some(r) = &m.reply {
        if r.deleted {
            name.push_str("Replying to a deleted message. ");
        } else {
            name.push_str(&format!("Replying to {}: {}. ", r.author.name, r.text));
        }
    }
    if let Some(who) = &m.pinned_by {
        name.push_str(&format!("Pinned by {who}. "));
    }
    if m.thread_context {
        name.push_str("Replied to a thread. ");
    }
    name.push_str(&format!(
        "{}{}, {}: {}",
        c.members[m.author].name,
        if m.admin { ", Admin" } else { "" },
        m.time,
        text
    ));
    if m.edited_inline {
        name.push_str(" (edited)");
    }
    if let Some(n) = m.thread_replies {
        let s = if n == 1 { "reply" } else { "replies" };
        name.push_str(&format!(". {n} {s}, View thread"));
    }
    name
}

/// A reaction chip's name, as the egui client labels it.
fn chip_name(c: &crate::model::Conversation, i: usize, k: usize) -> String {
    c.messages[i]
        .reactions
        .get(k)
        .map_or_else(String::new, |r| {
            let n = r.count;
            let s = if n == 1 { "reaction" } else { "reactions" };
            let you = if r.mine { ", including you" } else { "" };
            let name = match crate::emoji::find(&r.emoji) {
                Some(entry) => entry.name.clone(),
                None => caper_client::custom_emoji::label(&r.emoji, r.custom.as_ref()),
            };
            format!("{name}, {n} {s}{you}")
        })
}

fn control_type(id: Id) -> UIA_CONTROLTYPE_ID {
    match id {
        Id::Resize(_) => UIA_SliderControlTypeId,
        Id::Narrow(_) => UIA_ButtonControlTypeId,
        Id::Root => UIA_PaneControlTypeId,
        Id::Rail => UIA_ListControlTypeId,
        Id::Space(_) => UIA_ListItemControlTypeId,
        Id::Channels | Id::Directs | Id::History | Id::Members => UIA_ListControlTypeId,
        Id::Channel(_) | Id::Direct(_) | Id::Row(_) | Id::Member(_) => UIA_ListItemControlTypeId,
        Id::MemberSearch(SPartM::Field) => UIA_EditControlTypeId,
        Id::MemberSearch(_) => UIA_ButtonControlTypeId,
        Id::Composer | Id::Sign(Part::Field) => UIA_EditControlTypeId,
        Id::Sign(Part::Title | Part::Message) => UIA_TextControlTypeId,
        Id::Menu => UIA_MenuControlTypeId,
        Id::Profile => UIA_GroupControlTypeId,
        Id::ProfilePart(CPart::Field) => UIA_EditControlTypeId,
        Id::ProfilePart(CPart::RecordingStatus) => UIA_TextControlTypeId,
        Id::ProfilePart(CPart::Invite | CPart::Block) => UIA_MenuItemControlTypeId,
        Id::ProfilePart(_) => UIA_ButtonControlTypeId,
        Id::Suggest => UIA_ListControlTypeId,
        Id::Suggestion(_) => UIA_ListItemControlTypeId,
        Id::Picker => UIA_PaneControlTypeId,
        Id::Pick(PPart::Category(_)) => UIA_TabItemControlTypeId,
        Id::Pick(PPart::Search) => UIA_EditControlTypeId,
        Id::Gifs => UIA_PaneControlTypeId,
        Id::Gif(GPart::Tab(_)) => UIA_TabItemControlTypeId,
        Id::Gif(GPart::Search) => UIA_EditControlTypeId,
        Id::Gif(_) => UIA_ButtonControlTypeId,
        Id::Reply => UIA_TextControlTypeId,
        Id::Older | Id::Newer | Id::Jump | Id::Unread(_) | Id::EmptyMessage | Id::MemberMore => {
            UIA_ButtonControlTypeId
        }
        Id::JumpLabel | Id::UnreadLabel => UIA_TextControlTypeId,
        Id::Original(_) | Id::Embed(..) => UIA_HyperlinkControlTypeId,
        Id::Forward(_, ForwardPart::Body)
        | Id::ThreadPart(TPart::Forward(_, ForwardPart::Body)) => UIA_TextControlTypeId,
        Id::Forward(_, ForwardPart::Link(_))
        | Id::ThreadPart(TPart::Forward(_, ForwardPart::Link(_))) => UIA_HyperlinkControlTypeId,
        Id::Forward(..) => UIA_ButtonControlTypeId,
        Id::Edited(_) | Id::File(..) | Id::Spoiler(..) | Id::BoxPart(_) => UIA_ButtonControlTypeId,
        Id::Joiner(..) => UIA_HyperlinkControlTypeId,
        Id::Video(c) => match c.part {
            crate::video::Part::Seek | crate::video::Part::Volume => UIA_SliderControlTypeId,
            crate::video::Part::Time => UIA_TextControlTypeId,
            _ => UIA_ButtonControlTypeId,
        },
        Id::Tool(..)
        | Id::MenuClose
        | Id::Pick(_)
        | Id::ReplyCancel
        | Id::NewDirect
        | Id::Invite(_) => UIA_ButtonControlTypeId,
        Id::Scheduled(k) if crate::schedule::is_list_text(k) => UIA_TextControlTypeId,
        Id::Scheduled(k) if crate::schedule::is_list_field(k) => UIA_EditControlTypeId,
        Id::Scheduled(_) => UIA_ButtonControlTypeId,
        Id::Bar(crate::directs::BarPart::Text | crate::directs::BarPart::Error)
        | Id::Waiting
        | Id::Typing => UIA_TextControlTypeId,
        Id::Bar(_) => UIA_ButtonControlTypeId,
        Id::Rec(crate::recording::RPart::Status) => UIA_TextControlTypeId,
        Id::Rec(_) => UIA_ButtonControlTypeId,
        Id::Settings(crate::settings::SPart::Text(_) | crate::settings::SPart::Meter) => {
            UIA_TextControlTypeId
        }
        Id::Settings(p) if p.is_slider() => UIA_SliderControlTypeId,
        Id::Settings(
            crate::settings::SPart::Delete
            | crate::settings::SPart::PrivacyPolicy
            | crate::settings::SPart::Terms,
        ) => UIA_HyperlinkControlTypeId,
        Id::Settings(p) if p.is_radio() => UIA_RadioButtonControlTypeId,
        Id::Settings(p) if p.is_toggle() => UIA_CheckBoxControlTypeId,
        Id::Settings(_)
        | Id::Gear
        | Id::Me
        | Id::Audio(_)
        | Id::Inbox(_)
        | Id::UpdateDock
        | Id::MembersToggle => UIA_ButtonControlTypeId,
        Id::SearchButton
        | Id::PinsButton
        | Id::GroupButton
        | Id::CallButton
        | Id::Ring(_)
        | Id::Pins(PinPart::Close | PinPart::Go(_)) => UIA_ButtonControlTypeId,
        Id::Pins(PinPart::Card(_)) => UIA_ListItemControlTypeId,
        Id::Pins(PinPart::Empty) | Id::ReactionError(_) => UIA_TextControlTypeId,
        Id::AccountMenu | Id::DmMenu => UIA_MenuControlTypeId,
        Id::DmItem(_) => UIA_MenuItemControlTypeId,
        Id::DirectOptions(_) | Id::SpaceOptions | Id::ChannelOptions(_) => UIA_ButtonControlTypeId,
        Id::Voice(crate::call::VPart::Status) => UIA_TextControlTypeId,
        Id::Voice(
            crate::call::VPart::Volume
            | crate::call::VPart::InputVolume
            | crate::call::VPart::OutputVolume,
        ) => UIA_SliderControlTypeId,
        Id::Voice(crate::call::VPart::LocalMute) => UIA_CheckBoxControlTypeId,
        Id::Voice(_) => UIA_ButtonControlTypeId,
        Id::AccountItem(_) => UIA_MenuItemControlTypeId,
        Id::MenuItem(_) => UIA_MenuItemControlTypeId,
        Id::Thread => UIA_PaneControlTypeId,
        Id::ThreadPart(TPart::Row(_)) => UIA_ListItemControlTypeId,
        Id::ThreadPart(TPart::Reply | TPart::JumpLabel) => UIA_TextControlTypeId,
        Id::ThreadPart(TPart::Broadcast) => UIA_CheckBoxControlTypeId,
        Id::ThreadPart(TPart::Field) => UIA_EditControlTypeId,
        Id::ThreadPart(_) => UIA_ButtonControlTypeId,
        Id::ProfileEdit(DPart::Field | DPart::Number(_)) => UIA_EditControlTypeId,
        Id::ProfileEdit(p) if crate::profile::editor::focusable(p) => UIA_ButtonControlTypeId,
        Id::ProfileEdit(_) => UIA_TextControlTypeId,
        Id::ForwardDialog(DPart::Forward(FPart::Search | FPart::Note)) => UIA_EditControlTypeId,
        Id::ForwardDialog(DPart::Forward(FPart::Destination(_))) => UIA_CheckBoxControlTypeId,
        Id::ForwardDialog(DPart::Forward(FPart::Link(..))) => UIA_HyperlinkControlTypeId,
        Id::ForwardDialog(p) if crate::forward::focusable(p) => UIA_ButtonControlTypeId,
        Id::ForwardDialog(_) => UIA_TextControlTypeId,
        Id::Dialog(DPart::Field | DPart::Number(_)) => UIA_EditControlTypeId,
        Id::Dialog(
            DPart::Title
            | DPart::Note
            | DPart::Error
            | DPart::Column(_)
            | DPart::Choose
            | DPart::Hint
            | DPart::Loading
            | DPart::Preview
            | DPart::Label
            | DPart::Guide
            | DPart::Heading(_)
            | DPart::Line(_)
            | DPart::VanityText(_)
            | DPart::Link
            | DPart::Invitee(_)
            | DPart::Member(_)
            | DPart::Unsaved
            | DPart::ReactorPerson(_)
            | DPart::LinkRow(_)
            | DPart::CategoryLabel,
        ) => UIA_TextControlTypeId,
        Id::Dialog(DPart::Toggle) => UIA_CheckBoxControlTypeId,
        // Add emoji's previews, the space's emoji rows and their texts.
        Id::Dialog(p @ (DPart::EmojiForm(_) | DPart::SpaceEmoji(_) | DPart::SpaceIcon(_)))
            if !p.emoji_button() =>
        {
            UIA_TextControlTypeId
        }
        Id::Dialog(DPart::Roles(k)) if crate::roles::is_text(k) => UIA_TextControlTypeId,
        Id::Dialog(DPart::Release | DPart::Changes) => UIA_HyperlinkControlTypeId,
        Id::Dialog(_) => UIA_ButtonControlTypeId,
        Id::AttachmentEditor(EPart::Field) => UIA_EditControlTypeId,
        Id::AttachmentEditor(EPart::Title | EPart::Status) => UIA_TextControlTypeId,
        Id::AttachmentEditor(EPart::Canvas) => UIA_ImageControlTypeId,
        Id::AttachmentEditor(_) => UIA_ButtonControlTypeId,
        Id::Viewer(MPart::Panel) => UIA_WindowControlTypeId,
        Id::Viewer(MPart::Title | MPart::Notice) => UIA_TextControlTypeId,
        Id::Viewer(MPart::Stage) => UIA_ImageControlTypeId,
        Id::Viewer(MPart::Seek) => UIA_SliderControlTypeId,
        Id::Viewer(_) => UIA_ButtonControlTypeId,
        Id::Sign(_) | Id::Control(..) => UIA_ButtonControlTypeId,
    }
}

fn runtime_id(id: Id) -> [i32; 3] {
    let (k, i) = match id {
        Id::Resize(p) => (67, p as usize),
        Id::Narrow(p) => (68, p as usize),
        Id::Root => (0, 0),
        Id::Rail => (1, 0),
        Id::Space(i) => (2, i),
        Id::Channels => (3, 0),
        Id::Channel(i) => (4, i),
        Id::Directs => (34, 0),
        Id::Direct(k) => (35, k),
        Id::NewDirect => (36, 0),
        Id::Invite(s) => (50, s.index()),
        Id::Bar(p) => (37, p.index()),
        Id::Rec(p) => (49, p.index()),
        Id::Settings(p) => (
            match p {
                SPart::FeedbackRefresh
                | SPart::FeedbackMore
                | SPart::FeedbackArchived
                | SPart::FeedbackOpen(_)
                | SPart::FeedbackArchive(_) => 65,
                SPart::Connection | SPart::CopyReport => 66,
                _ => 38,
            },
            p.index(),
        ),
        Id::Gear => (39, 0),
        Id::Me => (98, 0),
        Id::Audio(b) => (99, b.index()),
        Id::UpdateDock => (39, 1),
        Id::MembersToggle => (39, 2),
        Id::PinsButton => (39, 3),
        Id::SearchButton => (39, 4),
        Id::GroupButton => (38, 0),
        Id::CallButton => (38, 1),
        Id::Ring(crate::ring::Part::Decline) => (38, 2),
        Id::Ring(crate::ring::Part::Accept) => (38, 3),
        Id::Inbox(k) => (39, 4 + k),
        // Groups 70–77 and 80–87 belong to forwarded cards (`ForwardPart`).
        Id::Pins(PinPart::Close) => (54, 0),
        Id::Pins(PinPart::Card(k)) => (54, 1 + 2 * k),
        Id::Pins(PinPart::Go(k)) => (54, 2 + 2 * k),
        Id::Pins(PinPart::Empty) => (95, 0),
        Id::ReactionError(i) => (96, i),
        Id::AccountMenu => (40, 0),
        Id::DirectOptions(k) => (43, k),
        Id::DmMenu => (44, 0),
        Id::DmItem(k) => (45, k),
        Id::SpaceOptions => (46, 0),
        Id::Voice(crate::call::VPart::Person(k)) => (92, k),
        Id::Voice(p @ (crate::call::VPart::InputVolume | crate::call::VPart::OutputVolume)) => {
            (102, p.index())
        }
        Id::Voice(p) => (48, p.index()),
        Id::ChannelOptions(i) => (47, i),
        Id::AccountItem(k) => (41, k),
        Id::Waiting => (42, 0),
        Id::Scheduled(k) => (100, usize::from(k)),
        Id::Typing => (94, 0),
        Id::History => (5, 0),
        Id::Row(i) => (6, i),
        Id::Members => (7, 0),
        Id::Member(i) => (8, i),
        Id::MemberSearch(p) => (
            55,
            match p {
                SPartM::Open => 0,
                SPartM::Field => 1,
                SPartM::Close => 2,
            },
        ),
        Id::Composer => (9, 0),
        Id::Sign(p) => (10, p as usize),
        Id::Menu => (12, 0),
        Id::Profile => (60, 0),
        Id::ProfilePart(p) => (61, p.index()),
        Id::Suggest => (62, 0),
        Id::Suggestion(k) => (63, k),
        Id::MenuItem(k) => (13, k),
        Id::Dialog(p) => (14, p.index()),
        Id::ProfileEdit(p) => (64, p.index()),
        Id::ForwardDialog(DPart::Forward(c)) => {
            let (kind, row, part) = c.identity();
            (1000 + (row * 8 + kind) as i32, part)
        }
        Id::ForwardDialog(p) => (90, p.index()),
        Id::AttachmentEditor(p) => (51, p.index()),
        Id::Viewer(p) => (52, p.index()),
        Id::Tool(i, t) => (
            15,
            i * 8
                + match t {
                    Tool::Quick(k) => k,
                    Tool::Reply => 3,
                    Tool::Emoji => 4,
                    Tool::More => 5,
                    Tool::Thread => 6,
                },
        ),
        Id::MenuClose => (16, 0),
        Id::Picker => (17, 0),
        Id::Pick(part) => (
            18,
            match part {
                PPart::Close => 0,
                PPart::Search => 1,
                PPart::Add => 2,
                // A space's custom emoji category follows the standard ones.
                PPart::Category(k) => 3 + k,
                PPart::Emoji(i) => 1_000 + i,
            },
        ),
        Id::Gifs => (32, 0),
        Id::Gif(part) => (
            33,
            match part {
                GPart::Close => 0,
                GPart::Search => 1,
                GPart::Tab(k) => 2 + k,
                GPart::Retry => 4,
                GPart::Tile(i) => 16 + i,
            },
        ),
        Id::Reply => (19, 0),
        Id::Older => (20, 0),
        Id::MemberMore => (11, 0),
        Id::Newer => (26, 0),
        Id::Jump => (97, 0),
        Id::EmptyMessage => (101, 0),
        Id::JumpLabel => (97, 1),
        Id::UnreadLabel => (103, 0),
        Id::Unread(crate::unread_banner::Part::Jump) => (103, 1),
        Id::Unread(crate::unread_banner::Part::Read) => (103, 2),
        Id::Original(i) => (27, i),
        Id::Forward(i, p) => {
            let (kind, k) = p.identity();
            (70 + kind as i32, i * 8192 + k)
        }
        Id::Edited(i) => (28, i),
        Id::Joiner(i, k) => (89, i * 1024 + k.min(1023)),
        Id::File(i, k) => (29, i * 16 + k.min(15)),
        Id::Video(c) => (
            56 + i32::from(c.thread) * 2 + i32::from(c.forward),
            c.row * 128 + c.file * 8 + c.part as usize,
        ),
        Id::Embed(i, k) => (31, i * 64 + k.min(63)),
        Id::Spoiler(i, k) => (53, i * 64 + k.min(63)),
        Id::BoxPart(p) => (
            30,
            match p {
                crate::uploads::Part::Attach => 0,
                // Past every file's controls (at most ten files).
                crate::uploads::Part::Gif => 999,
                crate::uploads::Part::Mic => 1000,
                crate::uploads::Part::RemovePreview => 1001,
                crate::uploads::Part::Emoji => 1002,
                crate::uploads::Part::Schedule => 1011,
                crate::uploads::Part::Format(crate::composer::Style::Bold) => 1003,
                crate::uploads::Part::Format(crate::composer::Style::Italic) => 1004,
                crate::uploads::Part::Format(crate::composer::Style::Underline) => 1005,
                crate::uploads::Part::Format(crate::composer::Style::Strikethrough) => 1006,
                crate::uploads::Part::Format(crate::composer::Style::Quote) => 1007,
                crate::uploads::Part::Format(crate::composer::Style::Spoiler) => 1008,
                crate::uploads::Part::Format(crate::composer::Style::Code) => 1009,
                crate::uploads::Part::Format(crate::composer::Style::CodeBlock) => 1010,
                // A recording's chip has no preview: Play takes its place.
                crate::uploads::Part::Open(k) | crate::uploads::Part::Play(k) => 1 + 4 * k,
                crate::uploads::Part::Spoiler(k) => 2 + 4 * k,
                crate::uploads::Part::Remove(k) => 3 + 4 * k,
                crate::uploads::Part::Retry(k) => 4 + 4 * k,
            },
        ),
        Id::ReplyCancel => (19, 1),
        Id::Thread => (21, 0),
        Id::ThreadPart(p) => match p {
            TPart::Close => (22, 0),
            TPart::Sub => (22, 20),
            TPart::Older => (22, 1),
            TPart::Broadcast => (22, 2),
            TPart::Field => (22, 3),
            TPart::Send => (22, 4),
            TPart::Gif => (22, 5),
            TPart::Attach => (22, 21),
            TPart::Emoji => (22, 6),
            TPart::Format(crate::composer::Style::Bold) => (22, 7),
            TPart::Format(crate::composer::Style::Italic) => (22, 8),
            TPart::RemovePreview => (22, 9),
            TPart::Format(crate::composer::Style::Underline) => (22, 10),
            TPart::Format(crate::composer::Style::Strikethrough) => (22, 11),
            TPart::Format(crate::composer::Style::Quote) => (22, 12),
            TPart::Format(crate::composer::Style::Spoiler) => (22, 13),
            TPart::Reply => (22, 14),
            TPart::CancelReply => (22, 15),
            TPart::ReplyItem(idx) => (94, idx),
            TPart::Jump => (22, 16),
            TPart::JumpLabel => (22, 17),
            TPart::Format(crate::composer::Style::Code) => (22, 18),
            TPart::Format(crate::composer::Style::CodeBlock) => (22, 19),
            TPart::Upload(p) => (93, runtime_id(Id::BoxPart(p))[2] as usize),
            TPart::Row(i) => (23, i),
            TPart::Tool(i, tool) => (
                91,
                i * 8
                    + match tool {
                        Tool::Quick(k) => k,
                        Tool::Reply => 3,
                        Tool::Emoji => 4,
                        Tool::More => 5,
                        Tool::Thread => 6,
                    },
            ),
            TPart::Chip(i, k) => (24, i * 64 + k.min(62)),
            TPart::Add(i) => (24, i * 64 + 63),
            TPart::Spoiler(i, k) => (25, i * 64 + k.min(63)),
            TPart::Forward(i, p) => {
                let (kind, k) = p.identity();
                (80 + kind as i32, i * 8192 + k)
            }
        },
        Id::Control(i, action) => (
            11,
            i * 64
                + match action {
                    Action::Retry => 0,
                    Action::Dismiss => 1,
                    Action::Add => 2,
                    Action::Chip(k) => 3 + k.min(60),
                },
        ),
    };
    [UiaAppendRuntimeId as i32, k, i as i32]
}

fn node_rect(a: &App, id: Id) -> (f32, f32, f32, f32) {
    let r = match id {
        Id::Resize(p) => a.pane_rect(p).unwrap_or_default(),
        Id::Narrow(p) => a.narrow_rect(p).unwrap_or_default(),
        Id::Root => (0.0, 0.0, a.w, a.h),
        Id::Rail => (0.0, 0.0, crate::theme::RAIL_W, a.h),
        Id::Space(i) => App::space_rect(i),
        Id::Channels => (crate::theme::RAIL_W, 0.0, a.sidebar_w(), a.h),
        Id::Channel(i) => a.channel_rect(i),
        Id::Directs => a.directs_rect(a.direct_rows().len()),
        Id::Direct(k) => a.direct_rect(k),
        Id::NewDirect => a.new_direct_rect(),
        Id::Invite(s) => a.invite_rect(s),
        Id::Bar(p) => a
            .bar_parts()
            .into_iter()
            .find(|(q, _)| *q == p)
            .map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| r),
        Id::Rec(p) => a
            .rec_parts()
            .into_iter()
            .find(|(q, _)| *q == p)
            .map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| r),
        Id::Waiting => a.note_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Scheduled(k) => a.scheduled_part_rect(k).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Typing => a.typing_rect(),
        Id::Settings(p) => a
            .settings
            .as_ref()
            .and_then(|s| s.part_rect(p))
            .unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Gear => a.gear_rect(),
        Id::Me => a.me_rect(),
        Id::Audio(b) => a.foot_button_rect(b),
        Id::Inbox(k) => a.inbox_rect(k),
        Id::MembersToggle => a.members_toggle_rect().unwrap_or_default(),
        Id::SearchButton => a.search_button_rect().unwrap_or_default(),
        Id::PinsButton => a.pins_button_rect().unwrap_or_default(),
        Id::GroupButton => a.group_button_rect().unwrap_or_default(),
        Id::CallButton => a.call_button_rect().unwrap_or_default(),
        Id::Ring(p) => a.ring_part_rect(p).unwrap_or_default(),
        Id::Pins(q) => a
            .pins
            .as_ref()
            .and_then(|p| p.part_rect(q))
            .unwrap_or_default(),
        Id::UpdateDock => a.update_dock_rect().unwrap_or_default(),
        Id::AccountMenu => a.account_menu_rect(),
        Id::DirectOptions(k) => a.direct_options_rect(k),
        Id::SpaceOptions => a.space_options_rect(),
        Id::ChannelOptions(i) => a.channel_options_rect(i),
        Id::Voice(p) => a.voice_rect(p).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::DmMenu => a.dm_menu_rect(),
        Id::DmItem(k) => a.dm_item_rect(k),
        Id::AccountItem(k) => a.account_item_rect(k),
        Id::History => (a.list_x(), a.history_y(), a.list_w(), a.vh()),
        Id::Row(i) => a.row_rect(i),
        Id::Control(i, action) => {
            let (_, y, _, _) = a.row_rect(i);
            a.row_controls(i)
                .into_iter()
                .find(|(c, _)| *c == action)
                .map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| {
                    (
                        a.list_x() + r.left,
                        y + r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                    )
                })
        }
        Id::ReactionError(i) => {
            let (_, y, _, _) = a.row_rect(i);
            a.row_error(i).map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| {
                (
                    a.list_x() + r.left,
                    y + r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                )
            })
        }
        Id::Members => (a.members_x(), a.members_y(), a.members_w(), a.members_h()),
        Id::Member(i) => a.member_rect(i),
        Id::MemberMore => a.member_more_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::MemberSearch(p) => a.member_search_rect(p).unwrap_or_default(),
        Id::Composer => a.box_rect(),
        Id::AttachmentEditor(p) => a
            .attachment_editor
            .as_ref()
            .and_then(|e| e.part_rect(p))
            .unwrap_or_default(),
        Id::Viewer(p) => a
            .viewer
            .as_ref()
            .and_then(|v| v.part_rect(p))
            .unwrap_or_default(),
        Id::Menu => a
            .menu
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), crate::overlay::Menu::rect),
        Id::Profile => a.profile_rect().unwrap_or_default(),
        Id::Suggest => a.suggest_rects().map_or((0.0, 0.0, 0.0, 0.0), |(r, _)| r),
        Id::Suggestion(k) => a
            .suggest_rects()
            .and_then(|(_, rows)| rows.get(k).copied())
            .unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::ProfilePart(p) => a
            .profile_parts()
            .into_iter()
            .find(|(q, _)| *q == p)
            .map_or((0.0, 0.0, 0.0, 0.0), |(_, r)| r),
        Id::MenuItem(k) => a
            .menu
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), |m| m.item_rect(k)),
        Id::ProfileEdit(p) => a
            .dialog
            .as_ref()
            .and_then(|d| d.profile_bounds(p))
            .unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::ForwardDialog(p) => a
            .dialog
            .as_ref()
            .and_then(|d| d.forward_bounds(p))
            .unwrap_or_default(),
        Id::Dialog(p) => a
            .dialog
            .as_ref()
            .and_then(|d| {
                if d.kind == Kind::Reactions {
                    d.reactor_bounds(p)
                } else {
                    d.part_rect(p)
                }
            })
            .unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Tool(i, t) => a
            .tools(i)
            .iter()
            .position(|s| s.tool == t)
            .map_or((0.0, 0.0, 0.0, 0.0), |k| a.tool_rect(i, k)),
        Id::MenuClose => a
            .menu
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), crate::overlay::Menu::close_rect),
        Id::Picker => a
            .picker
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), crate::actions::Picker::rect),
        Id::Pick(part) => a
            .picker
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), |p| p.part_rect(part)),
        Id::Gifs => a
            .gifs
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), crate::gifs::Picker::rect),
        Id::Gif(part) => a
            .gifs
            .as_ref()
            .map_or((0.0, 0.0, 0.0, 0.0), |p| p.part_rect(part)),
        Id::Reply => a.reply_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::ReplyCancel => a.reply_cancel_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Older => a.head_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Newer => a.foot_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::JumpLabel => a.jump_label_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Jump => a.jump_button_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::UnreadLabel => a.unread_label_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Unread(p) => a.unread_button_rect(p).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::EmptyMessage => a.empty_message_rect().unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Original(i) => a.quote_link_rect(i).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Forward(i, p) => a
            .forward_parts(false, i)
            .into_iter()
            .find(|(q, _, _)| *q == p)
            .map_or((0.0, 0.0, 0.0, 0.0), |(_, r, _)| r),
        Id::Edited(i) => a.edited_rect(i).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Joiner(i, k) => a.joiner_rect(i, k).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::File(i, k) => a.file_rect(i, k).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Video(c) => a.video_rect(c).unwrap_or_default(),
        Id::BoxPart(p) => a.box_part_rect(p).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Embed(i, k) => a.embed_rect(i, k).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Spoiler(i, k) => a.spoiler_rect(i, k).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Thread => (a.thread_x(), 0.0, a.thread_w(), a.h),
        Id::ThreadPart(p) => a.thread_part_rect(p).unwrap_or((0.0, 0.0, 0.0, 0.0)),
        Id::Sign(p) => a
            .signin
            .as_ref()
            .and_then(|s| s.part_rect(p))
            .map_or((0.0, 0.0, 0.0, 0.0), |(r, _)| r),
    };
    // The conversation can be narrower than its text measurement minimum.
    // Match the composition clip so UIA and tooltips cannot hit its neighbor.
    let mut owner = id;
    while let Some(p) = parent(owner).filter(|p| *p != Id::Root) {
        owner = p;
    }
    let (left, right) = match owner {
        Id::History
        | Id::Composer
        | Id::BoxPart(_)
        | Id::Reply
        | Id::ReplyCancel
        | Id::Waiting
        | Id::Scheduled(_)
        | Id::Typing
        | Id::Bar(_)
        | Id::Rec(_)
        | Id::MembersToggle
        | Id::GroupButton
        | Id::CallButton
        | Id::SearchButton
        | Id::PinsButton => (a.list_x(), a.list_x() + a.chat_width()),
        _ => return r,
    };
    let (x, y, w, h) = r;
    let start = x.max(left);
    (start, y, ((x + w).min(right) - start).max(0.0), h)
}

fn screen_origin(a: &App) -> (f64, f64) {
    let mut p = POINT::default();
    unsafe {
        let _ = ClientToScreen(a.hwnd, &mut p);
    }
    (p.x as f64, p.y as f64)
}

fn bounds(a: &App, id: Id) -> UiaRect {
    let (x, y, w, h) = node_rect(a, id);
    let (ox, oy) = screen_origin(a);
    let s = a.scale as f64;
    UiaRect {
        left: ox + x as f64 * s,
        top: oy + y as f64 * s,
        width: w as f64 * s,
        height: h as f64 * s,
    }
}

fn safe_array_i32(v: &[i32]) -> *mut SAFEARRAY {
    unsafe {
        let sa = SafeArrayCreateVector(VT_I4, 0, v.len() as u32);
        for (i, x) in v.iter().enumerate() {
            let _ = SafeArrayPutElement(sa, &(i as i32), std::ptr::from_ref(x).cast());
        }
        sa
    }
}

fn safe_array_f64(v: &[f64]) -> *mut SAFEARRAY {
    unsafe {
        let sa = SafeArrayCreateVector(VT_R8, 0, v.len() as u32);
        for (i, x) in v.iter().enumerate() {
            let _ = SafeArrayPutElement(sa, &(i as i32), std::ptr::from_ref(x).cast());
        }
        sa
    }
}

fn safe_array_unknown(v: &[IUnknown]) -> *mut SAFEARRAY {
    unsafe {
        let sa = SafeArrayCreateVector(VT_UNKNOWN, 0, v.len() as u32);
        for (i, x) in v.iter().enumerate() {
            let _ = SafeArrayPutElement(sa, &(i as i32), x.as_raw());
        }
        sa
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    ISelectionItemProvider,
    IValueProvider,
    IToggleProvider,
    IRangeValueProvider,
    ITextProvider,
    ITextProvider2
)]
pub struct Node {
    pub id: Id,
}

pub fn node(id: Id) -> IRawElementProviderSimple {
    Node { id }.into()
}

/// Whether the account menu's item `k` is a status row.
fn status_item(k: usize) -> bool {
    crate::with_app(|a| a.account_item_status(k).is_some()).unwrap_or(false)
}

/// Whether the open menu's item `k` is Hide muted channels.
fn hide_muted_item(k: usize) -> bool {
    crate::with_app(|a| {
        matches!(
            a.dm_menu_items().1.get(k),
            Some(crate::directs::MenuItem::HideMuted(_))
        )
    })
    .unwrap_or(false)
}

fn fragment(id: Id) -> IRawElementProviderFragment {
    Node { id }.into()
}

impl IRawElementProviderSimple_Impl for Node_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let ok = match self.id {
            Id::Resize(_) => pattern == UIA_RangeValuePatternId,
            Id::Narrow(_) => pattern == UIA_InvokePatternId,
            Id::Waiting => {
                pattern == UIA_InvokePatternId && crate::with_app(|a| a.note_bar).unwrap_or(false)
            }
            Id::Scheduled(k) => {
                pattern == UIA_InvokePatternId
                    && !crate::schedule::is_list_text(k)
                    && !crate::schedule::is_list_field(k)
            }
            Id::Space(_) | Id::Channel(_) | Id::Direct(_) => {
                pattern == UIA_InvokePatternId || pattern == UIA_SelectionItemPatternId
            }
            Id::Settings(p) if p.is_radio() => {
                pattern == UIA_InvokePatternId || pattern == UIA_SelectionItemPatternId
            }
            Id::Settings(p) if p.is_toggle() => pattern == UIA_TogglePatternId,
            Id::Settings(p) if p.is_slider() => pattern == UIA_RangeValuePatternId,
            // The status menu's rows: one is selected, your current status.
            Id::AccountItem(k) if status_item(k) => {
                pattern == UIA_InvokePatternId || pattern == UIA_SelectionItemPatternId
            }
            Id::Video(c) => match c.part {
                crate::video::Part::Seek | crate::video::Part::Volume => {
                    pattern == UIA_RangeValuePatternId
                }
                crate::video::Part::Time => false,
                _ => pattern == UIA_InvokePatternId,
            },
            Id::Voice(
                crate::call::VPart::Volume
                | crate::call::VPart::InputVolume
                | crate::call::VPart::OutputVolume,
            ) => pattern == UIA_RangeValuePatternId,
            Id::Voice(crate::call::VPart::LocalMute) => pattern == UIA_TogglePatternId,
            // The space menu's Hide muted channels is a checkbox item.
            Id::DmItem(k) if hide_muted_item(k) => {
                pattern == UIA_InvokePatternId || pattern == UIA_TogglePatternId
            }
            // A formatting button is pressed while the selection has its style.
            Id::BoxPart(crate::uploads::Part::Format(_)) | Id::ThreadPart(TPart::Format(_)) => {
                pattern == UIA_InvokePatternId || pattern == UIA_TogglePatternId
            }
            Id::Settings(crate::settings::SPart::Text(_) | crate::settings::SPart::Meter) => false,
            Id::Voice(crate::call::VPart::Status)
            | Id::Pins(PinPart::Empty)
            | Id::ReactionError(_) => false,
            Id::Settings(_)
            | Id::Voice(_)
            | Id::Gear
            | Id::Me
            | Id::Audio(_)
            | Id::Inbox(_)
            | Id::MembersToggle
            | Id::SearchButton
            | Id::PinsButton
            | Id::GroupButton
            | Id::CallButton
            | Id::Ring(_)
            | Id::Pins(_)
            | Id::UpdateDock
            | Id::AccountItem(_)
            | Id::DirectOptions(_)
            | Id::SpaceOptions
            | Id::ChannelOptions(_)
            | Id::DmItem(_) => pattern == UIA_InvokePatternId,
            Id::Sign(Part::Title | Part::Message) => false,
            Id::Forward(_, ForwardPart::Body)
            | Id::ThreadPart(
                TPart::Forward(_, ForwardPart::Body) | TPart::Reply | TPart::JumpLabel,
            ) => false,
            Id::Forward(..) => pattern == UIA_InvokePatternId,
            Id::Rec(p) => p.button() && pattern == UIA_InvokePatternId,
            Id::MenuItem(_)
            | Id::NewDirect
            | Id::Invite(_)
            | Id::Bar(
                crate::directs::BarPart::Accept
                | crate::directs::BarPart::Decline
                | crate::directs::BarPart::Block
                | crate::directs::BarPart::Unblock
                | crate::directs::BarPart::Join,
            )
            | Id::MenuClose
            | Id::Tool(..)
            | Id::ReplyCancel
            | Id::Older
            | Id::MemberMore
            | Id::Newer
            | Id::Jump
            | Id::Unread(_)
            | Id::EmptyMessage
            | Id::Original(_)
            | Id::Edited(_)
            | Id::Joiner(..)
            | Id::File(..)
            | Id::Embed(..)
            | Id::Spoiler(..)
            | Id::BoxPart(_) => pattern == UIA_InvokePatternId,
            Id::Pick(PPart::Category(_)) => {
                pattern == UIA_InvokePatternId || pattern == UIA_SelectionItemPatternId
            }
            Id::Pick(PPart::Search) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::Pick(_) => pattern == UIA_InvokePatternId,
            Id::Gif(GPart::Tab(_)) => {
                pattern == UIA_InvokePatternId || pattern == UIA_SelectionItemPatternId
            }
            Id::Gif(GPart::Search) | Id::MemberSearch(SPartM::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::MemberSearch(_) => pattern == UIA_InvokePatternId,
            Id::Gif(_) => pattern == UIA_InvokePatternId,
            Id::ProfileEdit(DPart::Field | DPart::Number(_)) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::ProfileEdit(p) => {
                pattern == UIA_InvokePatternId && crate::profile::editor::focusable(p)
            }
            Id::ForwardDialog(DPart::Forward(FPart::Search | FPart::Note)) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::ForwardDialog(DPart::Forward(FPart::Destination(_) | FPart::Format(_))) => {
                pattern == UIA_TogglePatternId
            }
            Id::ForwardDialog(p) => pattern == UIA_InvokePatternId && crate::forward::focusable(p),
            Id::Dialog(DPart::Toggle) => pattern == UIA_TogglePatternId,
            Id::AttachmentEditor(EPart::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::AttachmentEditor(EPart::Title | EPart::Status | EPart::Canvas) => false,
            Id::AttachmentEditor(_) => pattern == UIA_InvokePatternId,
            Id::Viewer(p) => {
                pattern == UIA_InvokePatternId && Viewer::focusable(p) && p != MPart::Seek
            }
            Id::Dialog(DPart::Number(_)) => pattern == UIA_ValuePatternId,
            Id::Dialog(DPart::Schedule(k)) => {
                pattern == UIA_InvokePatternId && !crate::schedule::is_text(k)
            }
            Id::Dialog(DPart::Roles(k)) => {
                pattern == UIA_InvokePatternId && !crate::roles::is_text(k)
            }
            Id::Dialog(DPart::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::Dialog(
                DPart::Reload
                | DPart::Cancel
                | DPart::Primary
                | DPart::Close
                | DPart::Version(_)
                | DPart::Retry
                | DPart::Older
                | DPart::Suggest(_)
                | DPart::Channel(_)
                | DPart::Copy
                | DPart::More
                | DPart::LinkAction(_)
                | DPart::CancelInvite(_)
                | DPart::Custom
                | DPart::Unit(_)
                | DPart::Landing
                | DPart::LandingChoice(_)
                | DPart::CreateLink
                | DPart::LinkCopy(_)
                | DPart::LinkRevoke(_)
                | DPart::SaveName
                | DPart::Vanity(_)
                | DPart::Reset
                | DPart::SaveChanges
                | DPart::ManageRow(_)
                | DPart::RemoveMember(_)
                | DPart::ReactorTab(_)
                | DPart::DeleteOpen
                | DPart::Emoji
                | DPart::EmojiRemove
                | DPart::CategoryChoice(_)
                | DPart::TypingEmoji(_)
                | DPart::SearchControl(_)
                | DPart::Release
                | DPart::Changes,
            ) => pattern == UIA_InvokePatternId,
            Id::Dialog(p @ (DPart::EmojiForm(_) | DPart::SpaceEmoji(_) | DPart::SpaceIcon(_))) => {
                pattern == UIA_InvokePatternId && p.emoji_button()
            }
            Id::Sign(Part::Primary | Part::OtherEmail | Part::Resend | Part::Clicker) => {
                pattern == UIA_InvokePatternId
            }
            Id::Composer | Id::Sign(Part::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::Row(_) | Id::ThreadPart(TPart::Row(_)) => pattern == UIA_TextPatternId,
            Id::Control(..) => pattern == UIA_InvokePatternId,
            Id::ThreadPart(TPart::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::ThreadPart(TPart::Broadcast) => pattern == UIA_TogglePatternId,
            Id::ProfilePart(CPart::Field) => {
                pattern == UIA_ValuePatternId
                    || pattern == UIA_TextPatternId
                    || pattern == UIA_TextPattern2Id
            }
            Id::ProfilePart(CPart::RecordingStatus) => false,
            Id::ProfilePart(_) => pattern == UIA_InvokePatternId,
            Id::Suggestion(_) => pattern == UIA_InvokePatternId,
            Id::ThreadPart(_) => pattern == UIA_InvokePatternId,
            _ => false,
        };
        if ok {
            Ok(self.to_interface::<IUnknown>())
        } else {
            Err(Error::empty())
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            Ok(match property {
                UIA_NamePropertyId => VARIANT::from(BSTR::from(name(a, id))),
                // The scheduled messages bar opens their list.
                UIA_ControlTypePropertyId if id == Id::Waiting && a.note_bar => {
                    VARIANT::from(UIA_ButtonControlTypeId.0)
                }
                UIA_ControlTypePropertyId if matches!(id, Id::Dialog(DPart::Schedule(k)) if crate::schedule::is_text(k)) => {
                    VARIANT::from(UIA_TextControlTypeId.0)
                }
                UIA_ControlTypePropertyId if matches!(id, Id::Dialog(DPart::Schedule(k)) if crate::schedule::is_input(k)) => {
                    VARIANT::from(UIA_EditControlTypeId.0)
                }
                UIA_ControlTypePropertyId => VARIANT::from(control_type(id).0),
                UIA_AutomationIdPropertyId => VARIANT::from(BSTR::from(match id {
                    Id::Row(i) => format!("message-{}", a.c.messages[i].id),
                    Id::ThreadPart(TPart::Row(i)) => {
                        a.thread.as_ref().map_or_else(String::new, |t| {
                            format!("thread-message-{}", t.c.messages[i].id)
                        })
                    }
                    _ => format!("{id:?}"),
                })),
                UIA_FrameworkIdPropertyId => VARIANT::from(BSTR::from("Win32")),
                // A chip's who-reacted summary, as its card shows it.
                UIA_HelpTextPropertyId => match id {
                    Id::Resize(_) => VARIANT::from(BSTR::from(crate::panes::HELP)),
                    // A space that can be moved says how, as dragging it does.
                    Id::Space(i) if a.space_orderable(i) => {
                        VARIANT::from(BSTR::from(crate::space_order::HELP))
                    }
                    Id::Control(i, Action::Chip(k)) => {
                        let m = &a.c.messages[i];
                        a.live
                            .as_ref()
                            .and_then(|l| l.reactor_summary(&m.id, &m.reactions.get(k)?.emoji))
                            .map_or_else(VARIANT::default, |s| VARIANT::from(BSTR::from(s)))
                    }
                    // egui's tooltip on its dock.
                    Id::UpdateDock => VARIANT::from(BSTR::from(a.update_dock_help())),
                    // What it opens, or Do Not Disturb's end, as the tooltip says.
                    Id::Me => VARIANT::from(BSTR::from(a.me_tip())),
                    // A status's second line ("Appear offline").
                    Id::AccountItem(k) => a
                        .account_item_detail(k)
                        .map_or_else(VARIANT::default, |d| VARIANT::from(BSTR::from(d))),
                    Id::Settings(SPart::CopyVersion) => {
                        caper_client::updates::InstalledVersion::current()
                            .details
                            .map_or_else(VARIANT::default, |d| VARIANT::from(BSTR::from(d)))
                    }
                    _ => VARIANT::default(),
                },
                UIA_IsKeyboardFocusablePropertyId if matches!(id, Id::Settings(_)) => {
                    VARIANT::from(
                        matches!(id, Id::Settings(p) if !matches!(p, SPart::Text(_) | SPart::Meter)),
                    )
                }
                UIA_IsKeyboardFocusablePropertyId if matches!(id, Id::Video(_)) => {
                    VARIANT::from(matches!(id,Id::Video(c) if c.part!=crate::video::Part::Time))
                }
                UIA_IsKeyboardFocusablePropertyId if matches!(id, Id::ForwardDialog(_)) => {
                    VARIANT::from(
                        matches!(id, Id::ForwardDialog(p) if crate::forward::focusable(p)),
                    )
                }
                UIA_IsKeyboardFocusablePropertyId
                    if matches!(
                        id,
                        Id::Dialog(DPart::Close | DPart::Retry | DPart::ReactorTab(_))
                    ) && a.dialog.as_ref().is_some_and(|d| d.kind == Kind::Reactions) =>
                {
                    VARIANT::from(true)
                }
                UIA_IsKeyboardFocusablePropertyId
                    if a.dialog.as_ref().is_some_and(|d| d.schedule.is_some())
                        && matches!(id, Id::Dialog(_)) =>
                {
                    VARIANT::from(
                        matches!(
                            id,
                            Id::Dialog(DPart::Close | DPart::Cancel | DPart::Primary)
                        ) || matches!(id, Id::Dialog(DPart::Schedule(k)) if !crate::schedule::is_text(k)),
                    )
                }
                UIA_IsKeyboardFocusablePropertyId
                    if matches!(id, Id::Dialog(DPart::Cancel | DPart::Primary))
                        && a.dialog.as_ref().is_some_and(|d| d.button.is_some()) =>
                {
                    VARIANT::from(true)
                }
                UIA_IsKeyboardFocusablePropertyId if matches!(id, Id::Scheduled(_)) => {
                    VARIANT::from(
                        matches!(id, Id::Scheduled(k) if !crate::schedule::is_list_text(k)),
                    )
                }
                UIA_IsKeyboardFocusablePropertyId => VARIANT::from(matches!(
                    id,
                    Id::Composer
                        | Id::History
                        | Id::Resize(_)
                        | Id::Narrow(_)
                        | Id::ProfilePart(_)
                        | Id::Viewer(
                            MPart::Link
                                | MPart::Copy
                                | MPart::Save
                                | MPart::Open
                                | MPart::Close
                                | MPart::Previous
                                | MPart::Next
                                | MPart::Play
                                | MPart::Seek
                                | MPart::Mute
                        )
                        | Id::AttachmentEditor(
                            EPart::Field
                                | EPart::Cancel
                                | EPart::Done
                                | EPart::View
                                | EPart::Crop
                                | EPart::Rotate
                                | EPart::Draw
                                | EPart::Erase
                                | EPart::Text
                                | EPart::Undo
                                | EPart::Redo
                                | EPart::Reset
                                | EPart::Color(_)
                                | EPart::Smaller
                                | EPart::Larger
                                | EPart::AddText
                                | EPart::CustomColor
                                | EPart::Open
                                | EPart::Spoiler
                                | EPart::Remove
                        )
                        | Id::Control(..)
                        | Id::Jump
                        | Id::Unread(_)
                        | Id::ThreadPart(TPart::Field)
                        | Id::Space(_)
                        | Id::Channel(_)
                        | Id::Direct(_)
                        | Id::NewDirect
                        | Id::Invite(_)
                        | Id::Inbox(_)
                        | Id::Gear
                        | Id::Me
                        | Id::Audio(_)
                        | Id::MembersToggle
                        | Id::SearchButton
                        | Id::PinsButton
                        | Id::GroupButton
                        | Id::CallButton
                        | Id::Ring(_)
                        | Id::Pins(PinPart::Close | PinPart::Go(_))
                        | Id::UpdateDock
                        | Id::Menu
                        | Id::AccountMenu
                        | Id::AccountItem(_)
                        | Id::DmMenu
                        | Id::DirectOptions(_)
                        | Id::SpaceOptions
                        | Id::ChannelOptions(_)
                        | Id::Voice(
                            crate::call::VPart::Join(_)
                                | crate::call::VPart::Mute
                                | crate::call::VPart::Deafen
                                | crate::call::VPart::Leave
                                | crate::call::VPart::Dismiss
                                | crate::call::VPart::Open
                                | crate::call::VPart::People
                                | crate::call::VPart::Person(_)
                                | crate::call::VPart::Volume
                                | crate::call::VPart::LocalMute
                                | crate::call::VPart::InputVolume
                                | crate::call::VPart::OutputVolume
                                | crate::call::VPart::Previous
                                | crate::call::VPart::Next
                                | crate::call::VPart::Share
                                | crate::call::VPart::OwnPreview
                                | crate::call::VPart::TogglePreview
                                | crate::call::VPart::Screen(_)
                                | crate::call::VPart::KeepSharing
                                | crate::call::VPart::StopCheck
                        )
                        | Id::DmItem(_)
                        | Id::Bar(
                            crate::directs::BarPart::Accept
                                | crate::directs::BarPart::Decline
                                | crate::directs::BarPart::Block
                                | crate::directs::BarPart::Unblock
                                | crate::directs::BarPart::Join
                        )
                        | Id::MenuItem(_)
                        | Id::ProfileEdit(
                            DPart::Field
                                | DPart::Number(0)
                                | DPart::Close
                                | DPart::Cancel
                                | DPart::Primary
                                | DPart::Retry
                                | DPart::Profile(_)
                        )
                        | Id::Pick(PPart::Search)
                        | Id::Gif(GPart::Search)
                        | Id::MemberSearch(_)
                        | Id::Dialog(
                            DPart::Field
                                | DPart::Number(_)
                                | DPart::Reload
                                | DPart::Cancel
                                | DPart::Primary,
                        )
                        | Id::Sign(Part::Field | Part::Primary | Part::OtherEmail | Part::Resend)
                )),
                UIA_HasKeyboardFocusPropertyId => VARIANT::from(focused(a) == Some(id)),
                UIA_IsEnabledPropertyId => VARIANT::from(match (id, &a.signin) {
                    (Id::Narrow(p), _) => a.narrow_enabled(p),
                    (Id::Video(c), _) => c.part == crate::video::Part::Time || a.video_enabled(c),
                    (Id::Sign(Part::Field), Some(s)) => s.editable(),
                    (Id::Sign(Part::Title | Part::Message), _) => true,
                    (Id::Dialog(p) | Id::ProfileEdit(p) | Id::ForwardDialog(p), _) => {
                        a.dialog.as_ref().is_some_and(|d| d.enabled(p))
                    }
                    (Id::ProfilePart(p), _) => a.profile_part_enabled(p),
                    (Id::AttachmentEditor(p), _) => {
                        a.attachment_editor.as_ref().is_some_and(|e| e.enabled(p))
                    }
                    (Id::Viewer(p), _) => a.viewer.as_ref().is_some_and(|v| v.enabled(p)),
                    (Id::Invite(s), _) => a.invite_enabled(s),
                    (Id::Settings(p), _) => a.settings.as_ref().is_some_and(|s| s.enabled(p)),
                    (Id::Voice(p), _) => a.voice_enabled(p),
                    (Id::Rec(p), _) => a.rec_enabled(p),
                    (Id::BoxPart(crate::uploads::Part::Mic), _) => a.mic_blocked().is_none(),
                    (Id::BoxPart(crate::uploads::Part::Schedule), _) => a.schedule_enabled(),
                    (Id::DmItem(k), _) => {
                        let (on, items) = a.dm_menu_items();
                        items.get(k).is_some_and(|i| i.usable(on))
                    }
                    (Id::MenuItem(k), _) => a
                        .menu
                        .as_ref()
                        .and_then(|m| m.items.get(k))
                        .is_some_and(|item| item.enabled()),
                    (Id::Sign(p), Some(s)) => s.part_rect(p).is_some_and(|(_, on)| on),
                    (Id::Tool(i, t), _) => a.tools(i).iter().any(|s| s.tool == t && s.enabled),
                    (Id::ThreadPart(p), _) => a.thread_part_enabled(p),
                    (Id::BoxPart(crate::uploads::Part::Attach), _) => {
                        a.live.as_ref().is_some_and(|l| l.can_attach())
                    }
                    (Id::Unread(crate::unread_banner::Part::Jump), _) => {
                        a.unread_banner().is_some_and(|b| b.enabled())
                    }
                    (Id::Newer, _) => a.foot_head().enabled,
                    (Id::MemberMore, _) => a.paging.as_ref().is_some_and(|p| p.more == Some(false)),
                    (Id::Older, _) => a.live.as_ref().is_some_and(|l| {
                        matches!(
                            l.older(),
                            crate::live::Older::More | crate::live::Older::Failed
                        )
                    }),
                    _ => true,
                }),
                // Errors and \"We sent a new code\" are announced when they appear.
                UIA_LiveSettingPropertyId if id == Id::Sign(Part::Message) => {
                    VARIANT::from(Assertive.0)
                }
                UIA_LiveSettingPropertyId if id == Id::Typing => VARIANT::from(Polite.0),
                // Settings' version announces "Copied" after a copy.
                UIA_LiveSettingPropertyId if id == Id::Settings(SPart::CopyVersion) => {
                    VARIANT::from(Polite.0)
                }
                // A reaction's failure is an alert, as web's role="alert".
                UIA_LiveSettingPropertyId if matches!(id, Id::ReactionError(_)) => {
                    VARIANT::from(Assertive.0)
                }
                UIA_IsOffscreenPropertyId => {
                    let (_, y, _, h) = node_rect(a, id);
                    VARIANT::from(y + h < 0.0 || y > a.h)
                }
                UIA_IsPasswordPropertyId => VARIANT::from(false),
                _ => VARIANT::default(),
            })
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.id == Id::Root {
            let hwnd = with(|a| Ok(a.hwnd))?;
            unsafe { UiaHostProviderFromHwnd(hwnd) }
        } else {
            Err(Error::empty())
        }
    }
}

impl IRawElementProviderFragment_Impl for Node_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let id = self.id;
        let target = with(|a| {
            Ok(match direction {
                NavigateDirection_Parent => parent(id),
                NavigateDirection_FirstChild => children(a, id).first().copied(),
                NavigateDirection_LastChild => children(a, id).last().copied(),
                NavigateDirection_NextSibling | NavigateDirection_PreviousSibling => parent(id)
                    .and_then(|p| {
                        let sibs = children(a, p);
                        let i = sibs.iter().position(|s| *s == id)?;
                        if direction == NavigateDirection_NextSibling {
                            sibs.get(i + 1).copied()
                        } else {
                            i.checked_sub(1).map(|j| sibs[j])
                        }
                    }),
                _ => None,
            })
        })?;
        target.map(fragment).ok_or_else(Error::empty)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        if self.id == Id::Root {
            return Ok(std::ptr::null_mut());
        }
        Ok(safe_array_i32(&runtime_id(self.id)))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let id = self.id;
        if id == Id::Root {
            return Ok(UiaRect::default());
        }
        with(|a| Ok(bounds(a, id)))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            if !matches!(id, Id::Resize(_)) {
                a.clear_pane_focus();
            }
            if !matches!(id, Id::Narrow(_)) {
                a.narrow.focus = None;
            }
            match id {
                Id::Composer => a.set_composer_focus(true),
                Id::Scheduled(k) => a.focus_scheduled_part(k),
                Id::Waiting if a.note_bar => a.focus_scheduled_part(crate::schedule::BAR),
                Id::History => a.focus_history(),
                Id::Jump => a.set_jump_kb(true),
                Id::Unread(p) => a.set_unread_kb(Some(p)),
                Id::Channel(i) => {
                    a.focus_side(crate::Side::Channel(i));
                    a.side_ring = true;
                }
                Id::Direct(k) => {
                    a.focus_side(crate::Side::Direct(k));
                    a.side_ring = true;
                }
                Id::Inbox(k) => {
                    a.focus_side(crate::Side::Inbox(k));
                    a.side_ring = true;
                }
                Id::Space(i) => {
                    a.focus_side(crate::Side::Space(i));
                    a.side_ring = true;
                }
                Id::Resize(p) => a.focus_pane(p),
                Id::Narrow(p) => a.focus_narrow(p),
                Id::Video(c) if a.video_enabled(c) => a.focus_video(c),
                Id::Voice(p) if p != crate::call::VPart::Status => a.focus_voice(p),
                Id::Sign(Part::Field) => a.set_signin_focus(true),
                Id::Dialog(DPart::Field) => a.dialog_activate(DPart::Field),
                Id::Dialog(DPart::Number(k)) => a.dialog_activate(DPart::Number(k)),
                Id::Dialog(p @ (DPart::Cancel | DPart::Primary))
                    if a.dialog.as_ref().is_some_and(|d| d.button.is_some()) =>
                {
                    if let Some(d) = &mut a.dialog {
                        d.button = Some(p);
                    }
                    a.events |= crate::EV_FOCUS;
                    a.dialog_changed();
                }
                Id::Dialog(p) if a.dialog.as_ref().is_some_and(|d| d.kind == Kind::Reactions) => {
                    if let Some(d) = &mut a.dialog {
                        d.reactor_focus(p);
                    }
                    a.events |= crate::EV_FOCUS;
                    a.dialog_changed();
                }
                Id::ProfileEdit(p) => {
                    if let Some(d) = &mut a.dialog {
                        d.profile_focus(p);
                        a.events |= crate::EV_FOCUS;
                        a.dialog_changed();
                    }
                }
                Id::ForwardDialog(p) => {
                    if let Some(d) = &mut a.dialog {
                        d.forward_focus(p);
                        a.events |= crate::EV_FOCUS;
                        a.dialog_changed();
                    }
                }
                Id::Pins(p @ (PinPart::Close | PinPart::Go(_))) => {
                    if let Some(pins) = &mut a.pins {
                        pins.focus_part(p);
                        a.events |= crate::EV_FOCUS;
                        a.pins_changed();
                    }
                }
                Id::Settings(p) if !matches!(p, SPart::Text(_) | SPart::Meter) => {
                    if let Some(s) = &mut a.settings {
                        s.focus_part(p);
                        a.events |= crate::EV_FOCUS;
                        a.settings_changed();
                    }
                }
                Id::Viewer(p) => {
                    if let Some(v) = &mut a.viewer
                        && Viewer::focusable(p)
                        && v.enabled(p)
                    {
                        v.focus = p;
                        a.events |= crate::EV_FOCUS;
                        a.viewer_changed();
                    }
                }
                Id::AttachmentEditor(p) => {
                    if let Some(e) = &mut a.attachment_editor
                        && e.enabled(p)
                    {
                        e.focus = p;
                        e.field.focused = p == EPart::Field;
                        a.events |= crate::EV_FOCUS;
                        a.attachment_editor_changed();
                    }
                }
                Id::Pick(PPart::Search) => a.picker_activate(PPart::Search),
                Id::Gif(GPart::Search) => a.gifs_activate(GPart::Search),
                Id::MemberSearch(SPartM::Field) => a.set_member_search_focus(true),
                Id::ThreadPart(TPart::Field) => a.set_thread_focus(true),
                Id::ThreadPart(TPart::Tool(i, tool)) => a.focus_thread_tool(i, tool),
                Id::ThreadPart(TPart::Row(i)) => a.set_thread_selection(Some(((i, 0), (i, 0)))),
                Id::ProfilePart(p) => a.focus_profile_part(p),
                Id::Control(i, action) => a.set_kb(Some((i, action))),
                _ => {}
            }
            Ok(())
        })
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Node { id: Id::Root }.into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Node_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let hit = with(|a| {
            let (ox, oy) = screen_origin(a);
            let (px, py) = (
                ((x - ox) / a.scale as f64) as f32,
                ((y - oy) / a.scale as f64) as f32,
            );
            let inside = |id: Id| {
                let (l, t, w, h) = node_rect(a, id);
                px >= l && px < l + w && py >= t && py < t + h
            };
            let mut best = Id::Root;
            if let Some(top) = children(a, Id::Root).into_iter().find(|t| inside(*t)) {
                if matches!(top, Id::History | Id::Thread)
                    && let Some(c) = a
                        .all_video_controls()
                        .into_iter()
                        .find(|c| inside(Id::Video(*c)))
                {
                    return Ok(Id::Video(c));
                }
                if top == Id::Thread
                    && let Some(part @ TPart::Tool(..)) = a.thread_hit(px, py)
                {
                    return Ok(Id::ThreadPart(part));
                }
                best = children(a, top)
                    .into_iter()
                    .find(|c| inside(*c))
                    .unwrap_or(top);
            }
            Ok(best)
        })?;
        Ok(fragment(hit))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        match with(|a| Ok(focused(a)))? {
            Some(id) => Ok(fragment(id)),
            None => Err(Error::empty()),
        }
    }
}

impl IInvokeProvider_Impl for Node_Impl {
    fn Invoke(&self) -> Result<()> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            match id {
                Id::Space(i) => a.select_space(i),
                Id::Channel(i) => a.pick_channel(i),
                Id::Direct(k) => a.pick_direct(k),
                Id::NewDirect => a.open_start_direct(),
                Id::Invite(s) => a.invite_activate(s),
                Id::Bar(p) => a.bar_activate(p),
                Id::Rec(p) => a.rec_activate(p),
                Id::Settings(p) => a.settings_activate(p),
                Id::Narrow(p) => a.narrow_activate(p),
                Id::Voice(p) => a.voice_activate(p),
                Id::Gear => a.open_settings(),
                Id::Me => a.toggle_account_menu(crate::settings::MenuKind::DoNotDisturb),
                Id::Audio(b) => a.foot_button_activate(b),
                Id::Inbox(k) => a.pick_inbox(k),
                Id::MembersToggle => a.toggle_members(),
                Id::SearchButton => a.open_search(),
                Id::PinsButton => a.open_pins(),
                Id::GroupButton => a.open_open_group_settings(),
                Id::CallButton => a.call_button_activate(),
                Id::Ring(p) => a.ring_activate(p),
                Id::MemberSearch(p) => a.member_search_activate(p),
                Id::Pins(q) => a.pins_activate(q),
                Id::UpdateDock => a.open_update_review(),
                Id::AccountItem(k) => a.account_activate(k),
                Id::DirectOptions(k) => a.toggle_dm_menu(k),
                Id::SpaceOptions => {
                    let scope = a.space_scope();
                    a.toggle_scope_menu(scope);
                }
                Id::ChannelOptions(i) => {
                    let scope = a.channel_scope(i);
                    a.toggle_scope_menu(scope);
                }
                Id::DmItem(k) => a.dm_menu_activate(k),
                Id::Sign(p) => a.signin_activate(Some(p)),
                Id::MenuItem(k) => a.menu_activate(k),
                Id::Dialog(p) | Id::ProfileEdit(p) | Id::ForwardDialog(p) => a.dialog_activate(p),
                Id::AttachmentEditor(p) => a.attachment_editor_activate(p),
                Id::Viewer(p) => a.viewer_activate(p),
                Id::Control(i, action) => a.row_action(i, action),
                Id::Tool(i, t) => a.tool_activate(i, t),
                Id::MenuClose => a.close_menu(),
                Id::Pick(part) => a.picker_activate(part),
                Id::Gif(part) => a.gifs_activate(part),
                Id::ReplyCancel => {
                    if a.edit.is_some() {
                        a.cancel_edit();
                    } else {
                        a.cancel_reply();
                    }
                }
                Id::Waiting if a.note_bar => a.toggle_scheduled_list(),
                Id::Scheduled(k) => a.scheduled_list_activate(k),
                Id::Older => a.load_older(),
                Id::MemberMore => a.load_more_members(),
                Id::Newer => a.foot_activate(),
                Id::Jump => a.jump_activate(),
                Id::Unread(p) => a.unread_activate(p),
                Id::EmptyMessage => a.message_space_owner(),
                Id::Original(i) => a.view_original_of(i),
                Id::Forward(i, p) => a.forward_activate(false, i, p),
                Id::Edited(i) => a.open_history_of(i),
                Id::Joiner(i, k) => a.open_joiner(i, k),
                Id::File(i, k) => a.file_activate(i, k, false),
                Id::Video(c) if a.video_enabled(c) => a.video_activate(c),
                Id::BoxPart(p) => a.box_activate(p),
                Id::Embed(i, k) => a.embed_activate(i, k),
                Id::Spoiler(i, k) => a.reveal_spoiler(i, k),
                Id::ThreadPart(p) => a.thread_activate(p),
                Id::ProfilePart(p) => a.profile_activate(p),
                Id::Suggestion(k) => a.suggest_accept(Some(k)),
                _ => {}
            }
            Ok(())
        })
    }
}

impl ISelectionItemProvider_Impl for Node_Impl {
    fn Select(&self) -> Result<()> {
        IInvokeProvider_Impl::Invoke(self)
    }

    fn AddToSelection(&self) -> Result<()> {
        IInvokeProvider_Impl::Invoke(self)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as _).into())
    }

    fn IsSelected(&self) -> Result<BOOL> {
        let id = self.id;
        with(|a| {
            Ok(match id {
                Id::Space(i) => i == a.c.space,
                Id::Channel(i) => i == a.c.channel,
                Id::Direct(k) => a.direct_rows().get(k).is_some_and(|r| r.active),
                Id::Pick(PPart::Category(k)) => {
                    a.picker.as_ref().and_then(|p| p.selected_category()) == Some(k)
                }
                Id::Gif(GPart::Tab(k)) => a.gifs.as_ref().is_some_and(|p| p.selected_tab() == k),
                Id::Settings(p) => a.settings.as_ref().is_some_and(|s| s.checked(p)),
                Id::AccountItem(k) => a.account_item_checked(k),
                _ => false,
            }
            .into())
        })
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(node(parent(self.id).unwrap_or(Id::Root)))
    }
}

impl IValueProvider_Impl for Node_Impl {
    fn SetValue(&self, val: &PCWSTR) -> Result<()> {
        let text = unsafe { val.as_wide().to_vec() };
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            if let Id::AttachmentEditor(p) = id
                && !a.attachment_editor.as_ref().is_some_and(|e| e.enabled(p))
            {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            if let Id::ProfileEdit(p) = id
                && !a.dialog.as_ref().is_some_and(|d| d.profile_enabled(p))
            {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            if let Id::ForwardDialog(p) = id
                && !a.dialog.as_ref().is_some_and(|d| d.forward_enabled(p))
            {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            if let Id::ProfilePart(p) = id
                && !a.profile_part_enabled(p)
            {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            if a.signin.as_ref().is_some_and(|s| !s.editable()) {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            let f = field_mut(a, id);
            f.set_text(text);
            field_changed(a, id, true);
            Ok(())
        })
    }

    fn Value(&self) -> Result<BSTR> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            Ok(BSTR::from_wide(&field(a, id).text))
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        with(|a| {
            if let Id::ProfilePart(p) = self.id {
                return Ok((!a.profile_part_enabled(p)).into());
            }
            if let Id::ForwardDialog(p) = self.id {
                return Ok(a
                    .dialog
                    .as_ref()
                    .is_none_or(|d| !d.forward_enabled(p))
                    .into());
            }
            if let Id::ProfileEdit(p) = self.id {
                return Ok(a
                    .dialog
                    .as_ref()
                    .is_none_or(|d| !d.profile_enabled(p))
                    .into());
            }
            Ok((a.signin.as_ref().is_some_and(|s| !s.editable())
                || matches!(self.id, Id::AttachmentEditor(_))
                    && a.attachment_editor.as_ref().is_none_or(|e| e.busy))
            .into())
        })
    }
}

impl IToggleProvider_Impl for Node_Impl {
    fn Toggle(&self) -> Result<()> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            match id {
                Id::DmItem(k) => a.dm_menu_activate(k),
                Id::ThreadPart(p) => a.thread_activate(p),
                Id::Voice(p) => a.voice_activate(p),
                Id::BoxPart(p) => a.box_activate(p),
                Id::Settings(p) => a.settings_activate(p),
                Id::Dialog(p) | Id::ForwardDialog(p) => a.dialog_activate(p),
                _ => {}
            }
            Ok(())
        })
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        let id = self.id;
        with(|a| {
            let on = match id {
                Id::Voice(crate::call::VPart::LocalMute) => {
                    a.call_playback().is_some_and(|p| p.muted)
                }
                Id::Settings(p) => a.settings.as_ref().is_some_and(|s| s.checked(p)),
                Id::DmItem(k) => matches!(
                    a.dm_menu_items().1.get(k),
                    Some(crate::directs::MenuItem::HideMuted(true))
                ),
                Id::ForwardDialog(p) => a.dialog.as_ref().is_some_and(|d| d.forward_checked(p)),
                Id::Dialog(_) => a.dialog.as_ref().is_some_and(|d| d.private),
                Id::BoxPart(crate::uploads::Part::Format(style)) => a.composer.pressed(style),
                Id::ThreadPart(TPart::Format(style)) => {
                    a.thread.as_ref().is_some_and(|t| t.composer.pressed(style))
                }
                _ => a.thread.as_ref().is_some_and(|t| t.broadcast),
            };
            Ok(if on { ToggleState_On } else { ToggleState_Off })
        })
    }
}

/// The Audio test and per-participant listening volume.
impl IRangeValueProvider_Impl for Node_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        let id = self.id;
        with(|a| {
            if !exists(a, id) {
                return Err(na());
            }
            let enabled = match id {
                Id::Resize(p) => a.pane_rect(p).is_some(),
                Id::Settings(p) => a.settings.as_ref().is_some_and(|s| s.enabled(p)),
                Id::Video(c) => a.video_enabled(c),
                Id::Voice(p) => a.call_slider(p).is_some(),
                _ => false,
            };
            if !enabled {
                return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as _).into());
            }
            let (min, max) = match id {
                Id::Resize(p) => (f64::from(p.min()), f64::from(a.pane_max(p))),
                _ => (0.0, gauge(a, id).map_or(0.0, |g| f64::from(g.1))),
            };
            if !(min..=max).contains(&val) {
                return Err(E_INVALIDARG.into());
            }
            match id {
                Id::Resize(p) => a.set_pane_width(p, val as f32, true),
                Id::Settings(p) => a.set_gauge(p, val.round() as u16, true),
                Id::Video(c) => a.video_seek(c, (val / max.max(1.0)) as f32),
                Id::Voice(p) => a.set_call_slider(p, val.round() as u16, true),
                _ => {}
            }
            Ok(())
        })
    }

    fn Value(&self) -> Result<f64> {
        let id = self.id;
        with(|a| {
            Ok(match id {
                Id::Resize(p) => f64::from(a.pane_value(p)),
                _ => gauge(a, id).map_or(0.0, |g| f64::from(g.0)),
            })
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        let id = self.id;
        with(|a| {
            Ok(match id {
                Id::Resize(_) => false,
                Id::Settings(p) => !a.settings.as_ref().is_some_and(|s| s.enabled(p)),
                Id::Video(c) => !a.video_enabled(c),
                Id::Voice(p) => a.call_slider(p).is_none(),
                _ => true,
            }
            .into())
        })
    }

    fn Maximum(&self) -> Result<f64> {
        let id = self.id;
        with(|a| {
            Ok(match id {
                Id::Resize(p) => f64::from(a.pane_max(p)),
                _ => gauge(a, id).map_or(0.0, |g| f64::from(g.1)),
            })
        })
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(match self.id {
            Id::Resize(p) => f64::from(p.min()),
            _ => 0.0,
        })
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(10.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(match self.id {
            Id::Resize(_) => 10.0,
            // A Fill bar's arrow-key step.
            Id::Voice(_) => f64::from(crate::fill_bar::value::STEP),
            Id::Settings(p) if p.is_volume() => f64::from(crate::fill_bar::value::STEP),
            _ => 1.0,
        })
    }
}

fn gauge(a: &App, id: Id) -> Option<(u16, u16, u16)> {
    match id {
        Id::Settings(p) => a.settings.as_ref()?.gauge(p),
        Id::Video(c) => a.video_gauge(c),
        Id::Voice(crate::call::VPart::Volume) => {
            a.call_playback().map(|p| (p.gain_percent, 200, 1))
        }
        Id::Voice(p) => a.call_slider(p).map(|v| (v, 200, 100)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Text: one implementation over two sources, a text field (the composer or
// the sign-in field) and a message row.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Doc {
    /// The composer or the sign-in field, by node.
    Field(Id),
    Row(usize),
    /// A row in the thread pane.
    ThreadRow(usize),
}

impl Doc {
    fn of(id: Id) -> Self {
        match id {
            Id::Row(i) => Self::Row(i),
            Id::ThreadPart(TPart::Row(i)) => Self::ThreadRow(i),
            _ => Self::Field(id),
        }
    }

    fn id(self) -> Id {
        match self {
            Self::Field(id) => id,
            Self::Row(i) => Id::Row(i),
            Self::ThreadRow(i) => Id::ThreadPart(TPart::Row(i)),
        }
    }

    fn text(self, a: &App) -> Result<Vec<u16>> {
        match self {
            Self::Field(id) if exists(a, id) => Ok(field(a, id).shown_text()),
            Self::Row(i) if exists(a, Id::Row(i)) => {
                Ok(a.rows.row(i).map(|r| r.plain16.clone()).unwrap_or_default())
            }
            Self::ThreadRow(i) if exists(a, self.id()) => Ok(a
                .thread
                .as_ref()
                .and_then(|t| t.rows.row(i))
                .map(|r| r.plain16.clone())
                .unwrap_or_default()),
            _ => Err(na()),
        }
    }

    fn layout(self, a: &App) -> Option<IDWriteTextLayout> {
        match self {
            Self::Field(id) => field(a, id).layout.clone(),
            Self::Row(i) => a.rows.row(i).map(|r| r.text.clone()),
            Self::ThreadRow(i) => a.thread.as_ref()?.rows.row(i).map(|r| r.text.clone()),
        }
    }

    /// Client DIP position of the layout origin.
    fn origin(self, a: &App) -> (f32, f32) {
        match (self, &a.signin) {
            (Self::Field(Id::AttachmentEditor(_)), _) => a
                .attachment_editor
                .as_ref()
                .map_or((0.0, 0.0), |e| e.text_origin()),
            (Self::Field(Id::ProfileEdit(p)), _) => a
                .dialog
                .as_ref()
                .map_or((0.0, 0.0), |d| d.profile_field_origin(p)),
            (Self::Field(Id::ForwardDialog(p)), _) => a
                .dialog
                .as_ref()
                .map_or((0.0, 0.0), |d| d.forward_origin(p)),
            (Self::Field(Id::Dialog(_)), _) => {
                a.dialog.as_ref().map_or((0.0, 0.0), |d| d.text_origin())
            }
            (Self::Field(Id::Sign(_)), Some(s)) => s.field_origin,
            (Self::Field(Id::Pick(_)), _) => {
                a.picker.as_ref().map_or((0.0, 0.0), |p| p.text_origin())
            }
            (Self::Field(Id::Gif(_)), _) => a.gifs.as_ref().map_or((0.0, 0.0), |p| p.text_origin()),
            (Self::Field(Id::ThreadPart(_)), _) => a.thread_text_origin(),
            (Self::Field(Id::ProfilePart(_)), _) => a.profile_text_origin(),
            (Self::Field(Id::MemberSearch(_)), _) => a.member_search_text_origin(),
            (Self::Field(_), _) => a.composer_text_origin(),
            (Self::Row(i), _) => a.row_text_origin(i),
            (Self::ThreadRow(i), _) => a.thread_row_text_origin(i),
        }
    }

    fn selection(self, a: &App) -> (usize, usize) {
        match self {
            Self::Field(id) => {
                let (caret, anchor) = field(a, id).shown_ends();
                (caret.min(anchor), caret.max(anchor))
            }
            Self::Row(i) => App::sel_for(a.sel, i, a.row_len(i))
                .map_or((0, 0), |(s, e)| (s as usize, e as usize)),
            Self::ThreadRow(i) => a
                .thread
                .as_ref()
                .and_then(|t| App::sel_for(t.selection(), i, t.rows.row(i)?.plain16.len() as u32))
                .map_or((0, 0), |(s, e)| (s as usize, e as usize)),
        }
    }

    fn select(self, a: &mut App, s: usize, e: usize) {
        match self {
            Self::Field(id) => {
                let f = field_mut(a, id);
                f.select_shown(s, e);
                field_changed(a, id, false);
            }
            Self::Row(i) => a.set_sel(Some(((i, s as u32), (i, e as u32)))),
            Self::ThreadRow(i) => a.set_thread_selection(Some(((i, s as u32), (i, e as u32)))),
        }
    }
}

fn range(doc: Doc, start: usize, end: usize) -> ITextRangeProvider {
    TextRange {
        doc,
        start: Cell::new(start),
        end: Cell::new(end),
    }
    .into()
}

impl ITextProvider_Impl for Node_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let doc = Doc::of(self.id);
        let (s, e) = with(|a| Ok(doc.selection(a)))?;
        let r: IUnknown = range(doc, s, e).cast()?;
        Ok(safe_array_unknown(&[r]))
    }

    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        let doc = Doc::of(self.id);
        let n = with(|a| Ok(doc.text(a)?.len()))?;
        let r: IUnknown = range(doc, 0, n).cast()?;
        Ok(safe_array_unknown(&[r]))
    }

    fn RangeFromChild(&self, _child: Ref<IRawElementProviderSimple>) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }

    fn RangeFromPoint(&self, point: &UiaPoint) -> Result<ITextRangeProvider> {
        let doc = Doc::of(self.id);
        let pos = with(|a| {
            let (ox, oy) = screen_origin(a);
            let (x, y) = doc.origin(a);
            let s = a.scale as f64;
            let n = doc.text(a)?.len();
            let (px, py) = (
                ((point.x - ox) / s) as f32 - x,
                ((point.y - oy) / s) as f32 - y,
            );
            Ok(doc
                .layout(a)
                .map_or(0, |l| gfx::hit_point(&l, px, py) as usize)
                .min(n))
        })?;
        Ok(range(doc, pos, pos))
    }

    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        let doc = Doc::of(self.id);
        let n = with(|a| Ok(doc.text(a)?.len()))?;
        Ok(range(doc, 0, n))
    }

    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Single)
    }
}

impl ITextProvider2_Impl for Node_Impl {
    fn RangeFromAnnotation(
        &self,
        _a: Ref<IRawElementProviderSimple>,
    ) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }

    fn GetCaretRange(&self, isactive: *mut BOOL) -> Result<ITextRangeProvider> {
        let id = self.id;
        let (caret, focused) = with(|a| {
            let f = field(a, id);
            Ok((f.shown_ends().0, f.focused))
        })?;
        if !isactive.is_null() {
            unsafe { *isactive = focused.into() };
        }
        Ok(range(Doc::Field(id), caret, caret))
    }
}

#[implement(ITextRangeProvider)]
struct TextRange {
    doc: Doc,
    start: Cell<usize>,
    end: Cell<usize>,
}

fn is_word(c: u16) -> bool {
    char::from_u32(c as u32).is_some_and(|c| c.is_alphanumeric() || c == '_')
        || (0xD800..0xE000).contains(&c)
}

/// Unit boundaries of a document, sorted, always including 0 and its length.
fn boundaries(t: &[u16], layout: Option<&IDWriteTextLayout>, unit: TextUnit) -> Vec<usize> {
    let n = t.len();
    let mut b = vec![0];
    match unit {
        TextUnit_Character | TextUnit_Format => {
            let mut i = 0;
            while i < n {
                i += if (0xD800..0xDC00).contains(&t[i]) && i + 1 < n {
                    2
                } else {
                    1
                };
                b.push(i);
            }
        }
        TextUnit_Word => {
            let mut i = 0;
            while i < n {
                while i < n && is_word(t[i]) {
                    i += 1;
                }
                while i < n && !is_word(t[i]) {
                    i += 1;
                }
                b.push(i);
            }
        }
        TextUnit_Line => {
            if let Some(l) = layout {
                let mut count = 0u32;
                unsafe {
                    let _ = l.GetLineMetrics(None, &mut count);
                    let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
                    if l.GetLineMetrics(Some(&mut lines), &mut count).is_ok() {
                        let mut p = 0usize;
                        for m in &lines {
                            p += m.length as usize;
                            b.push(p.min(n));
                        }
                    }
                }
            }
        }
        TextUnit_Paragraph => b.extend(
            t.iter()
                .enumerate()
                .filter(|(_, c)| **c == '\n' as u16)
                .map(|(i, _)| i + 1),
        ),
        _ => {}
    }
    b.push(n);
    b.sort_unstable();
    b.dedup();
    b
}

/// Moves `pos` by `count` boundaries; returns the new position and how far it moved.
fn step(b: &[usize], pos: usize, count: i32) -> (usize, i32) {
    let (mut p, mut moved) = (pos, 0);
    while moved < count {
        let Some(x) = b.iter().find(|x| **x > p) else {
            break;
        };
        p = *x;
        moved += 1;
    }
    while moved > count {
        let Some(x) = b.iter().rev().find(|x| **x < p) else {
            break;
        };
        p = *x;
        moved -= 1;
    }
    (p, moved)
}

fn other(r: Ref<ITextRangeProvider>) -> Result<(Doc, usize, usize)> {
    let r = r.ok().map_err(|_| Error::from(E_INVALIDARG))?;
    let r: &TextRange = unsafe { r.as_impl() };
    Ok((r.doc, r.start.get(), r.end.get()))
}

impl TextRange {
    /// The document's text, layout and this range clamped to it.
    fn read<R>(
        &self,
        f: impl FnOnce(&mut App, &[u16], Option<IDWriteTextLayout>, usize, usize) -> Result<R>,
    ) -> Result<R> {
        with(|a| {
            let t = self.doc.text(a)?;
            let s = self.start.get().min(t.len());
            let e = self.end.get().min(t.len()).max(s);
            let l = self.doc.layout(a);
            f(a, &t, l, s, e)
        })
    }
}

impl ITextRangeProvider_Impl for TextRange_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        Ok(range(self.doc, self.start.get(), self.end.get()))
    }

    fn Compare(&self, r: Ref<ITextRangeProvider>) -> Result<BOOL> {
        Ok((other(r)? == (self.doc, self.start.get(), self.end.get())).into())
    }

    fn CompareEndpoints(
        &self,
        ep: TextPatternRangeEndpoint,
        r: Ref<ITextRangeProvider>,
        tep: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        let (doc, os, oe) = other(r)?;
        if doc != self.doc {
            return Err(E_INVALIDARG.into());
        }
        let a = if ep == TextPatternRangeEndpoint_Start {
            self.start.get()
        } else {
            self.end.get()
        };
        let b = if tep == TextPatternRangeEndpoint_Start {
            os
        } else {
            oe
        };
        Ok(a as i32 - b as i32)
    }

    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> Result<()> {
        self.read(|_, t, l, s, _| {
            let b = boundaries(t, l.as_ref(), unit);
            let lo = *b.iter().rev().find(|x| **x <= s).unwrap_or(&0);
            let hi = *b.iter().find(|x| **x > lo).unwrap_or(&t.len());
            self.start.set(lo);
            self.end.set(hi);
            Ok(())
        })
    }

    fn FindAttribute(
        &self,
        _id: UIA_TEXTATTRIBUTE_ID,
        _v: &VARIANT,
        _back: BOOL,
    ) -> Result<ITextRangeProvider> {
        Err(Error::empty())
    }

    fn FindText(
        &self,
        text: &BSTR,
        backward: BOOL,
        ignorecase: BOOL,
    ) -> Result<ITextRangeProvider> {
        let found = self.read(|_, t, _, s, e| {
            let hay = String::from_utf16_lossy(&t[s..e]);
            let needle = text.to_string();
            let (hay, needle) = if ignorecase.as_bool() {
                (hay.to_lowercase(), needle.to_lowercase())
            } else {
                (hay, needle)
            };
            let at = if backward.as_bool() {
                hay.rfind(&needle)
            } else {
                hay.find(&needle)
            };
            Ok(at.map(|i| {
                let off = hay[..i].encode_utf16().count();
                (s + off, s + off + needle.encode_utf16().count())
            }))
        })?;
        found
            .map(|(s, e)| range(self.doc, s, e))
            .ok_or_else(Error::empty)
    }

    fn GetAttributeValue(&self, id: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_IsReadOnlyAttributeId => VARIANT::from(matches!(self.doc, Doc::Row(_))),
            UIA_FontNameAttributeId => VARIANT::from(BSTR::from("Inrond 40")),
            UIA_FontSizeAttributeId => VARIANT::from(11.25f64),
            _ => VARIANT::from(unsafe { UiaGetReservedNotSupportedValue()? }),
        })
    }

    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let doc = self.doc;
        self.read(|a, _, l, s, e| {
            let mut out = Vec::new();
            if let Some(l) = l {
                let (ox, oy) = screen_origin(a);
                let (tx, ty) = doc.origin(a);
                let sc = a.scale as f64;
                for m in gfx::range_rects(&l, s as u32, (e - s) as u32) {
                    out.extend_from_slice(&[
                        ox + (tx + m.left) as f64 * sc,
                        oy + (ty + m.top) as f64 * sc,
                        m.width.max(1.0) as f64 * sc,
                        m.height as f64 * sc,
                    ]);
                }
            }
            Ok(safe_array_f64(&out))
        })
    }

    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        Ok(node(self.doc.id()))
    }

    fn GetText(&self, max: i32) -> Result<BSTR> {
        self.read(|_, t, _, s, e| {
            let e = if max >= 0 { e.min(s + max as usize) } else { e };
            Ok(BSTR::from_wide(&t[s..e]))
        })
    }

    fn Move(&self, unit: TextUnit, count: i32) -> Result<i32> {
        self.read(|_, t, l, s, e| {
            let b = boundaries(t, l.as_ref(), unit);
            let base = *b.iter().rev().find(|x| **x <= s).unwrap_or(&0);
            let (p, moved) = step(&b, base, count);
            self.start.set(p);
            self.end.set(if s == e {
                p
            } else {
                *b.iter().find(|x| **x > p).unwrap_or(&t.len())
            });
            Ok(moved)
        })
    }

    fn MoveEndpointByUnit(
        &self,
        ep: TextPatternRangeEndpoint,
        unit: TextUnit,
        count: i32,
    ) -> Result<i32> {
        self.read(|_, t, l, s, e| {
            let b = boundaries(t, l.as_ref(), unit);
            let (p, moved) = step(
                &b,
                if ep == TextPatternRangeEndpoint_Start {
                    s
                } else {
                    e
                },
                count,
            );
            if ep == TextPatternRangeEndpoint_Start {
                self.start.set(p);
                self.end.set(e.max(p));
            } else {
                self.end.set(p);
                self.start.set(s.min(p));
            }
            Ok(moved)
        })
    }

    fn MoveEndpointByRange(
        &self,
        ep: TextPatternRangeEndpoint,
        r: Ref<ITextRangeProvider>,
        tep: TextPatternRangeEndpoint,
    ) -> Result<()> {
        let (_, os, oe) = other(r)?;
        let p = if tep == TextPatternRangeEndpoint_Start {
            os
        } else {
            oe
        };
        if ep == TextPatternRangeEndpoint_Start {
            self.start.set(p);
            self.end.set(self.end.get().max(p));
        } else {
            self.end.set(p);
            self.start.set(self.start.get().min(p));
        }
        Ok(())
    }

    fn Select(&self) -> Result<()> {
        let doc = self.doc;
        self.read(|a, _, _, s, e| {
            doc.select(a, s, e);
            Ok(())
        })
    }

    fn AddToSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as _).into())
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as _).into())
    }

    fn ScrollIntoView(&self, _top: BOOL) -> Result<()> {
        Ok(())
    }

    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        Ok(safe_array_unknown(&[]))
    }
}

/// Raised after edits in the focused field while a client listens.
pub fn raise_composer_events() {
    unsafe {
        if let Some(Id::ThreadPart(part @ TPart::Row(_))) =
            crate::with_app(|a| focused(a)).flatten()
        {
            if UiaClientsAreListening().as_bool() {
                let _ = UiaRaiseAutomationEvent(
                    &node(Id::ThreadPart(part)),
                    UIA_Text_TextSelectionChangedEventId,
                );
            }
            return;
        }
        if UiaClientsAreListening().as_bool()
            && let Some(id) = editable()
        {
            let n = node(id);
            let _ = UiaRaiseAutomationEvent(&n, UIA_Text_TextChangedEventId);
            let _ = UiaRaiseAutomationEvent(&n, UIA_Text_TextSelectionChangedEventId);
        }
    }
}

pub fn raise_focus() {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let id = crate::with_app(|a| focused(a))
                .flatten()
                .or_else(editable)
                .unwrap_or(Id::Root);
            let _ = UiaRaiseAutomationEvent(&node(id), UIA_AutomationFocusChangedEventId);
        }
    }
}

/// The realized message rows changed (scroll, new messages, resize).
pub fn raise_rows_changed() {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let mut id = runtime_id(Id::History);
            let _ = UiaRaiseStructureChangedEvent(
                &node(Id::History),
                StructureChangeType_ChildrenInvalidated,
                id.as_mut_ptr(),
                3,
            );
        }
    }
}

/// The rail's spaces changed order: its tiles are read again.
pub fn raise_rail_changed() {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let mut id = runtime_id(Id::Rail);
            let _ = UiaRaiseStructureChangedEvent(
                &node(Id::Rail),
                StructureChangeType_ChildrenInvalidated,
                id.as_mut_ptr(),
                3,
            );
        }
    }
}

/// Who is typing changed: the indicator came, went or changed its text, and
/// is announced politely.
pub fn raise_typing_changed() {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let mut id = runtime_id(Id::Root);
            let _ = UiaRaiseStructureChangedEvent(
                &node(Id::Root),
                StructureChangeType_ChildrenInvalidated,
                id.as_mut_ptr(),
                3,
            );
            if crate::with_app(|a| a.typing_label().is_some()) == Some(true) {
                let _ = UiaRaiseAutomationEvent(&node(Id::Typing), UIA_LiveRegionChangedEventId);
            }
        }
    }
}

/// A Settings part's new text is announced, as "Copied" after a copy.
pub fn raise_settings_live(part: SPart) {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let _ =
                UiaRaiseAutomationEvent(&node(Id::Settings(part)), UIA_LiveRegionChangedEventId);
        }
    }
}

/// Row `i`'s reaction failed: its error text is announced.
pub fn raise_reaction_error(i: usize) {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let _ =
                UiaRaiseAutomationEvent(&node(Id::ReactionError(i)), UIA_LiveRegionChangedEventId);
        }
    }
}

/// The visible text field, if the current modal has one.
fn editable() -> Option<Id> {
    crate::with_app(|a| {
        if a.dialog_emoji_open() {
            return Some(Id::Pick(PPart::Search));
        }
        if a.inbox_gifs_open() {
            return Some(Id::Gif(GPart::Search));
        }
        if let Some(e) = &a.attachment_editor {
            return e
                .part_rect(EPart::Field)
                .map(|_| Id::AttachmentEditor(EPart::Field));
        }
        if let Some(e) = a.dialog.as_ref().and_then(|d| d.profile_edit.as_ref()) {
            return matches!(e.focus, DPart::Field | DPart::Number(0))
                .then_some(Id::ProfileEdit(e.focus));
        }
        if let Some(f) = a.dialog.as_ref().and_then(|d| d.forwarding.as_ref()) {
            return crate::forward::field(f.focus).then_some(Id::ForwardDialog(f.focus));
        }
        Some(
            match (
                a.dialog.as_ref().map(|d| d.kind),
                a.signin.is_some(),
                a.picker.is_some(),
                a.gifs.as_ref().is_some_and(|p| p.search.focused),
                a.thread.as_ref().is_some_and(|t| t.composer.focused),
            ) {
                (
                    Some(
                        Kind::StartDirect
                        | Kind::Browse
                        | Kind::JoinInvite
                        | Kind::CreateSpace
                        | Kind::CreateChannel
                        | Kind::Category
                        | Kind::InvitePeople
                        | Kind::TypingStatus
                        | Kind::InboxReply,
                    ),
                    _,
                    _,
                    _,
                    _,
                ) => Id::Dialog(DPart::Field),
                (_, true, _, _, _) => Id::Sign(Part::Field),
                (_, _, true, _, _) => Id::Pick(PPart::Search),
                (_, _, _, true, _) => Id::Gif(GPart::Search),
                (_, _, _, _, true) => Id::ThreadPart(TPart::Field),
                _ => Id::Composer,
            },
        )
    })
    .flatten()
}

/// The sign-in screen appeared, changed step or closed: the tree under the
/// root changed, and its message (an assertive live region) is announced.
pub fn raise_screen_changed() {
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let mut id = runtime_id(Id::Root);
            let _ = UiaRaiseStructureChangedEvent(
                &node(Id::Root),
                StructureChangeType_ChildrenInvalidated,
                id.as_mut_ptr(),
                3,
            );
            if crate::with_app(|a| a.signin.as_ref().and_then(|s| s.message()).is_some())
                == Some(true)
            {
                let _ = UiaRaiseAutomationEvent(
                    &node(Id::Sign(Part::Message)),
                    UIA_LiveRegionChangedEventId,
                );
            }
        }
    }
}

/// The tooltip for the control under (`x`, `y`), in client DIPs, and that
/// control's rectangle: icon-only controls show their name as egui's
/// `on_hover_text` does; a space's rail tile shows only its name, and the
/// update dock its help. Overlays and the cards come before what they
/// cover.
pub fn tip_at(a: &App, x: f32, y: f32) -> Option<(String, (f32, f32, f32, f32))> {
    let inside = |id: Id| {
        let (l, t, w, h) = node_rect(a, id);
        x >= l && x < l + w && y >= t && y < t + h
    };
    let mut top = children(a, Id::Root);
    if let Some(p) = a.pane_at(x, y).filter(|p| top.contains(&Id::Resize(*p))) {
        return Some((crate::panes::HELP.into(), a.pane_rect(p)?));
    }
    let cards = top
        .iter()
        .take_while(|id| {
            matches!(id, Id::Suggest | Id::Profile | Id::Narrow(_))
                || **id == Id::Members && !a.members_tiled()
                || **id == Id::Picker && a.profile_emoji_open()
        })
        .count();
    top[cards..].reverse();
    let mut id = top.into_iter().find(|c| inside(*c))?;
    // A thread toolbar can overlap the preceding row's rectangle.
    if id == Id::Thread
        && let Some(part @ TPart::Tool(..)) = a.thread_hit(x, y)
    {
        id = Id::ThreadPart(part);
    }
    while let Some(c) = children(a, id).into_iter().find(|c| inside(*c)) {
        id = c;
    }
    let text = match id {
        Id::Space(i) => a.c.spaces.get(i)?.name.clone(),
        Id::UpdateDock => a.update_dock_help(),
        // What it opens, or Do Not Disturb's end while it is on, as web's
        // tooltip; not over its own open menu.
        Id::Me if a.account_menu.is_none() => a.me_tip(),
        Id::Audio(b) => a.foot_button_name(b),
        Id::Settings(SPart::CopyVersion) => {
            caper_client::updates::InstalledVersion::current().details?
        }
        // A dialog's ×; Message history's Close is a labelled button.
        Id::Dialog(DPart::Close) if a.dialog.as_ref().is_some_and(|d| d.kind != Kind::History) => {
            name(a, id)
        }
        // An inline video's icon buttons; its seek bar, time and volume
        // say what they are.
        Id::Video(c)
            if matches!(
                c.part,
                crate::video::Part::Play
                    | crate::video::Part::Mute
                    | crate::video::Part::Expand
                    | crate::video::Part::Link
            ) =>
        {
            name(a, id)
        }
        Id::Invite(
            crate::invites::Spot::Space(_)
            | crate::invites::Spot::Create
            | crate::invites::Spot::Join
            | crate::invites::Spot::NewChannel
            | crate::invites::Spot::NewCategory
            | crate::invites::Spot::CategoryChannel(_)
            | crate::invites::Spot::CategoryEdit(_),
        )
        | Id::NewDirect
        | Id::DirectOptions(_)
        | Id::SpaceOptions
        | Id::ChannelOptions(_)
        | Id::Inbox(_)
        | Id::Gear
        | Id::MembersToggle
        | Id::SearchButton
        | Id::PinsButton
        | Id::GroupButton
        | Id::CallButton
        | Id::Ring(_)
        | Id::Pins(PinPart::Close)
        | Id::Narrow(_)
        | Id::MemberSearch(SPartM::Open | SPartM::Close)
        | Id::ReplyCancel
        | Id::Tool(..)
        | Id::Control(_, Action::Add)
        | Id::Voice(
            crate::call::VPart::Join(_)
            | crate::call::VPart::Mute
            | crate::call::VPart::Deafen
            | crate::call::VPart::Leave
            | crate::call::VPart::Dismiss
            | crate::call::VPart::Share,
        )
        | Id::Rec(
            crate::recording::RPart::Discard
            | crate::recording::RPart::Stop
            | crate::recording::RPart::Send
            | crate::recording::RPart::Play
            | crate::recording::RPart::Resume,
        )
        | Id::Settings(SPart::Close)
        | Id::ProfileEdit(DPart::Close)
        | Id::ForwardDialog(DPart::Close)
        | Id::BoxPart(
            crate::uploads::Part::Play(_)
            | crate::uploads::Part::Format(_)
            | crate::uploads::Part::Attach
            | crate::uploads::Part::Gif
            | crate::uploads::Part::Emoji
            | crate::uploads::Part::Schedule
            | crate::uploads::Part::Mic
            | crate::uploads::Part::RemovePreview
            | crate::uploads::Part::Spoiler(_)
            | crate::uploads::Part::Remove(_)
            | crate::uploads::Part::Retry(_),
        )
        | Id::ThreadPart(
            TPart::Close
            | TPart::Sub
            | TPart::Add(_)
            | TPart::Tool(..)
            | TPart::Upload(_)
            | TPart::Format(_)
            | TPart::Attach
            | TPart::Gif
            | TPart::Emoji
            | TPart::RemovePreview
            | TPart::CancelReply
            | TPart::ReplyItem(_)
            | TPart::Send,
        )
        | Id::ProfilePart(
            CPart::Close
            | CPart::Open
            | CPart::More
            | CPart::Send
            | CPart::Attach
            | CPart::Emoji
            | CPart::Mic
            | CPart::Stop
            | CPart::DiscardRecording
            | CPart::File(_)
            | CPart::Remove(_)
            | CPart::Spoiler(_)
            | CPart::RetryFile(_)
            | CPart::DiscardSend
            | CPart::PreviousFiles
            | CPart::NextFiles,
        )
        | Id::Pick(PPart::Close | PPart::Category(_) | PPart::Emoji(_))
        | Id::Gif(GPart::Close)
        | Id::MenuClose
        | Id::Sign(Part::Clicker)
        | Id::Viewer(
            MPart::Link
            | MPart::Copy
            | MPart::Save
            | MPart::Open
            | MPart::Close
            | MPart::Previous
            | MPart::Next
            | MPart::Play
            | MPart::Mute,
        )
        | Id::AttachmentEditor(
            EPart::View
            | EPart::Crop
            | EPart::Rotate
            | EPart::Draw
            | EPart::Erase
            | EPart::Text
            | EPart::Undo
            | EPart::Redo
            | EPart::Reset
            | EPart::Color(_)
            | EPart::Smaller
            | EPart::Larger
            | EPart::CustomColor
            | EPart::Spoiler
            | EPart::Remove,
        ) => name(a, id),
        // The scheduled list's icon-only Edit and Delete.
        Id::Scheduled(k) if crate::schedule::is_list_icon(k) => name(a, id),
        // A message's time names its full date, as web's tooltip.
        Id::History | Id::Row(_) | Id::Thread | Id::ThreadPart(TPart::Row(_)) => {
            return a.time_tip(x, y);
        }
        _ => return None,
    };
    (!text.is_empty()).then(|| (text, node_rect(a, id)))
}
