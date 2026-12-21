//! Popups over the conversation, each on its own composition surface: the
//! message menu that the hover toolbar's "More" opens, and the modal dialogs
//! for editing and deleting a message and for its history (`versions`). They look and behave like the egui
//! client's: the same items in the same order, the same titles, notes,
//! buttons and errors.
use crate::composer::{Composer, LINE};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::theme::*;
use caper_client::model as core;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;

/// (x, y, width, height) in client DIPs.
pub type Rect = (f32, f32, f32, f32);

pub(crate) fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

pub(crate) fn layout(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    width: f32,
) -> Result<IDWriteTextLayout> {
    let l = g.layout(&gfx::wide(text), format, width)?;
    crate::emoji::apply(&l, text, 14.0, 1.0)?;
    Ok(l)
}

pub(crate) fn height(l: &IDWriteTextLayout) -> f32 {
    gfx::metrics(l).height
}

pub(crate) fn width(l: &IDWriteTextLayout) -> f32 {
    gfx::metrics(l).widthIncludingTrailingWhitespace
}

// ---------------------------------------------------------------------------
// The message menu.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    /// A right-click while message text is selected, first as in egui.
    CopySelection,
    /// A right-click on a link: its own menu.
    OpenLink,
    CopyLink,
    /// A right-click on an image or video: its own menu. Copy image keeps the
    /// menu open and shows "Copying…" until it lands; SaveMedia opens the
    /// native Save dialog to download directly.
    CopyImage,
    CopyingImage,
    SaveMedia,
    CopyImageLink,
    CopyMediaLink,
    OpenImage,
    OpenMedia,
    Reply,
    Thread,
    Forward,
    Edit,
    History,
    Pin,
    Unpin,
    /// "Saving…" while a pin change is in flight; not clickable.
    PinSaving,
    ViewReactions,
    CopyText,
    /// The message's link (`caper.chat/m/<channel>/<message>`).
    CopyMessageLink,
    /// Moves the read position to just before this message.
    MarkUnread,
    /// Block or unblock the message's author.
    Block,
    Unblock,
    /// Composer attach menu items (`+`).
    AttachFile,
    AttachVoiceNote,
    ScheduleMessage,
    /// Voice note playback speed selector (`index` into `PLAYBACK_SPEEDS`, `selected`).
    VoiceSpeed(usize, bool),
    Delete,
}

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Self::CopySelection => "Copy selected text",
            Self::OpenLink => "Open link",
            Self::CopyLink => "Copy link",
            Self::CopyImage => "Copy image",
            Self::CopyingImage => "Copying\u{2026}",
            Self::SaveMedia => "Download",
            Self::CopyImageLink => "Copy image link",
            Self::CopyMediaLink => "Copy media link",
            Self::OpenImage => "Open image in browser",
            Self::OpenMedia => "Open in browser",
            Self::Reply => "Reply",
            Self::Thread => "Reply in thread",
            Self::Forward => "Forward",
            Self::Edit => "Edit message",
            Self::History => "Message history",
            Self::Pin => "Pin message",
            Self::Unpin => "Unpin message",
            Self::PinSaving => "Saving\u{2026}",
            Self::ViewReactions => "View reactions",
            Self::CopyText => "Copy text",
            Self::CopyMessageLink => "Copy link",
            Self::MarkUnread => "Mark unread",
            Self::Block => "Block user",
            Self::Unblock => "Unblock user",
            Self::AttachFile => "Upload a file",
            Self::AttachVoiceNote => "Voice note",
            Self::ScheduleMessage => "Schedule message",
            Self::VoiceSpeed(i, _) => caper_client::player::speed_label(
                caper_client::player::PLAYBACK_SPEEDS
                    .get(i)
                    .copied()
                    .unwrap_or(1.0),
            ),
            Self::Delete => "Delete message",
        }
    }

    pub fn enabled(self) -> bool {
        !matches!(self, Self::PinSaving | Self::CopyingImage)
    }

    fn icon(self) -> Option<Icon> {
        Some(match self {
            Self::CopySelection | Self::CopyLink | Self::CopyImage | Self::CopyingImage => {
                Icon::Copy
            }
            Self::SaveMedia => Icon::Download,
            Self::CopyImageLink | Self::CopyMediaLink => Icon::Link,
            Self::OpenLink | Self::OpenImage | Self::OpenMedia => Icon::ExternalLink,
            Self::Reply => Icon::Reply,
            Self::Thread => Icon::Thread,
            Self::Forward => Icon::Forward,
            Self::Edit => Icon::Pencil,
            Self::History => Icon::History,
            Self::Pin | Self::PinSaving => Icon::Pin,
            Self::Unpin => Icon::PinOff,
            Self::ViewReactions => Icon::Users,
            Self::CopyText => Icon::Copy,
            Self::CopyMessageLink => Icon::Link,
            Self::MarkUnread => Icon::EyeOff,
            Self::Block | Self::Unblock => Icon::Ban,
            Self::AttachFile => Icon::FileText,
            Self::AttachVoiceNote => Icon::AudioLines,
            Self::ScheduleMessage => Icon::Clock,
            Self::VoiceSpeed(_, true) => Icon::Check,
            Self::VoiceSpeed(_, false) => return None,
            Self::Delete => Icon::Trash,
        })
    }
}

/// egui's popup: 244 DIPs of content inside a 6-DIP margin, a 30-DIP
/// "Message actions" heading with its close button, then 36-DIP items.
const MENU_PAD: f32 = 6.0;
const MENU_W: f32 = 244.0 + 2.0 * MENU_PAD;
const MENU_HEAD: f32 = 30.0 + 4.0;
const ITEM_H: f32 = 36.0;
/// An image menu's copy status, a muted line under the items.
const STATUS_H: f32 = 28.0;

/// The actions menu of message `row`, at (x, y) in client DIPs.
pub struct Menu {
    pub row: usize,
    pub id: String,
    pub items: Vec<Item>,
    /// "Message actions", or "Link" for a link's menu.
    pub title: &'static str,
    /// Opened on a thread reply: `row` is the thread pane's.
    pub in_thread: bool,
    /// What Copy selected text and the link items act on.
    pub selection: Vec<u16>,
    pub link: String,
    /// The image an image menu acts on, its copy in flight, and the copy's
    /// status line under the items.
    pub image: Option<core::Attachment>,
    pub(crate) copying: Option<std::sync::mpsc::Receiver<crate::viewer::CopyResult>>,
    pub status: Option<String>,
    pub x: f32,
    pub y: f32,
    pub hover: Option<usize>,
    pub close_hover: bool,
}

impl Menu {
    pub fn size(&self) -> (f32, f32) {
        let status = if self.status.is_some() { STATUS_H } else { 0.0 };
        (
            MENU_W,
            2.0 * MENU_PAD + MENU_HEAD + ITEM_H * self.items.len() as f32 + status,
        )
    }

    /// Opens below (x, bottom) right-aligned to x, or above `top` when it
    /// would leave the window.
    pub fn new(
        row: usize,
        id: String,
        items: Vec<Item>,
        right: f32,
        top: f32,
        bottom: f32,
        window_h: f32,
    ) -> Self {
        let mut m = Self {
            row,
            id,
            items,
            title: "Message actions",
            in_thread: false,
            selection: Vec::new(),
            link: String::new(),
            image: None,
            copying: None,
            status: None,
            x: 0.0,
            y: 0.0,
            hover: None,
            close_hover: false,
        };
        let (w, h) = m.size();
        m.x = (right - w).max(4.0);
        m.y = if bottom + 4.0 + h > window_h - 4.0 {
            (top - 4.0 - h).max(4.0)
        } else {
            bottom + 4.0
        };
        m
    }

    /// Moves it to a right-click at (x, y): its top-left at the pointer,
    /// flipped left or up where it would leave the window.
    pub fn place_at(&mut self, x: f32, y: f32, window_w: f32, window_h: f32) {
        let (w, h) = self.size();
        self.x = (if x + w > window_w - 4.0 { x - w } else { x }).max(4.0);
        self.y = (if y + h > window_h - 4.0 { y - h } else { y }).max(4.0);
    }

    pub fn rect(&self) -> Rect {
        let (w, h) = self.size();
        (self.x, self.y, w, h)
    }

    pub fn close_rect(&self) -> Rect {
        (
            self.x + MENU_W - MENU_PAD - 24.0,
            self.y + MENU_PAD + 3.0,
            24.0,
            24.0,
        )
    }

    pub fn item_rect(&self, k: usize) -> Rect {
        (
            self.x + MENU_PAD,
            self.y + MENU_PAD + MENU_HEAD + ITEM_H * k as f32,
            MENU_W - 2.0 * MENU_PAD,
            ITEM_H,
        )
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.items.len()).find(|&k| contains(self.item_rect(k), x, y))
    }

    /// Draws the menu with its top-left at the surface origin.
    pub fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let (w, h) = self.size();
        unsafe {
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            let body = rect(0.0, 0.0, w, h);
            fill_round(dc, body, RADIUS_POPOVER, &g.brushes.surface);
            stroke_round(dc, body, RADIUS_POPOVER, &g.brushes.border);
            let title = g.layout(&gfx::wide(self.title), &g.formats.menu_title, 1e6)?;
            crate::text::draw(
                dc,
                &title,
                MENU_PAD,
                MENU_PAD + (30.0 - height(&title)) / 2.0,
                &g.brushes.text,
            );
            let (cx, cy, cw, ch) = self.close_rect();
            let (cx, cy) = (cx - self.x, cy - self.y);
            if self.close_hover {
                fill_round(dc, rect(cx, cy, cx + cw, cy + ch), RADIUS, &g.brushes.hover);
            }
            crate::icon_motion::draw(
                dc,
                Icon::Close,
                rect(cx + 3.0, cy + 3.0, cx + cw - 3.0, cy + ch - 3.0),
                if self.close_hover {
                    crate::theme::text()
                } else {
                    crate::theme::text_muted()
                },
                1.0,
                (
                    crate::icon_motion::Surface::Overlay,
                    crate::icon_motion::Kind::Close,
                    0,
                ),
                self.close_hover,
            );
            for (k, item) in self.items.iter().enumerate() {
                let (ix, iy, iw, ih) = self.item_rect(k);
                let (ix, iy) = (ix - self.x, iy - self.y);
                if self.hover == Some(k) && item.enabled() {
                    fill_round(
                        dc,
                        rect(ix, iy, ix + iw, iy + ih),
                        RADIUS_ITEM,
                        &g.brushes.border,
                    );
                }
                let (color, alpha) = match item {
                    _ if !item.enabled() => (crate::theme::text(), 0.5),
                    Item::Delete | Item::Block => (crate::theme::error(), 1.0),
                    _ => (crate::theme::text(), 1.0),
                };
                let cy = iy + ih / 2.0;
                if let Some(icon) = item.icon() {
                    let icon_color = match item {
                        Item::VoiceSpeed(_, true) => crate::theme::terracotta(),
                        _ => color,
                    };
                    icons::draw(
                        dc,
                        icon,
                        rect(ix + 8.0, cy - 8.0, ix + 24.0, cy + 8.0),
                        icon_color,
                        alpha,
                    );
                }
                let l = layout(g, item.label(), &g.formats.menu_item, iw - 40.0)?;
                let brush = g.solid(color)?;
                brush.SetOpacity(alpha);
                crate::text::draw(dc, &l, ix + 32.0, cy - height(&l) / 2.0, &brush);
                brush.SetOpacity(1.0);
            }
            if let Some(status) = &self.status {
                let top = MENU_PAD + MENU_HEAD + ITEM_H * self.items.len() as f32;
                let l = layout(
                    g,
                    status,
                    &g.formats.menu_item,
                    MENU_W - 2.0 * MENU_PAD - 16.0,
                )?;
                crate::text::draw(
                    dc,
                    &l,
                    MENU_PAD + 8.0,
                    top + (STATUS_H - height(&l)) / 2.0,
                    &g.brushes.muted,
                );
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Dialogs.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Delete,
    /// Message history: its retained versions, compared word by word.
    History,
    /// "New direct message": an exact username, found, then opened.
    StartDirect,
    /// "Block {name}?", confirming a block.
    Block,
    /// "Leave {space}?" and "Leave #{channel}?", from their menus.
    LeaveSpace,
    LeaveChannel,
    /// Browse channels: the open space's channels under a search.
    Browse,
    /// Join with invite link: a pasted link, then its space's preview.
    JoinInvite,
    /// "You\u{2019}re invited!" to a space, or a private channel's
    /// invitation: Decline or Accept invitation.
    Invitation,
    /// "Create a space" and "Create a channel": a name, and a
    /// channel's privacy.
    CreateSpace,
    CreateChannel,
    /// "Create a category" and "Edit category" (`categories`): a name and
    /// an optional emoji; editing offers Delete category.
    Category,
    /// "Add emoji" (`space_emoji`): a picture, its name and its space.
    AddEmoji,
    /// "Invite people to {space}": its invite link and invitations.
    InvitePeople,
    /// The update review (`updates`): what's new and Restart to update.
    Update,
    /// Your private name and picture draft.
    Profile,
    Reactions,
    Forward,
    ForwardConversation,
    /// "Welcome to Caper": the one-time offer to join the official Caper
    /// space (`official`).
    Official,
    /// Schedule message's menu and its custom time, and the questions
    /// before deleting a scheduled message or sending it now (`schedule`).
    Schedule,
    /// Space roles, a member's roles, the audit log or a channel's
    /// permissions (`roles`).
    Roles,
    /// Settings' Typing status (`typing_settings`).
    TypingStatus,
    /// An inbox row's Reply and React (`inbox_reply`).
    InboxReply,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Title,
    Note,
    Field,
    Error,
    /// "Discard draft and load latest", after an edit failed.
    Reload,
    Cancel,
    Primary,
    /// The history's parts: its Close button; a comparison column
    /// (`versions::Dialog::column`); "View previous versions" and the
    /// earlier version `k` to compare; the hint that an older page is
    /// needed; "Loading versions…"; Retry; "Load older versions".
    Close,
    Column(u8),
    Choose,
    Version(usize),
    Hint,
    Loading,
    Retry,
    Older,
    /// The New DM field's suggested person `k`.
    Suggest(usize),
    /// Browse's shown channel `k`.
    Channel(usize),
    /// The invite link's space, who invited you and what joining opens.
    Preview,
    /// A field's label above it, Create a channel's guidance, and its
    /// Private channel switch.
    Label,
    Guide,
    Toggle,
    /// Invite people's section headings and lines (`invite_people`'s
    /// numbers), the read-only link with Copy and More invite options,
    /// that menu's items, and pending invitation `k` with its Cancel
    /// invite.
    Heading(u8),
    Line(u8),
    Link,
    Copy,
    More,
    LinkAction(u8),
    Invitee(usize),
    CancelInvite(usize),
    /// Custom links (`custom_links`): its disclosure button, the
    /// Expire after and Max uses fields, Expire after's units, Opens in
    /// and its choices, Create link, and live link `k` with its Copy and
    /// Deactivate.
    Custom,
    Number(u8),
    Unit(u8),
    Landing,
    LandingChoice(usize),
    CreateLink,
    LinkRow(usize),
    LinkCopy(usize),
    LinkRevoke(usize),
    /// Manage space and Channel settings (`space_settings`): Save name,
    /// member `k`, and the save bar's text, Reset and Save changes; and
    /// Browse's Manage on shown channel `k`.
    SaveName,
    /// Manage space's vanity link: its Save or Change, Copy and Turn off
    /// (`space_settings::VANITY_*`), and its heading, guidance, the link's
    /// host before the name, and why it failed. Its Join messages section
    /// uses them too (`space_settings::JOIN_*`): the Post in picker and its
    /// choices, and its heading, guidance and error.
    Vanity(u8),
    VanityText(u8),
    Member(usize),
    Unsaved,
    Reset,
    SaveChanges,
    ManageRow(usize),
    /// Member `k`'s Remove.
    RemoveMember(usize),
    /// The danger zone's Delete space or Delete channel.
    DeleteOpen,
    /// The update review's "Version 2026.11.19.3", which opens its commit.
    Release,
    /// "See what changed on GitHub" under a review without highlights.
    Changes,
    Profile(crate::profile::editor::Control),
    ReactorTab(usize),
    ReactorPerson(usize),
    Forward(crate::forward::Control),
    /// The category dialog's emoji button and its chosen emoji (Remove);
    /// Create a channel's and Channel settings' Category label and choice
    /// `k` (0 is No category).
    Emoji,
    EmojiRemove,
    CategoryLabel,
    CategoryChoice(usize),
    /// Add emoji's parts and Manage space's Emoji section (`space_emoji`'s
    /// slots).
    EmojiForm(u8),
    SpaceEmoji(u16),
    /// Manage space's Space icon (`space_icon`).
    SpaceIcon(u8),
    /// Schedule message's and the scheduled list's own parts
    /// (`schedule`'s slots).
    Schedule(u16),
    /// The roles card's parts, and Space settings' and Channel settings'
    /// openers for it (`roles`' slots).
    Roles(u16),
    /// Typing status's chosen emoji `k`, which removes it.
    TypingEmoji(u8),
    /// Hybrid search dialog controls (scope, sort, `has:` filters, Load more).
    SearchControl(u8),
}

impl Part {
    /// A stable number per part, for UI Automation's runtime ids.
    pub fn index(self) -> usize {
        match self {
            Self::Title => 0,
            Self::Note => 1,
            Self::Field => 2,
            Self::Error => 3,
            Self::Reload => 4,
            Self::Cancel => 5,
            Self::Primary => 6,
            Self::Close => 7,
            Self::Choose => 8,
            Self::Hint => 9,
            Self::Loading => 10,
            Self::Retry => 11,
            Self::Older => 12,
            Self::Preview => 13,
            Self::Label => 14,
            Self::Guide => 15,
            Self::Toggle => 16,
            Self::Column(k) => 16 + k as usize,
            Self::Version(k) => 32 + k,
            Self::Suggest(k) => 10_000 + k,
            Self::Channel(k) => 20_000 + k,
            Self::Heading(k) => 30_000 + k as usize,
            Self::Line(k) => 30_100 + k as usize,
            Self::Link => 30_200,
            Self::Copy => 30_201,
            Self::More => 30_202,
            Self::LinkAction(k) => 30_300 + k as usize,
            Self::Invitee(k) => 40_000 + k,
            Self::CancelInvite(k) => 50_000 + k,
            Self::Landing => 30_203,
            Self::CreateLink => 30_204,
            Self::Custom => 30_205,
            Self::Number(k) => 30_400 + k as usize,
            Self::Unit(k) => 30_500 + k as usize,
            Self::LandingChoice(k) => 60_000 + k,
            Self::LinkRow(k) => 70_000 + k,
            Self::LinkCopy(k) => 80_000 + k,
            Self::LinkRevoke(k) => 90_000 + k,
            Self::SaveName => 30_206,
            Self::Vanity(k) => 30_600 + k as usize,
            // Clear of `Vanity`'s range, which Join messages' choices fill.
            Self::VanityText(k) => 31_000 + k as usize,
            Self::Unsaved => 30_207,
            Self::Reset => 30_208,
            Self::SaveChanges => 30_209,
            Self::Member(k) => 100_000 + k,
            Self::ManageRow(k) => 110_000 + k,
            Self::RemoveMember(k) => 120_000 + k,
            Self::DeleteOpen => 30_210,
            Self::Release => 30_211,
            Self::Changes => 30_212,
            Self::Profile(control) => 130_000 + control.index(),
            Self::ReactorTab(k) => 140_000 + k,
            Self::ReactorPerson(k) => 150_000 + k,
            // Forward controls have their own multi-component UIA identities.
            Self::Forward(_) => 160_000,
            Self::Emoji => 30_213,
            Self::EmojiRemove => 30_214,
            Self::CategoryLabel => 30_215,
            Self::CategoryChoice(k) => 170_000 + k,
            Self::Schedule(k) => 180_000 + k as usize,
            Self::EmojiForm(k) => 250_000 + k as usize,
            Self::SpaceEmoji(k) => 260_000 + k as usize,
            Self::SpaceIcon(k) => 270_000 + k as usize,
            Self::Roles(k) => 300_000 + k as usize,
            Self::TypingEmoji(k) => 310_000 + k as usize,
            Self::SearchControl(k) => 320_000 + k as usize,
        }
    }

    /// Whether the part scrolls with the history's or Invite people's
    /// body (all but its head).
    pub(crate) fn in_body(self) -> bool {
        !matches!(
            self,
            Self::Title
                | Self::Note
                | Self::Close
                | Self::Unsaved
                | Self::Reset
                | Self::SaveChanges
        )
    }
}

pub(crate) const CARD_PAD: f32 = 24.0;
const BUTTON_H: f32 = 36.0;
pub(crate) const FIELD_PAD_X: f32 = 10.0;
const FIELD_PAD_Y: f32 = 8.0;
pub(crate) const DIRECT_FIELD_H: f32 = 42.0;
/// New message's `Part::LinkAction`s.
pub const OPEN_GROUP: u8 = 1;
pub const NEW_GROUP: u8 = 2;
/// A suggested person's row, and the highlighted row's fill (egui's).
const SUGGEST_H: f32 = 44.0;
/// New message's To field: each person is a 28-DIP pill inside the box,
/// 7 DIPs in from its edge (one row keeps the 42-DIP field), 6 apart: a
/// 20-DIP avatar 4 DIPs in, the name, and a 20-DIP × 4 DIPs from the end.
const PILL_H: f32 = 28.0;
const PILL_GAP: f32 = 6.0;
const PILL_INSET: f32 = (DIRECT_FIELD_H - PILL_H) / 2.0;
const PILL_PAD: f32 = 4.0;
const PILL_FACE: f32 = 20.0;
const PILL_X: f32 = 20.0;
/// A pill's width beyond its name: pads, avatar and the gaps around it, ×.
const PILL_CHROME: f32 = PILL_PAD + PILL_FACE + 6.0 + 2.0 + PILL_X + PILL_PAD;
/// The narrowest the text input gets after the pills before it wraps.
const PILL_INPUT_MIN: f32 = 140.0;
/// At most 9 pills: a group holds 10 people with you.
pub const MAX_PILLS: usize = caper_client::model::GROUP_MEMBER_LIMIT - 1;

/// What a Leave dialog leaves: a space, or one of its channels; its name,
/// and whether leaving loses access (a private channel you don't own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leave {
    pub space: String,
    pub channel: Option<String>,
    pub name: String,
    pub private: bool,
}

pub struct Dialog {
    pub kind: Kind,
    /// The message as it was when the dialog opened (an edit's original);
    /// None for the New DM dialog.
    pub message: Option<Box<core::Message>>,
    /// The edit's draft.
    pub field: Composer,
    pub busy: bool,
    pub error: Option<String>,
    /// The request whose reply this dialog waits for.
    pub request: u64,
    pub hover: Option<Part>,
    pub pressed: Option<Part>,
    /// The update review's version link, then its changes link: how far
    /// each hover has come (0 to 1, before easing), toward which end, and
    /// when it last stepped.
    pub release_glow: [std::cell::Cell<(f32, bool, std::time::Instant)>; 2],
    /// Create a channel's Private channel switch.
    pub slides: crate::settings::Slides<()>,
    /// Client DIP origin of the field's text, before it scrolls.
    pub field_origin: (f32, f32),
    /// The history's versions, while `kind` is History.
    pub history: Option<Box<crate::versions::Versions>>,
    /// How far the history's body is scrolled, and where it shows.
    pub scroll: f32,
    pub body: Rect,
    /// The username the field's text was last checked as, whether the
    /// conversation is opening, and (New message) whether the running
    /// lookup's person opens the conversation once added (the primary
    /// button resolved a typed username) rather than only becoming a pill.
    pub resolved: String,
    pub creating: bool,
    pub then_open: bool,
    /// New message's people, the pills in its To field, and the group
    /// with exactly them, offered before starting another (its ID and
    /// title).
    pub chosen: Vec<core::Person>,
    pub existing: Option<(String, String)>,
    /// The newest pill's person and when it arrived, while its entrance
    /// runs.
    pub arrival: Option<(String, std::time::Instant)>,
    /// Your account, whom New message never suggests and doesn't count
    /// among the people a conversation is with.
    pub me: Option<String>,
    /// The New DM field's people suggestions (egui's `people_field`): the
    /// rows for the typed text, the highlighted one, and whether Escape or
    /// a choice hid them until the text changes.
    pub suggestions: Vec<core::Person>,
    pub selected: usize,
    pub hidden: bool,
    /// Whom the Block dialog blocks, and the request it declines.
    pub block: Option<(core::BlockedAccount, Option<String>)>,
    /// What the Leave dialog leaves.
    pub leave: Option<Leave>,
    /// What Browse channels lists.
    pub browse: Option<Box<crate::browse::Browse>>,
    /// The invite link's preview, once the pasted link checked out.
    pub invite: Option<Box<caper_client::invites::InvitePreview>>,
    /// The invitation answered, and whether Decline was the answer.
    pub invitation: Option<Box<crate::live::Invitation>>,
    pub declining: bool,
    /// Create a channel's privacy, and the space it is created in.
    pub private: bool,
    pub space_name: String,
    /// Invite people's space, links and invitations.
    pub inviting: Option<Box<crate::invite_people::InvitePeople>>,
    /// The update reviewed, whether restarting would end a call, and the
    /// body's lines as laid out (cut to the window).
    pub update: Option<Box<caper_client::updates::Available>>,
    pub in_call: bool,
    pub update_shown: Vec<(crate::updates::Line, String)>,
    /// The review's selected text, from anchor to focus as (line, UTF-16
    /// offset), and whether a drag is extending it.
    pub notes_sel: Option<((u8, u32), (u8, u32))>,
    pub notes_drag: bool,
    pub profile_edit: Option<Box<crate::profile::editor::Editor>>,
    pub reactors: Option<Box<crate::reactors::View>>,
    pub forwarding: Option<Box<crate::forward::Forward>>,
    /// Schedule message's or the scheduled list's state.
    pub schedule: Option<Box<crate::schedule::View>>,
    /// The roles card's state (`Kind::Roles`).
    pub roles: Option<Box<crate::roles::View>>,
    /// The category dialog's draft.
    pub category: Option<Box<crate::categories::Draft>>,
    /// Add emoji's draft beyond its name.
    pub add_emoji: Option<Box<crate::space_emoji::Form>>,
    /// Create a channel's and Channel settings' categories to choose from
    /// (id, title), and the one chosen.
    pub categories: Vec<(String, String)>,
    pub category_choice: Option<String>,
    /// The official Caper space offered (`Kind::Official`).
    pub official: Option<Box<core::OfficialSpace>>,
    /// Typing status's draft beyond its word (`Kind::TypingStatus`).
    pub typing: Option<Box<crate::typing_settings::Draft>>,
    /// The inbox reply's row as shown (`Kind::InboxReply`).
    pub inbox: Option<Box<crate::inbox_reply::View>>,
    /// A confirmation's keyboard focus, Cancel or its action: Cancel
    /// first, as web's dialog autofocuses it.
    pub button: Option<Part>,
    pub(crate) parts: Vec<(Part, Rect)>,
    pub(crate) card: Rect,
    /// The card's top as first laid out for this window size, so async errors,
    /// save bars, and expanding sections grow downward without shifting controls
    /// above them.
    pub(crate) top: Option<(f32, f32, f32)>,
    /// The error's room and the Cancel and primary buttons' widths as last
    /// laid out while idle. A request in flight keeps them, so its cleared
    /// error and shorter label ("Accepting…") don't move the buttons, and
    /// the same error coming back doesn't move them either.
    steady: (f32, f32, f32),
}

/// Places a content-sized dialog vertically without shifting its top edge when
/// height changes at the same window size (only nudging upward if the taller
/// card would otherwise cross the bottom margin).
pub(crate) fn stable_top(
    slot: &mut Option<(f32, f32, f32)>,
    w: f32,
    h: f32,
    card_h: f32,
    margin: f32,
) -> f32 {
    let cy = match *slot {
        Some((tw, th, top)) if tw == w && th == h => {
            top.min((h - card_h - margin).max(margin)).round()
        }
        _ => ((h - card_h) / 2.0).max(margin).round(),
    };
    *slot = Some((w, h, cy));
    cy
}

impl Dialog {
    pub fn delete(message: core::Message) -> Self {
        Self::new(Kind::Delete, Some(message), Composer::default())
    }

    pub fn start_direct() -> Self {
        let field = Composer {
            focused: true,
            caret_on: true,
            ..Default::default()
        };
        Self::new(Kind::StartDirect, None, field)
    }

    pub fn block(account: core::BlockedAccount, request: Option<String>) -> Self {
        let mut d = Self::new(Kind::Block, None, Composer::default());
        d.block = Some((account, request));
        d
    }

    pub fn leave(leave: Leave) -> Self {
        let kind = if leave.channel.is_some() {
            Kind::LeaveChannel
        } else {
            Kind::LeaveSpace
        };
        let mut d = Self::new(kind, None, Composer::default());
        d.leave = Some(leave);
        d
    }

    pub(crate) fn new(kind: Kind, message: Option<core::Message>, field: Composer) -> Self {
        Self {
            kind,
            message: message.map(Box::new),
            field,
            busy: false,
            error: None,
            request: 0,
            hover: None,
            pressed: None,
            release_glow: std::array::from_fn(|_| {
                std::cell::Cell::new((0.0, false, std::time::Instant::now()))
            }),
            slides: Default::default(),
            field_origin: (0.0, 0.0),
            history: None,
            scroll: 0.0,
            body: (0.0, 0.0, 0.0, 0.0),
            resolved: String::new(),
            creating: false,
            then_open: false,
            chosen: Vec::new(),
            existing: None,
            arrival: None,
            me: None,
            suggestions: Vec::new(),
            selected: 0,
            hidden: false,
            block: None,
            leave: None,
            browse: None,
            invite: None,
            invitation: None,
            declining: false,
            private: false,
            space_name: String::new(),
            inviting: None,
            update: None,
            in_call: false,
            update_shown: Vec::new(),
            notes_sel: None,
            notes_drag: false,
            profile_edit: None,
            reactors: None,
            forwarding: None,
            schedule: None,
            roles: None,
            category: None,
            add_emoji: None,
            categories: Vec::new(),
            category_choice: None,
            official: None,
            typing: None,
            inbox: None,
            button: matches!(
                kind,
                Kind::Delete | Kind::Block | Kind::LeaveSpace | Kind::LeaveChannel
            )
            .then_some(Part::Cancel),
            parts: Vec::new(),
            card: (0.0, 0.0, 0.0, 0.0),
            top: None,
            steady: (0.0, 0.0, 0.0),
        }
    }

    pub fn draft(&self) -> String {
        String::from_utf16_lossy(&self.field.text)
    }

    pub fn title(&self) -> String {
        match self.kind {
            Kind::Profile => "Edit profile".into(),
            Kind::Reactions => "Reactions".into(),
            Kind::Forward => "Forward message".into(),
            Kind::ForwardConversation => "Forwarded conversation".into(),
            Kind::Official => "Welcome to Caper".into(),
            Kind::TypingStatus => "Typing status".into(),
            Kind::InboxReply => self.inbox_title(),
            Kind::Schedule => self.schedule_name(Part::Title),
            Kind::Roles => self.roles_name(Part::Title),
            Kind::Delete => "Delete message?".into(),
            Kind::History => "Message history".into(),
            Kind::StartDirect => "New message".into(),
            Kind::Block => format!(
                "Block {}?",
                self.block
                    .as_ref()
                    .map_or("", |(a, _)| a.display_name.as_str())
            ),
            Kind::Browse if self.is_search() => "Search".into(),
            Kind::Browse if self.shortcut_help() => "Keyboard shortcuts".into(),
            Kind::Browse if self.switcher() => "Quick switcher".into(),
            Kind::Browse => "Browse channels".into(),
            Kind::JoinInvite | Kind::Invitation => self.invite_title(),
            Kind::CreateSpace => "Create a space".into(),
            Kind::CreateChannel => "Create a channel".into(),
            Kind::Category => self.category_title(),
            Kind::AddEmoji => caper_client::custom_emoji::TITLE.into(),
            Kind::InvitePeople => self.invite_people_title(),
            Kind::Update => Self::update_title().into(),
            Kind::LeaveSpace | Kind::LeaveChannel => {
                let name = self.leave.as_ref().map_or("", |l| l.name.as_str());
                if self.kind == Kind::LeaveChannel {
                    format!("Leave #{name}?")
                } else {
                    format!("Leave {name}?")
                }
            }
        }
    }

    pub fn note(&self) -> String {
        match self.kind {
            Kind::Delete => {
                "This removes the message for everyone. This can\u{2019}t be undone.".into()
            }
            Kind::History => format!(
                "{} \u{b7} Previous versions are retained.",
                self.message.as_ref().map_or("", |m| m.author.name.as_str())
            ),
            Kind::StartDirect => caper_client::model::NEW_MESSAGE_NOTE.into(),
            Kind::Block => "You won't see their messages unless you choose to, and they can't send you DMs or requests.".into(),
            Kind::Browse if self.is_search() => String::new(),
            Kind::Browse if self.shortcut_help() => "Type to filter. Esc closes.".into(),
            Kind::Browse if self.switcher() => {
                "Channels, direct messages, spaces and people. Unread first; Enter opens.".into()
            }
            Kind::Browse => format!(
                "Find conversations in {}. Previewing a channel doesn\u{2019}t join it.",
                self.browse.as_ref().map_or("", |b| b.space_name.as_str())
            ),
            Kind::JoinInvite | Kind::Invitation => self.invite_note(),
            Kind::Category => self.category_note(),
            Kind::TypingStatus => crate::typing_settings::NOTE.into(),
            Kind::InboxReply => self.inbox_note(),
            Kind::AddEmoji => String::new(),
            Kind::CreateSpace | Kind::CreateChannel | Kind::Profile | Kind::Reactions | Kind::Forward | Kind::ForwardConversation | Kind::Official => String::new(),
            Kind::Schedule | Kind::Roles => String::new(),
            Kind::InvitePeople => self.invite_people_note(),
            Kind::Update => self.update_note(),
            Kind::LeaveSpace => "You will lose access to its channels and conversations. An owner can add you again later.".into(),
            Kind::LeaveChannel if self.leave.as_ref().is_some_and(|l| l.private) => {
                "You\u{2019}ll lose access and need another invitation to return. You\u{2019}ll disconnect from this channel\u{2019}s voice call.".into()
            }
            Kind::LeaveChannel => "It will leave your sidebar. You can preview and rejoin from Browse channels. You\u{2019}ll disconnect from this channel\u{2019}s voice call.".into(),
        }
    }

    /// Whether New message's To field holds as many pills as a group
    /// allows; its text input is then read-only.
    pub fn start_full(&self) -> bool {
        self.chosen.len() >= MAX_PILLS
    }

    /// New message's typed username, while it is long enough (3) to name
    /// someone.
    fn typed_username(&self) -> Option<String> {
        Some(self.draft()).filter(|name| name.len() >= 3)
    }

    /// How many people other than you New message opens with: its pills
    /// plus a typed username not already among them.
    pub fn start_others(&self) -> usize {
        let me = self.me.as_deref();
        let pills = self.chosen.iter().filter(|p| Some(p.id.as_str()) != me);
        let typed = self
            .typed_username()
            .filter(|name| !self.chosen.iter().any(|p| &p.username == name));
        pills.count() + usize::from(typed.is_some())
    }

    /// New message's text input placeholder: "@username" before the first
    /// pill, "Add someone else" after it, and why no more fit once full.
    pub fn start_placeholder(&self) -> &'static str {
        if self.start_full() {
            caper_client::model::GROUP_FULL_PLACEHOLDER
        } else if self.chosen.is_empty() {
            "@username"
        } else {
            "Add someone else"
        }
    }

    /// Adds `p` as a pill in New message's To field (unless already there
    /// or full), then clears the text for the next name, keeping focus.
    pub fn add_person(&mut self, p: core::Person, live: Option<&crate::live::Live>) {
        if !self.chosen.iter().any(|c| c.id == p.id) && !self.start_full() {
            self.arrival =
                crate::files::motion().then(|| (p.id.clone(), std::time::Instant::now()));
            self.chosen.push(p);
        }
        self.existing = None;
        self.error = None;
        self.field.text.clear();
        self.field.caret = 0;
        self.field.anchor = 0;
        self.field.focused = true;
        self.username_changed(live);
    }

    /// Removes pill `k` from New message's To field, at once.
    pub fn remove_person(&mut self, k: usize) {
        if k < self.chosen.len() {
            let p = self.chosen.remove(k);
            if self.arrival.as_ref().is_some_and(|(id, _)| *id == p.id) {
                self.arrival = None;
            }
            self.existing = None;
            self.error = None;
        }
    }

    /// New message's "Open {group}" and "Start a new group"
    /// (`Part::LinkAction`s `OPEN_GROUP`, `NEW_GROUP`).
    pub fn start_action_label(&self, k: u8) -> String {
        match k {
            OPEN_GROUP => format!(
                "Open {}",
                self.existing
                    .as_ref()
                    .map_or("", |(_, title)| title.as_str())
            ),
            _ => "Start a new group".into(),
        }
    }

    /// Pill `k`, as spoken.
    pub fn chosen_name(&self, k: usize) -> String {
        self.chosen.get(k).map_or_else(String::new, |p| {
            format!("{} @{}", p.display_name, p.username)
        })
    }

    /// The New DM field's text changed: it keeps only username characters
    /// (egui's `normalize_username`), none once New message is full, and
    /// a new username clears the last one's error and suggestions.
    fn username_changed(&mut self, live: Option<&crate::live::Live>) {
        let typed = self.draft();
        let mut name = caper_client::names::normalize_username(&typed);
        if self.kind == Kind::StartDirect && self.start_full() {
            name.clear();
        }
        if name != typed {
            self.field.text = gfx::wide(&name);
            self.field.caret = self.field.caret.min(self.field.text.len());
            self.field.anchor = self.field.anchor.min(self.field.text.len());
        }
        if name != self.resolved {
            self.error = None;
            self.existing = None;
            if let Some(ip) = self.inviting.as_deref_mut() {
                ip.status = None;
            }
            self.selected = 0;
            self.hidden = false;
            self.resolved = name;
        }
        // Ranked as `@` suggestions are, while the field is focused and
        // nothing is in flight.
        self.suggestions = match live {
            Some(live) if self.field.focused && !self.hidden && !self.busy => {
                // Invite people's: known people outside the space, then
                // pending invitees (egui's and web's `invitees`).
                let people: Vec<_> = match self.inviting.as_deref() {
                    Some(ip) => match ip.channel() {
                        // A private channel's: the space's members without
                        // access, once its own have loaded (web's).
                        Some(c) if c.loaded => caper_client::mentions::grantees(
                            &c.space_members,
                            Some(&c.owner),
                            &ip.members,
                            &ip.invitations,
                        ),
                        Some(_) => Vec::new(),
                        None => caper_client::mentions::invitees(
                            live.people(),
                            &ip.members,
                            &ip.invitations,
                        ),
                    },
                    // New message's: not you or anyone already added.
                    None => live
                        .people()
                        .iter()
                        .filter(|p| {
                            Some(&p.id) != self.me.as_ref()
                                && !self.chosen.iter().any(|c| c.id == p.id)
                        })
                        .map(caper_client::mentions::Person::from)
                        .collect(),
                };
                let invited = self
                    .inviting
                    .as_deref()
                    .map_or(&[][..], |ip| &ip.invitations);
                let granted = self
                    .inviting
                    .as_deref()
                    .and_then(|ip| ip.channel())
                    .map_or(&[][..], |c| &c.space_members);
                caper_client::mentions::field_suggestions(&people, &self.resolved)
                    .into_iter()
                    .filter_map(|p| {
                        live.person_named(&p.username).cloned().or_else(|| {
                            invited
                                .iter()
                                .chain(granted)
                                .find(|m| m.username == p.username)
                                .map(|m| core::Person {
                                    admin: m.admin,
                                    id: m.id.clone(),
                                    username: m.username.clone(),
                                    display_name: m.display_name.clone(),
                                    avatar_id: m.avatar_id,
                                    avatar_asset: m.avatar_asset.clone(),
                                    avatar_url: m.avatar_url.clone(),
                                })
                        })
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        self.selected = self.selected.min(self.suggestions.len().saturating_sub(1));
    }

    /// New message adds suggestion `k` as a pill; Invite people puts its
    /// exact username in the field with the caret after it, and hides the
    /// list until the text changes. It never submits.
    fn choose(&mut self, k: usize, live: Option<&crate::live::Live>) {
        let Some(p) = self.suggestions.get(k) else {
            return;
        };
        if self.kind == Kind::StartDirect {
            return self.add_person(p.clone(), live);
        }
        self.field.text = gfx::wide(&p.username);
        self.field.caret = self.field.text.len();
        self.field.anchor = self.field.caret;
        self.field.focused = true;
        self.username_changed(live);
        self.hidden = true;
        self.suggestions.clear();
    }

    pub fn primary_label(&self) -> &'static str {
        match (self.kind, self.busy) {
            (Kind::Delete, false) => "Delete",
            (Kind::Delete, true) => "Deleting\u{2026}",
            (Kind::History | Kind::Reactions, _) => "Close",
            (Kind::StartDirect, true) if self.creating => "Opening\u{2026}",
            (Kind::StartDirect, true) => "Finding\u{2026}",
            (Kind::StartDirect, false) if self.start_others() > 1 => "Start group",
            (Kind::StartDirect, false) => "Open conversation",
            (Kind::Block, false) => "Block",
            (Kind::Block, true) => "Blocking\u{2026}",
            (Kind::Browse, _) => "Close",
            (Kind::LeaveSpace, false) => "Leave space",
            (Kind::LeaveChannel, false) => "Leave channel",
            (Kind::LeaveSpace | Kind::LeaveChannel, true) => "Leaving\u{2026}",
            (Kind::JoinInvite | Kind::Invitation, _) => self.invite_primary(),
            (Kind::CreateSpace, false) => "Create space",
            (Kind::CreateChannel, false) => "Create channel",
            (Kind::CreateSpace | Kind::CreateChannel, true) => "Creating\u{2026}",
            (Kind::Category, _) => self.category_primary(),
            (Kind::AddEmoji, _) => self.add_emoji_primary(),
            (Kind::InvitePeople, _) => self.invite_people_primary(),
            (Kind::Update, _) => self.update_primary(),
            (Kind::Profile, _) => "Save profile",
            (Kind::Forward, _) => "Forward",
            (Kind::ForwardConversation, _) => "Close",
            (Kind::Official, _) => self.official_primary(),
            (Kind::Schedule, _) => "Schedule message",
            (Kind::Roles, _) => "Save role",
            (Kind::TypingStatus, false) => "Save",
            (Kind::TypingStatus, true) => "Saving\u{2026}",
            (Kind::InboxReply, false) => "Send",
            (Kind::InboxReply, true) => "Sending\u{2026}",
        }
    }

    pub fn enabled(&self, part: Part) -> bool {
        if self.forwarding.is_some() {
            return self.forward_enabled(part);
        }
        if self.kind == Kind::Profile {
            return self.profile_enabled(part);
        }
        if self.schedule.is_some() {
            return self.schedule_enabled(part);
        }
        if self.roles.is_some() {
            return self.roles_enabled(part);
        }
        if self.kind == Kind::TypingStatus {
            return self.typing_part_enabled(part);
        }
        if self.kind == Kind::InboxReply {
            return self.inbox_part_enabled(part);
        }
        match part {
            Part::Primary => {
                !self.busy
                    && match self.kind {
                        Kind::Delete | Kind::Block | Kind::LeaveSpace | Kind::LeaveChannel => true,
                        Kind::History | Kind::Browse | Kind::Reactions => false,
                        Kind::StartDirect => {
                            !self.chosen.is_empty() || self.typed_username().is_some()
                        }
                        // Only a link the shared parser accepts can continue.
                        Kind::JoinInvite => {
                            self.invite.is_some()
                                || caper_client::invites::invite_code(&self.draft()).is_some()
                        }
                        Kind::Invitation => true,
                        Kind::CreateSpace | Kind::CreateChannel => !self.create_name().is_empty(),
                        Kind::Category | Kind::AddEmoji => true,
                        Kind::InvitePeople => self.invite_enabled(part),
                        Kind::Update => true,
                        Kind::Profile => self.profile_enabled(part),
                        Kind::Forward | Kind::ForwardConversation => self.forward_enabled(part),
                        Kind::Official => true,
                        Kind::Schedule => self.schedule_enabled(part),
                        Kind::Roles => self.roles_enabled(part),
                        Kind::TypingStatus => self.typing_changed(),
                        Kind::InboxReply => self.inbox_part_enabled(part),
                    }
            }
            Part::Copy
            | Part::More
            | Part::Custom
            | Part::Number(_)
            | Part::Unit(_)
            | Part::Landing
            | Part::LandingChoice(_)
            | Part::CreateLink
            | Part::LinkCopy(_)
            | Part::LinkRevoke(_) => self.invite_enabled(part),
            Part::Retry | Part::LinkAction(_) if self.kind == Kind::InvitePeople => {
                self.invite_enabled(part)
            }
            Part::Roles(_) => self.roles_enabled(part),
            // A channel's privacy and category need Manage channels.
            Part::Toggle | Part::CategoryChoice(_)
                if self.settings_channel().is_some()
                    && !self.may(caper_client::permissions::MANAGE_CHANNELS) =>
            {
                false
            }
            Part::CancelInvite(_) if self.settings_channel().is_some() => {
                !self.busy && self.may(caper_client::permissions::MANAGE_ROLES)
            }
            Part::CancelInvite(_) if self.managing().is_some() => {
                !self.busy && self.may(caper_client::permissions::MANAGE_INVITES)
            }
            Part::Retry if self.kind == Kind::Reactions => self.part_rect(part).is_some(),
            Part::ReactorTab(_) | Part::ReactorPerson(_) | Part::Forward(_) => true,
            Part::Emoji | Part::EmojiRemove | Part::CategoryChoice(_) => !self.busy,
            Part::CategoryLabel => true,
            Part::CancelInvite(_) => !self.busy,
            Part::SaveName => self.can_save_name(),
            Part::Vanity(k) => self.vanity_enabled(k),
            Part::VanityText(_) => true,
            Part::Reset | Part::SaveChanges | Part::RemoveMember(_) | Part::DeleteOpen => {
                !self.busy
            }
            Part::Member(_) | Part::Unsaved | Part::ManageRow(_) | Part::Profile(_) => true,
            Part::Cancel
            | Part::Reload
            | Part::Field
            | Part::Suggest(_)
            | Part::Channel(_)
            | Part::Toggle => !self.busy,
            Part::Retry | Part::Older => self.history.as_ref().is_some_and(|v| !v.loading),
            Part::Schedule(_) => self.schedule.is_some() && self.schedule_enabled(part),
            Part::EmojiForm(k) => self.emoji_form_enabled(k),
            Part::SpaceEmoji(k) => self.space_emoji_enabled(k),
            Part::SpaceIcon(k) => self.space_icon_enabled(k),
            Part::TypingEmoji(_) | Part::SearchControl(_) => !self.busy,
            Part::Title
            | Part::Note
            | Part::Error
            | Part::Close
            | Part::Column(_)
            | Part::Choose
            | Part::Version(_)
            | Part::Hint
            | Part::Loading
            | Part::Preview
            | Part::Label
            | Part::Guide
            | Part::Heading(_)
            | Part::Line(_)
            | Part::Link
            | Part::LinkAction(_)
            | Part::Invitee(_)
            | Part::LinkRow(_) => true,
            Part::Release => self.update_commit().is_some(),
            Part::Changes => self.update_changes().is_some(),
        }
    }

    /// The parts shown, in reading order.
    pub fn parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.parts.iter().map(|(p, _)| *p)
    }

    pub fn part_rect(&self, part: Part) -> Option<Rect> {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, r)| *r)
    }

    /// The clickable part under (x, y).
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if self.forwarding.is_some() {
            return self.forward_hit(x, y);
        }
        if self.kind == Kind::Profile {
            return self.profile_hit(x, y);
        }
        if self.schedule.is_some() {
            return self.schedule_hit(x, y);
        }
        if self.roles.is_some() {
            return self.roles_hit(x, y);
        }
        if self.is_search() {
            return self.search_hit(x, y);
        }
        self.parts
            .iter()
            .find(|(p, r)| {
                (matches!(
                    p,
                    Part::Field
                        | Part::Reload
                        | Part::Cancel
                        | Part::Primary
                        | Part::Release
                        | Part::Changes
                        | Part::Close
                        | Part::Version(_)
                        | Part::Retry
                        | Part::Older
                        | Part::Suggest(_)
                        | Part::Channel(_)
                        | Part::Toggle
                        | Part::Copy
                        | Part::More
                        | Part::LinkAction(_)
                        | Part::CancelInvite(_)
                        | Part::Custom
                        | Part::Number(_)
                        | Part::Unit(_)
                        | Part::Landing
                        | Part::LandingChoice(_)
                        | Part::CreateLink
                        | Part::LinkCopy(_)
                        | Part::LinkRevoke(_)
                        | Part::SaveName
                        | Part::Vanity(_)
                        | Part::Reset
                        | Part::SaveChanges
                        | Part::ManageRow(_)
                        | Part::RemoveMember(_)
                        | Part::DeleteOpen
                        | Part::ReactorTab(_)
                        | Part::Emoji
                        | Part::EmojiRemove
                        | Part::CategoryChoice(_)
                        | Part::Roles(_)
                        | Part::TypingEmoji(_)
                        | Part::SearchControl(_)
                ) || p.emoji_button())
                    && contains(*r, x, y)
                    && match self.kind {
                        Kind::History | Kind::InvitePeople | Kind::Reactions => {
                            !p.in_body() || contains(self.body, x, y)
                        }
                        Kind::Browse => {
                            !matches!(
                                p,
                                Part::Channel(_)
                                    | Part::ManageRow(_)
                                    | Part::SearchControl(crate::browse::SEARCH_MORE)
                            ) || contains(self.body, x, y)
                        }
                        _ => true,
                    }
            })
            .map(|(p, _)| *p)
    }

    /// Whether (x, y) is on the card (clicks outside close it, as on web).
    pub fn on_card(&self, x: f32, y: f32) -> bool {
        if contains(self.card, x, y) {
            return true;
        }
        if let Some(st) = self.browse.as_ref().and_then(|b| b.search_state.as_ref()) {
            if st.scope_menu_open && st.scope_menu_rect.is_some_and(|r| contains(r, x, y)) {
                return true;
            }
            if st.showing_typeahead() && st.typeahead_rect.is_some_and(|r| contains(r, x, y)) {
                return true;
            }
        }
        false
    }

    /// The field's caret position for a point.
    pub fn field_hit(&self, x: f32, y: f32) -> usize {
        let (ox, oy) = self.field_origin;
        self.field.hit(x - ox, y - oy)
    }

    /// Client DIP origin of the field's text layout as drawn (scrolled), for
    /// the IME window and UI Automation.
    pub fn text_origin(&self) -> (f32, f32) {
        if let Some(f) = &self.forwarding {
            return self.forward_origin(f.focus);
        }
        if let Some(e) = &self.profile_edit {
            return self.profile_field_origin(e.focus);
        }
        let (ox, oy) = self.field_origin;
        (ox, oy - self.field.scroll())
    }

    /// Lays out the card for a `w` × `h` window: the field's text and every
    /// part's rectangle.
    pub fn relayout(&mut self, g: &Gfx, w: f32, h: f32) -> Result<()> {
        if self.forwarding.is_some() {
            return self.relayout_forward(g, w, h);
        }
        if self.kind == Kind::Profile {
            return self.relayout_profile(g, w, h);
        }
        if self.kind == Kind::Reactions {
            return self.relayout_reactors(g, w, h);
        }
        if self.schedule.is_some() {
            return self.relayout_schedule(g, w, h);
        }
        if self.roles.is_some() {
            return self.relayout_roles(g, w, h);
        }
        if self.kind == Kind::History {
            return self.relayout_history(g, w, h);
        }
        if self.kind == Kind::Browse {
            return self.relayout_browse(g, w, h);
        }
        if self.kind == Kind::InvitePeople {
            return self.relayout_invite(g, w, h);
        }
        let card_w = 420.0_f32.min(w - 48.0).max(200.0);
        let inner = card_w - 2.0 * CARD_PAD;
        let mut parts = Vec::new();
        // New message's text input, card-relative, when it isn't the box's.
        let mut input: Option<(f32, f32)> = None;
        let mut y = 0.0;
        let title = layout(g, &self.title(), &g.formats.dialog_title, inner)?;
        parts.push((Part::Title, (0.0, y, inner, height(&title))));
        y += height(&title) + 4.0;
        if self.kind == Kind::Invitation {
            y += 8.0;
            let l = layout(g, &self.hint_text(), &g.formats.direct_name, inner)?;
            parts.push((Part::Hint, (0.0, y, inner, height(&l))));
            y += height(&l) + 4.0;
        }
        let note_format = match self.kind {
            Kind::Delete => &g.formats.note,
            _ => &g.formats.dialog_note,
        };
        let note_text = self.note();
        if !note_text.is_empty() {
            let note = layout(g, &note_text, note_format, inner)?;
            parts.push((Part::Note, (0.0, y, inner, height(&note))));
            if self.update_commit().is_some() {
                let l = layout(g, &self.update_version(), note_format, 1e6)?;
                parts.push((
                    Part::Release,
                    (0.0, y, width(&l) + crate::updates::RELEASE_ICON, height(&l)),
                ));
            }
            y += height(&note);
        }
        if self.kind == Kind::Official {
            y = self.relayout_official(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::TypingStatus {
            y = self.relayout_typing(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::InboxReply {
            y = self.relayout_inbox_reply(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::JoinInvite {
            y += 12.0;
            if self.invite.is_some() {
                let h = self.preview_height(g, inner)?;
                parts.push((Part::Preview, (0.0, y, inner, h)));
                y += h;
            } else {
                self.field.relayout_with(
                    g,
                    &g.formats.composer,
                    15.0,
                    inner - 2.0 * FIELD_PAD_X,
                )?;
                parts.push((Part::Field, (0.0, y, inner, DIRECT_FIELD_H)));
                y += DIRECT_FIELD_H;
            }
        }
        if matches!(self.kind, Kind::CreateSpace | Kind::CreateChannel) {
            y = self.relayout_create(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::Category {
            y = self.relayout_category(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::AddEmoji {
            y = self.relayout_add_emoji(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::Update {
            // The notes give up room so the actions stay on screen, as
            // egui's scrolling notes do; the footer line always shows.
            let footer = self.update_footer();
            let reserve = 20.0 + BUTTON_H + if footer.is_some() { 32.0 } else { 0.0 };
            let budget = (h - 48.0 - 2.0 * CARD_PAD - reserve).max(y + 64.0);
            self.update_shown.clear();
            let lines = self.update_lines();
            let total = lines.len();
            for (k, (line, s)) in lines.into_iter().enumerate() {
                let gap = match line {
                    crate::updates::Line::Failed | crate::updates::Line::Heading => 14.0,
                    crate::updates::Line::Title if k > 0 => 12.0,
                    _ => 4.0,
                };
                let l = layout(g, &s, crate::updates::line_format(g, line), inner)?;
                if y + gap + height(&l) > budget && k + 1 < total {
                    let more = "More changes are in this update.".to_owned();
                    let l = layout(g, &more, &g.formats.dialog_note, inner)?;
                    y += 10.0;
                    let n = self.update_shown.len() as u8;
                    parts.push((Part::Line(n), (0.0, y, inner, height(&l))));
                    self.update_shown.push((crate::updates::Line::Body, more));
                    y += height(&l);
                    break;
                }
                y += gap;
                let n = self.update_shown.len() as u8;
                parts.push((Part::Line(n), (0.0, y, inner, height(&l))));
                self.update_shown.push((line, s));
                y += height(&l);
            }
            if self.update_changes().is_some() {
                let label = caper_client::updates::CHANGES_LABEL;
                let l = layout(g, label, &g.formats.dialog_note, 1e6)?;
                y += 8.0;
                parts.push((
                    Part::Changes,
                    (0.0, y, width(&l) + crate::updates::RELEASE_ICON, height(&l)),
                ));
                y += height(&l);
            }
            if let Some(s) = footer {
                let l = layout(g, &s, &g.formats.dialog_note, inner)?;
                y += 16.0;
                let n = self.update_shown.len() as u8;
                parts.push((Part::Line(n), (0.0, y, inner, height(&l))));
                self.update_shown.push((crate::updates::Line::Body, s));
                y += height(&l);
            }
        }
        if self.kind == Kind::StartDirect {
            // "To", then the field: its pills (each with its ×) ahead of
            // the text input, which keeps the room after the last pill or
            // takes a row of its own; the box grows a row at a time from
            // egui's 42-DIP field. The pills come first so their × wins a
            // click over the box; the box draws them.
            y += 12.0;
            let label = layout(g, "To", &g.formats.dialog_note, inner)?;
            parts.push((Part::Label, (0.0, y, inner, height(&label))));
            y += height(&label) + 6.0;
            let right = inner - PILL_INSET;
            let (mut x, mut row) = (PILL_INSET, 0.0_f32);
            for (k, p) in self.chosen.iter().enumerate() {
                let name = layout(g, &p.display_name, &g.formats.direct_name, 1e6)?;
                let pw = (width(&name) + PILL_CHROME).min(right - PILL_INSET);
                if x > PILL_INSET && x + pw > right {
                    x = PILL_INSET;
                    row += 1.0;
                }
                let py = y + PILL_INSET + row * (PILL_H + PILL_GAP);
                parts.push((Part::Member(k), (x, py, pw, PILL_H)));
                let bx = x + pw - PILL_PAD - PILL_X;
                let by = py + (PILL_H - PILL_X) / 2.0;
                parts.push((Part::RemoveMember(k), (bx, by, PILL_X, PILL_X)));
                x += pw + PILL_GAP;
            }
            let full_w = inner - 2.0 * FIELD_PAD_X;
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, full_w)?;
            let typed_w = self.field.layout.as_ref().map_or(0.0, width);
            let hint = layout(g, self.start_placeholder(), &g.formats.composer, 1e6)?;
            let need = PILL_INPUT_MIN.max(typed_w.max(width(&hint)) + 4.0);
            let (tx, row) = if self.chosen.is_empty() {
                (FIELD_PAD_X, row)
            } else if x + need > inner - FIELD_PAD_X {
                (FIELD_PAD_X, row + 1.0)
            } else {
                (x, row)
            };
            self.field
                .relayout_with(g, &g.formats.composer, 15.0, inner - FIELD_PAD_X - tx)?;
            let fh = DIRECT_FIELD_H + row * (PILL_H + PILL_GAP);
            parts.push((Part::Field, (0.0, y, inner, fh)));
            let ty = y + PILL_INSET + row * (PILL_H + PILL_GAP) + (PILL_H - LINE) / 2.0;
            input = Some((tx, ty));
            y += fh;
            // The people list under the field, 44-DIP rows in a 4-DIP frame.
            if !self.suggestions.is_empty() {
                y += 8.0;
                for k in 0..self.suggestions.len() {
                    parts.push((Part::Suggest(k), (4.0, y, inner - 8.0, SUGGEST_H)));
                    y += SUGGEST_H;
                }
                y += 4.0;
            }
            if self.existing.is_some() {
                y += 12.0;
                let note = caper_client::model::EXISTING_GROUP_NOTE;
                let l = layout(g, note, &g.formats.dialog_note, inner)?;
                parts.push((Part::Line(0), (0.0, y, inner, height(&l))));
                y += height(&l) + 8.0;
                let mut x = 0.0;
                for k in [OPEN_GROUP, NEW_GROUP] {
                    let l = layout(g, &self.start_action_label(k), &g.formats.button, 1e6)?;
                    let bw = (width(&l) + 24.0).min(inner);
                    if x > 0.0 && x + bw > inner {
                        x = 0.0;
                        y += 40.0;
                    }
                    parts.push((Part::LinkAction(k), (x, y, bw, 32.0)));
                    x += bw + 8.0;
                }
                y += 32.0;
            }
        }
        // The review lists its error among its lines.
        let mut room = 0.0;
        if let Some(e) = self.error.as_ref().filter(|_| self.kind != Kind::Update) {
            let l = layout(g, e, &g.formats.error, inner)?;
            parts.push((Part::Error, (0.0, y + 8.0, inner, height(&l))));
            room = 8.0 + height(&l);
        }
        let primary = layout(g, self.primary_label(), &g.formats.button, 1e6)?;
        let mut pw = (width(&primary) + 24.0).max(112.0);
        let cancel = layout(g, self.cancel_label(), &g.formats.button, 1e6)?;
        let mut cw = width(&cancel) + 24.0;
        if self.kind == Kind::Invitation {
            // Decline becomes Declining… in place.
            let l = layout(g, "Declining\u{2026}", &g.formats.button, 1e6)?;
            cw = cw.max(width(&l) + 24.0);
        }
        if self.busy {
            room = room.max(self.steady.0);
            cw = cw.max(self.steady.1);
            pw = pw.max(self.steady.2);
        } else {
            self.steady = (room, cw, pw);
        }
        y += room + 20.0;
        parts.push((Part::Cancel, (inner - pw - 8.0 - cw, y, cw, BUTTON_H)));
        parts.push((Part::Primary, (inner - pw, y, pw, BUTTON_H)));
        y += BUTTON_H;
        if self.kind == Kind::Category {
            y = self.relayout_category_danger(g, inner, y, &mut parts)?;
        }
        if self.kind == Kind::TypingStatus {
            self.relayout_typing_reset(g, &mut parts)?;
        }
        let card_h = y + 2.0 * CARD_PAD;
        let (cx, cy) = (
            ((w - card_w) / 2.0).round(),
            stable_top(&mut self.top, w, h, card_h, 24.0),
        );
        self.card = (cx, cy, card_w, card_h);
        for (_, r) in &mut parts {
            r.0 += cx + CARD_PAD;
            r.1 += cy + CARD_PAD;
        }
        self.parts = parts;
        if let Some((fx, fy, _, fh)) = self.part_rect(Part::Field) {
            let pad = match self.kind {
                Kind::StartDirect
                | Kind::JoinInvite
                | Kind::CreateSpace
                | Kind::CreateChannel
                | Kind::Category
                | Kind::AddEmoji
                | Kind::TypingStatus
                | Kind::InboxReply => (fh - LINE) / 2.0,
                _ => FIELD_PAD_Y,
            };
            // Create a channel's field starts after its # or lock, Add
            // emoji's after its opening colon.
            let icon = match self.kind {
                Kind::CreateChannel => crate::manage::ICON_W,
                Kind::AddEmoji => crate::space_emoji::COLON_W,
                _ => 0.0,
            };
            self.field_origin = (fx + FIELD_PAD_X + icon, fy + pad);
        }
        // New message's text input follows its pills.
        if let Some((ix, iy)) = input {
            self.field_origin = (cx + CARD_PAD + ix, cy + CARD_PAD + iy);
        }
        Ok(())
    }

    /// Draws the card over a `w` × `h` window; its scrim is a separate
    /// stationary surface so the entrance never uncovers a window edge. Call after
    /// [`Dialog::relayout`].
    pub fn draw(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        w: f32,
        h: f32,
        media: Option<&mut crate::files::Ctx>,
    ) -> Result<()> {
        unsafe {
            dc.Clear(None);
            let _ = (w, h);
            let (cx, cy, cw, ch) = self.card;
            let card = rect(cx, cy, cx + cw, cy + ch);
            fill_round(dc, card, RADIUS_DIALOG, &g.brushes.surface);
            stroke_round(dc, card, RADIUS_DIALOG, &g.brushes.border);
            if self.forwarding.is_some() {
                return self.draw_forward(g, dc, media);
            }
            if self.kind == Kind::Profile {
                return self.draw_profile(g, dc);
            }
            if self.kind == Kind::Reactions {
                return self.draw_reactors(g, dc);
            }
            if self.schedule.is_some() {
                return self.draw_schedule(g, dc);
            }
            if self.roles.is_some() {
                return self.draw_roles(g, dc);
            }
            if self.kind == Kind::History {
                return self.draw_history(g, dc);
            }
            if self.kind == Kind::Browse {
                return self.draw_browse(g, dc);
            }
            if self.kind == Kind::InvitePeople {
                return self.draw_invite(g, dc);
            }
            for (part, (x, y, pw, ph)) in &self.parts {
                let (x, y, pw, ph) = (*x, *y, *pw, *ph);
                if self.kind == Kind::TypingStatus
                    && self.draw_typing_part(g, dc, *part, (x, y, pw, ph))?
                {
                    continue;
                }
                if self.kind == Kind::InboxReply
                    && self.draw_inbox_part(g, dc, *part, (x, y, pw, ph))?
                {
                    continue;
                }
                match part {
                    Part::Title => {
                        let l = layout(g, &self.title(), &g.formats.dialog_title, pw)?;
                        crate::text::draw(dc, &l, x, y, &g.brushes.text);
                    }
                    Part::Note => {
                        let format = match self.kind {
                            Kind::Delete => &g.formats.note,
                            _ => &g.formats.dialog_note,
                        };
                        let note = self.note();
                        // The review's version is a link (`Part::Release`, drawn
                        // on its own); the rest of the line follows it.
                        let lead = match self.kind {
                            Kind::Update if self.update_commit().is_some() => {
                                let link = layout(g, &self.update_version(), format, 1e6)?;
                                Some((
                                    self.update_version().len(),
                                    width(&link) + crate::updates::RELEASE_ICON,
                                ))
                            }
                            _ => None,
                        };
                        let (skip, dx) = lead.unwrap_or((0, 0.0));
                        let l = layout(g, &note[skip..], format, pw - dx)?;
                        crate::text::draw(dc, &l, x + dx, y, &g.brushes.muted);
                    }
                    Part::Suggest(k) => {
                        if *k == 0 {
                            // The list's frame, around every row.
                            let n = self.suggestions.len() as f32;
                            let frame = rect(x - 4.0, y - 4.0, x + pw + 4.0, y + n * ph + 4.0);
                            fill_round(dc, frame, RADIUS_POPOVER, &g.brushes.composer);
                            stroke_round(dc, frame, RADIUS_POPOVER, &g.brushes.border);
                        }
                        self.draw_suggestion(g, dc, *k, (x, y, pw, ph))?;
                    }
                    Part::Field => {
                        self.draw_field(g, dc, (x, y, pw, ph))?;
                        if self.kind == Kind::StartDirect {
                            self.draw_pills(g, dc)?;
                        }
                        if self.kind == Kind::CreateChannel {
                            self.draw_channel_icon(dc, (x, y, pw, ph));
                        }
                    }
                    Part::Hint => {
                        let format = match self.kind {
                            Kind::Invitation => &g.formats.direct_name,
                            Kind::CreateChannel => &g.formats.direct_note,
                            _ => &g.formats.dialog_note,
                        };
                        let brush = match self.kind {
                            Kind::CreateChannel => &g.brushes.muted,
                            _ => &g.brushes.text,
                        };
                        let l = layout(g, &self.hint_text(), format, pw)?;
                        crate::text::draw(dc, &l, x, y, brush);
                    }
                    Part::Label if self.kind == Kind::StartDirect => {
                        let l = layout(g, "To", &g.formats.dialog_note, pw)?;
                        crate::text::draw(dc, &l, x, y, &g.brushes.text);
                    }
                    Part::Label if self.kind == Kind::Category => {
                        let l = layout(g, "Category name", &g.formats.dialog_note, pw)?;
                        crate::text::draw(dc, &l, x, y, &g.brushes.text);
                    }
                    Part::Label | Part::Guide | Part::Toggle => {
                        self.draw_create_part(g, dc, *part, (x, y, pw, ph))?
                    }
                    Part::Emoji
                    | Part::EmojiRemove
                    | Part::CategoryLabel
                    | Part::CategoryChoice(_) => {
                        self.draw_category_part(g, dc, *part, (x, y, pw, ph))?
                    }
                    Part::Heading(_) | Part::Line(_) | Part::DeleteOpen
                        if self.kind == Kind::Category =>
                    {
                        self.draw_category_part(g, dc, *part, (x, y, pw, ph))?
                    }
                    Part::EmojiForm(k) => self.draw_add_emoji_part(g, dc, *k, (x, y, pw, ph))?,
                    Part::Preview if self.kind == Kind::Official => {
                        self.draw_official_head(g, dc, (x, y, pw, ph))?
                    }
                    Part::Preview => self.draw_preview(g, dc, (x, y, pw, ph))?,
                    Part::Line(k) if self.kind == Kind::Official => {
                        self.draw_official_line(g, dc, *k, (x, y, pw, ph))?
                    }
                    Part::Line(k) if self.kind == Kind::Update => {
                        if let Some((line, s)) = self.update_shown.get(*k as usize) {
                            let l = layout(g, s, crate::updates::line_format(g, *line), pw)?;
                            if let Some((a, b)) = self.notes_line_range(*k) {
                                for m in gfx::range_rects(&l, a, b - a) {
                                    dc.FillRectangle(
                                        &rect(
                                            x + m.left,
                                            y + m.top,
                                            x + m.left + m.width,
                                            y + m.top + m.height,
                                        ),
                                        &g.brushes.selection,
                                    );
                                }
                            }
                            crate::text::draw(dc, &l, x, y, crate::updates::line_brush(g, *line));
                        }
                    }
                    Part::Error => {
                        let l = layout(
                            g,
                            self.error.as_deref().unwrap_or_default(),
                            &g.formats.error,
                            pw,
                        )?;
                        crate::text::draw(dc, &l, x, y, &g.brushes.error);
                    }
                    Part::Reload => self.button(
                        g,
                        dc,
                        *part,
                        "Discard draft and load latest",
                        (x, y, pw, ph),
                        Tone::Secondary,
                    )?,
                    Part::Cancel => self.button(
                        g,
                        dc,
                        *part,
                        self.cancel_label(),
                        (x, y, pw, ph),
                        Tone::Secondary,
                    )?,
                    Part::Primary => {
                        let tone = match self.kind {
                            // Leaving a channel is neutral, as on web.
                            Kind::Delete | Kind::Block | Kind::LeaveSpace => Tone::Danger,
                            Kind::Category if self.category_confirming() => Tone::Danger,
                            _ => Tone::Primary,
                        };
                        self.button(g, dc, *part, self.primary_label(), (x, y, pw, ph), tone)?;
                    }
                    Part::Release | Part::Changes => {
                        self.draw_release(g, dc, (x, y, pw, ph), *part)?
                    }
                    // New message's pills draw with their box (`Part::Field`).
                    Part::LinkAction(k) if self.kind == Kind::StartDirect => self.button(
                        g,
                        dc,
                        *part,
                        &self.start_action_label(*k),
                        (x, y, pw, ph),
                        Tone::Secondary,
                    )?,
                    Part::Line(_) if self.kind == Kind::StartDirect => {
                        let note = caper_client::model::EXISTING_GROUP_NOTE;
                        let l = layout(g, note, &g.formats.dialog_note, pw)?;
                        crate::text::draw(dc, &l, x, y, &g.brushes.text);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The one-line or edit field's box, its text and caret, or its
    /// placeholder while empty.
    pub(crate) fn draw_field(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        (x, y, pw, ph): Rect,
    ) -> Result<()> {
        let body = rect(x, y, x + pw, y + ph);
        let stroke = if self.field.focused {
            g.solid(crate::theme::terracotta())?
        } else if self.hover == Some(Part::Field) {
            g.solid(crate::theme::terracotta_bright())?
        } else {
            g.brushes.border.clone()
        };
        fill_round(dc, body, RADIUS, &g.brushes.composer);
        stroke_round(dc, body, RADIUS, &stroke);
        unsafe {
            dc.PushAxisAlignedClip(
                &rect(x + 2.0, y + 2.0, x + pw - 2.0, y + ph - 2.0),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
        }
        let (ox, oy) = self.text_origin();
        let hint = match self.kind {
            Kind::StartDirect => Some(self.start_placeholder()),
            Kind::CreateSpace => Some("Gaming nights"),
            Kind::CreateChannel => Some("project-updates"),
            Kind::Category => Some("Projects"),
            Kind::TypingStatus => Some("typing"),
            Kind::InboxReply => self.inbox_placeholder(),
            Kind::AddEmoji => Some(caper_client::custom_emoji::NAME_PLACEHOLDER),
            Kind::InvitePeople if self.settings_group().is_some() => Some("Add by username"),
            Kind::InvitePeople => Some("Exact username"),
            // web's and egui's example under an empty field.
            Kind::JoinInvite => Some("it looks like \u{2192} caper.chat/invite/AbCdE12345"),
            _ => None,
        };
        let hint = hint
            .map(|h| layout(g, h, &g.formats.composer, 1e6))
            .transpose()?;
        self.field
            .draw_text(g, dc, ox, oy, hint.as_ref().map(|l| (l, &g.brushes.muted)));
        unsafe { dc.PopAxisAlignedClip() };
        Ok(())
    }

    /// New message's pills inside its To field: a raised neutral chip with
    /// a hairline border, a 20-DIP avatar, the name (cut with an ellipsis
    /// when long) and its ×, lit on hover. The newest fades and rises in
    /// while its entrance runs.
    fn draw_pills(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        for (k, p) in self.chosen.iter().enumerate() {
            let Some((x, y, w, h)) = self.part_rect(Part::Member(k)) else {
                continue;
            };
            let progress = match &self.arrival {
                Some((id, at)) if *id == p.id => {
                    crate::motion::ease(at.elapsed().as_secs_f64() / crate::motion::FAST) as f32
                }
                _ => 1.0,
            };
            let remove = Part::RemoveMember(k);
            let enabled = self.enabled(remove);
            let lit = enabled && self.hover == Some(remove);
            crate::motion::row(dc, rect(x, y, x + w, y + h), progress, |dy| {
                // `row`'s 10-DIP rise, kept to 4 inside the field.
                let y = y + dy * 0.4;
                let body = rect(x, y, x + w, y + h);
                fill_round(dc, body, RADIUS_PILL, &g.brushes.raised);
                stroke_round(dc, body, RADIUS_PILL, &g.brushes.border);
                let face =
                    crate::live::person(&p.id, &p.display_name, crate::avatars::Face::avatar(p));
                let r = PILL_FACE / 2.0;
                crate::avatars::circle(
                    g,
                    dc,
                    &face.avatar,
                    (x + PILL_PAD + r, y + h / 2.0, r),
                    face.color,
                    &face.initials,
                )?;
                let name = layout(
                    g,
                    &p.display_name,
                    &g.formats.direct_name,
                    (w - PILL_CHROME).max(1.0),
                )?;
                unsafe {
                    name.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    name.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &g.dwrite
                            .CreateEllipsisTrimmingSign(&g.formats.direct_name)?,
                    )?;
                }
                let tx = x + PILL_PAD + PILL_FACE + 6.0;
                let ty = y + (h - height(&name)) / 2.0;
                crate::text::draw(dc, &name, tx, ty, &g.brushes.text);
                let (bx, by) = (x + w - PILL_PAD - PILL_X, y + (h - PILL_X) / 2.0);
                let button = rect(bx, by, bx + PILL_X, by + PILL_X);
                if lit {
                    fill_round(dc, button, RADIUS_PILL, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(bx + 4.0, by + 4.0, bx + PILL_X - 4.0, by + PILL_X - 4.0),
                    if lit {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    if enabled { 1.0 } else { 0.5 },
                );
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Whether New message's newest pill is still arriving.
    pub fn pill_arriving(&self) -> bool {
        self.arrival
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs_f64() < crate::motion::FAST)
    }

    /// New message resolves its typed username, as Enter does: someone
    /// already a pill just clears the text, someone you know becomes a
    /// pill, anyone else is looked up (the lookup's answer becomes one).
    /// With `then_open` (the primary button), the conversation then opens
    /// with everyone, once any lookup succeeds.
    pub fn resolve_typed(&mut self, live: &mut crate::live::Live, then_open: bool) {
        if self.busy {
            return;
        }
        self.error = None;
        if let Some(name) = self.typed_username() {
            let known = self
                .chosen
                .iter()
                .chain(live.person_named(&name))
                .find(|p| p.username == name)
                .cloned();
            match known {
                Some(p) => self.add_person(p, Some(&*live)),
                None => {
                    self.busy = true;
                    self.then_open = then_open;
                    self.request = live.lookup_direct(name);
                    return;
                }
            }
        }
        if then_open {
            self.open_start(live);
        }
    }

    /// Opens New message's conversation with its pills, counting people
    /// other than you: none (only you) is your own DM, one is a DM with
    /// them, more start a group with them, unless you already have one
    /// with exactly them, which is offered first.
    fn open_start(&mut self, live: &mut crate::live::Live) {
        let me = self.me.as_deref();
        let others: Vec<&core::Person> = self
            .chosen
            .iter()
            .filter(|p| Some(p.id.as_str()) != me)
            .collect();
        let mut usernames: Vec<String> = match (others.as_slice(), self.chosen.first()) {
            ([], Some(own)) => vec![own.username.clone()],
            _ => others.iter().map(|p| p.username.clone()).collect(),
        };
        if usernames.len() > 1 {
            let ids: Vec<&str> = live
                .account_id
                .as_deref()
                .into_iter()
                .chain(others.iter().map(|p| p.id.as_str()))
                .collect();
            if let Some(existing) = live.group_with(&ids) {
                // Open it, or start another: the person chooses.
                self.existing = Some(existing);
                return;
            }
        }
        if usernames.is_empty() {
            return;
        }
        self.busy = true;
        self.creating = true;
        if usernames.len() == 1 {
            live.create_direct(usernames.remove(0));
        } else {
            live.create_group(usernames, false);
        }
    }

    /// New message's people for a new group: everyone but you.
    fn start_group_usernames(&self) -> Vec<String> {
        self.chosen
            .iter()
            .filter(|p| Some(&p.id) != self.me.as_ref())
            .map(|p| p.username.clone())
            .collect()
    }

    /// Suggested person `k`: highlighted or hovered, a 24-DIP avatar, the
    /// name over a muted @username.
    pub(crate) fn draw_suggestion(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        k: usize,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(p) = self.suggestions.get(k) else {
            return Ok(());
        };
        let r = rect(x, y, x + w, y + h);
        if self.selected == k {
            fill_round(
                dc,
                r,
                RADIUS_ITEM,
                &g.solid(crate::theme::accent_surface())?,
            );
        } else if self.hover == Some(Part::Suggest(k)) {
            fill_round(dc, r, RADIUS_ITEM, &g.brushes.hover);
        }
        let face = crate::live::person(&p.id, &p.display_name, crate::avatars::Face::avatar(p));
        let (cx, cy) = (x + 8.0 + 12.0, y + h / 2.0);
        crate::avatars::circle(
            g,
            dc,
            &face.avatar,
            (cx, cy, 12.0),
            face.color,
            &face.initials,
        )?;
        let tx = x + 8.0 + 24.0 + 12.0;
        let tw = (w - (tx - x) - 8.0).max(1.0);
        let name = layout(g, &p.display_name, &g.formats.direct_name, tw)?;
        crate::text::draw(dc, &name, tx, y + 5.0, &g.brushes.text);
        let user = layout(g, &self.suggestion_note(p), &g.formats.direct_note, tw)?;
        crate::text::draw(dc, &user, tx, y + 24.0, &g.brushes.muted);
        Ok(())
    }

    /// Under a suggestion's name: its @username, and whether it is
    /// already invited (Invite people), as egui says.
    fn suggestion_note(&self, p: &core::Person) -> String {
        if self.already_invited(&p.username) {
            format!("@{} \u{b7} Already invited", p.username)
        } else {
            format!("@{}", p.username)
        }
    }

    /// Suggestion `k`'s accessible name.
    pub fn suggestion_name(&self, k: usize) -> String {
        self.suggestions.get(k).map_or_else(String::new, |p| {
            format!("{} {}", p.display_name, self.suggestion_note(p))
        })
    }

    pub(crate) fn button(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        label: &str,
        r: Rect,
        tone: Tone,
    ) -> Result<()> {
        self.icon_button(g, dc, part, None, label, r, tone)
    }

    /// `button` led by `icon` (`BUTTON_ICON_W` wider), as web's Copy,
    /// Deactivate and Delete buttons are.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn icon_button(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        part: Part,
        icon: Option<Icon>,
        label: &str,
        r: Rect,
        tone: Tone,
    ) -> Result<()> {
        let enabled = self.enabled(part);
        let state = if !enabled {
            0
        } else if self.pressed == Some(part) && self.hover == Some(part) {
            3
        } else if self.hover == Some(part) {
            2
        } else {
            1
        };
        match icon {
            Some(icon) => draw_icon_button(g, dc, icon, label, r, tone, state)?,
            None => draw_button(g, dc, label, r, tone, state)?,
        }
        if self.button == Some(part) {
            let (x, y, w, h) = r;
            stroke_round(
                dc,
                rect(x - 3.0, y - 3.0, x + w + 3.0, y + h + 3.0),
                RADIUS + 3.0,
                &g.brushes.terracotta,
            );
        }
        Ok(())
    }
}

/// A button in `tone` and `state` (0 disabled, 1 rest, 2 hover, 3 pressed).
pub(crate) fn draw_button(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    label: &str,
    r: Rect,
    tone: Tone,
    state: u8,
) -> Result<()> {
    let (fill, border, text) = tone.colors(state);
    let (x, y, w, h) = r;
    let radius = match tone {
        Tone::Primary => (h / 2.0).min(16.0),
        _ => RADIUS,
    };
    let body = rect(x, y, x + w, y + h);
    fill_round(dc, body, radius, &g.solid(fill)?);
    // Tactile top specular rim highlight for non-disabled buttons.
    if state != 0 && state != 3 {
        let rim = rect(x + 1.0, y + 1.0, x + w - 1.0, y + h - 1.0);
        let rim_alpha = match tone {
            Tone::Primary => {
                if crate::theme::is_light() {
                    0.16
                } else {
                    0.36
                }
            }
            Tone::Danger => 0.24,
            _ => {
                if crate::theme::is_light() {
                    0.75
                } else {
                    0.12
                }
            }
        };
        let rim_brush =
            unsafe { dc.CreateSolidColorBrush(&gfx::color(0xFFFFFF, rim_alpha), None)? };
        stroke_round(dc, rim, (radius - 1.0).max(2.0), &rim_brush);
    }
    stroke_round(dc, body, radius, &g.solid(border)?);
    let l = layout(g, label, &g.formats.button, w)?;
    crate::text::draw(
        dc,
        &l,
        x + (w - width(&l)) / 2.0,
        y + (h - height(&l)) / 2.0,
        &g.solid(text)?,
    );
    Ok(())
}

/// The width a leading icon adds to a button: the 16-DIP icon and its gap.
pub(crate) const BUTTON_ICON_W: f32 = 22.0;

/// `draw_button` with `icon` before the label, the pair centred, as web's
/// Copy and Delete buttons lead with theirs.
pub(crate) fn draw_icon_button(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    icon: Icon,
    label: &str,
    r: Rect,
    tone: Tone,
    state: u8,
) -> Result<()> {
    draw_button(g, dc, "", r, tone, state)?;
    let (_, _, text) = tone.colors(state);
    let (x, y, w, h) = r;
    let l = layout(g, label, &g.formats.button, w - BUTTON_ICON_W)?;
    let left = x + (w - width(&l) - BUTTON_ICON_W) / 2.0;
    let top = y + (h - 16.0) / 2.0;
    icons::draw(
        dc,
        icon,
        rect(left, top, left + 16.0, top + 16.0),
        text,
        1.0,
    );
    crate::text::draw(
        dc,
        &l,
        left + BUTTON_ICON_W,
        y + (h - height(&l)) / 2.0,
        &g.solid(text)?,
    );
    Ok(())
}

/// The egui client's button tones (web's `.primary`, `.secondary` and
/// danger buttons): fill, border and label at rest, hovered and pressed.
#[derive(Clone, Copy)]
pub(crate) enum Tone {
    Primary,
    Secondary,
    Danger,
    /// `.danger-outline`: the danger zone's opener, on the card's surface.
    DangerOutline,
}

impl Tone {
    /// `state`: 0 disabled, 1 rest, 2 hover, 3 pressed.
    pub(crate) fn colors(self, state: u8) -> (u32, u32, u32) {
        let p = crate::theme::palette();
        if state == 0 {
            // Disabled steps back to neutral chrome.
            return (p.surface_raised, p.border, p.text_muted);
        }
        let light = crate::theme::is_light();
        match (self, state) {
            (Self::Primary, 1) => (p.action, p.action, p.on_action),
            (Self::Primary, 2) => (p.action_hover, p.action_hover, p.on_action),
            (Self::Primary, _) => (p.action_press, p.action_press, p.on_action),
            (Self::Secondary, 1) => (p.surface_raised, p.border, p.text),
            (Self::Secondary, 2) => (p.border, p.text_muted, p.text),
            (Self::Secondary, _) => (p.accent_surface, p.terracotta_bright, p.text),
            (Self::Danger, 1) => (0xB93646, 0xB93646, 0xFFFFFF),
            (Self::Danger, 2) => (0xD44355, 0xD44355, 0xFFFFFF),
            (Self::Danger, _) => (0xA02E3C, 0xFF8C9A, 0xFFFFFF),
            // `--danger-wash` over the card on hover.
            (Self::DangerOutline, 1) => {
                (if light { p.surface } else { 0x151719 }, 0xB93646, p.error)
            }
            (Self::DangerOutline, 2) => {
                (if light { 0xFCEBED } else { 0x2F1C20 }, 0xD44355, p.error)
            }
            (Self::DangerOutline, _) => {
                (if light { 0xF9D7DC } else { 0x3C1E24 }, 0xFF8C9A, p.error)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The window's side: opening, input, drawing and replies.

use crate::{App, EV_FOCUS, EV_SCREEN, EV_TEXT};
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

impl App {
    /// Opens row `i`'s actions menu under its toolbar.
    pub fn open_menu(&mut self, i: usize) {
        let Some(row) = self.c.messages.get(i) else {
            return;
        };
        let Some((id, items)) = self.message_items(&row.id, row.pinned_by.is_some(), false) else {
            return;
        };
        if items.contains(&Item::Thread)
            && let Some(live) = &mut self.live
        {
            live.prefetch_thread(&id);
        }
        let (tx, ty, tw, th) = self.bar_rect_for(i);
        self.close_picker();
        self.menu = Some(Menu::new(i, id, items, tx + tw, ty, ty + th, self.h));
        self.menu_opened();
    }

    /// Message `id`'s actions in egui's order. The thread pane offers Reply
    /// in its own composer, but never starts a nested thread.
    fn message_items(
        &self,
        id: &str,
        pinned: bool,
        in_thread: bool,
    ) -> Option<(String, Vec<Item>)> {
        let live = self.live.as_ref()?;
        // A call record offers no actions.
        let m = live.message(id).filter(|m| m.call.is_none())?;
        let mut items = Vec::new();
        if live.can_react() && !m.is_deleted() {
            items.push(Item::Reply);
        }
        if !in_thread && (!m.is_deleted() || m.thread.is_some() || m.thread_root_id.is_some()) {
            items.push(Item::Thread);
        }
        if live.forward_session().is_some() && crate::forward::forwardable(&m) {
            items.push(Item::Forward);
        }
        if live.can_edit(&m) {
            items.push(Item::Edit);
        }
        // As in egui: an edited message's history, after Edit message.
        if m.forward.is_none() && m.revision > 1 && !m.is_deleted() {
            items.push(Item::History);
        }
        if live.can_pin(&m) {
            items.push(if live.pin_pending(&m.id) {
                Item::PinSaving
            } else if pinned {
                Item::Unpin
            } else {
                Item::Pin
            });
        }
        if live
            .reactor_message(id)
            .is_some_and(|m| m.reactions.iter().any(|r| !r.author_ids.is_empty()))
        {
            items.push(Item::ViewReactions);
        }
        if !m.is_deleted() && !m.content.text.is_empty() {
            items.push(Item::CopyText);
        }
        items.push(Item::CopyMessageLink);
        if live.can_mark_unread(&m, in_thread) {
            items.push(Item::MarkUnread);
        }
        if !m.author.is_guest && !m.author.admin && live.me.as_deref() != Some(m.author.id.as_str())
        {
            items.push(if live.is_blocked(&m.author.id) {
                Item::Unblock
            } else {
                Item::Block
            });
        }
        if live.can_delete(&m) {
            items.push(Item::Delete);
        }
        Some((m.id, items))
    }

    /// A right-click at (x, y) on thread reply `i`: a link's menu on a
    /// link, otherwise the reply's actions at the pointer.
    pub fn open_thread_context_menu(&mut self, i: usize, x: f32, y: f32) {
        self.open_thread_menu(i, x, y, true);
    }

    /// The toolbar and keyboard always open message actions, even when
    /// their anchor happens to cover a link in another row.
    pub fn open_thread_menu(&mut self, i: usize, x: f32, y: f32, links: bool) {
        if links && let Some(media) = self.thread_media_at(x, y) {
            return self.open_image_menu(media, x, y);
        }
        let Some(row) = self.thread.as_ref().and_then(|t| t.c.messages.get(i)) else {
            return;
        };
        let (id, pinned) = (row.id.clone(), row.pinned_by.is_some());
        let mut menu = if links && let Some((_, link)) = self.thread_text_link_at(x, y) {
            let mut menu = Menu::new(i, id, vec![Item::OpenLink, Item::CopyLink], x, y, y, self.h);
            menu.title = "Link";
            menu.link = link;
            menu
        } else {
            let Some((id, items)) = self.message_items(&id, pinned, true) else {
                return;
            };
            Menu::new(i, id, items, x, y, y, self.h)
        };
        let selected = self.thread_selected_text();
        if menu.title == "Message actions" && !selected.is_empty() {
            menu.items.insert(0, Item::CopySelection);
            menu.selection = selected;
        }
        menu.in_thread = true;
        menu.place_at(x, y, self.w, self.h);
        self.close_picker();
        self.menu = Some(menu);
        self.menu_opened();
    }

    /// A right-click at (x, y) on row `i`, as in egui: a link opens its own
    /// menu (Open link, Copy link); anywhere else the message's actions
    /// open at the pointer, with Copy selected text first while text is
    /// selected.
    pub fn open_context_menu(&mut self, i: usize, x: f32, y: f32) {
        let media = self
            .file_at(x, y)
            .and_then(|(i, k, _)| {
                let m = self.c.messages.get(i)?;
                let a = m.attachments.get(k)?;
                (crate::viewer::viewable(a) && !crate::files::hidden(a, &m.revealed))
                    .then(|| a.clone())
            })
            .or_else(|| self.embed_media_at(x, y));
        if let Some(media) = media {
            return self.open_image_menu(media, x, y);
        } else if let Some(link) = self.link_at(x, y) {
            let Some(id) = self.c.messages.get(i).map(|m| m.id.clone()) else {
                return;
            };
            self.close_picker();
            let mut menu = Menu::new(i, id, vec![Item::OpenLink, Item::CopyLink], x, y, y, self.h);
            menu.title = "Link";
            menu.link = link;
            self.menu = Some(menu);
        } else {
            self.open_menu(i);
        }
        let selection = self.selected_text();
        let (w, h) = (self.w, self.h);
        let Some(menu) = &mut self.menu else { return };
        if menu.title == "Message actions" && !selection.is_empty() {
            menu.items.insert(0, Item::CopySelection);
            menu.selection = selection;
        }
        menu.place_at(x, y, w, h);
        self.menu_opened();
    }

    /// History media (images, videos, GIFs, embeds), viewer media, and profile
    /// pictures share these actions and the copy/download workers.
    pub fn open_image_menu(&mut self, image: core::Attachment, x: f32, y: f32) {
        self.close_picker();
        self.suggest_dismiss();
        let is_video = image.kind == core::AttachmentKind::Video;
        let items = if is_video {
            vec![Item::SaveMedia, Item::CopyMediaLink, Item::OpenMedia]
        } else {
            vec![
                Item::CopyImage,
                Item::SaveMedia,
                Item::CopyImageLink,
                Item::OpenImage,
            ]
        };
        let mut menu = Menu::new(0, String::new(), items, x, y, y, self.h);
        menu.title = if is_video { "Video" } else { "Image" };
        menu.image = Some(image);
        menu.place_at(x, y, self.w, self.h);
        self.menu = Some(menu);
        self.menu_opened();
    }

    /// Composer `+` menu: upload files, record a voice note, or schedule a message.
    pub fn open_attach_menu(&mut self) {
        let can_attach = self.live.as_ref().is_some_and(|l| l.can_attach());
        let can_schedule = self.schedule_enabled();
        if !can_attach && !can_schedule {
            return;
        }
        self.close_picker();
        self.suggest_dismiss();
        let mut items = Vec::new();
        if can_attach {
            items.push(Item::AttachFile);
            if self.mic_blocked().is_none() && self.voice_note_allowed() {
                items.push(Item::AttachVoiceNote);
            }
        }
        if can_schedule {
            items.push(Item::ScheduleMessage);
        }
        let (x, y) = self
            .box_part_rect(crate::uploads::Part::Attach)
            .map(|(l, t, _, _)| (l, t))
            .unwrap_or((16.0, self.h - 80.0));
        let mut menu = Menu::new(0, String::new(), items, x, y, y, self.h);
        menu.title = "Attach";
        let (_, mh) = menu.size();
        menu.x = x.clamp(8.0, (self.w - MENU_W - 8.0).max(8.0));
        menu.y = (y - mh - 6.0).max(8.0);
        self.menu = Some(menu);
        self.menu_opened();
    }

    /// Voice note playback speed selector (`0.5×`–`2×`), anchored to the clicked speed pill.
    pub fn open_voice_speed_menu(&mut self, anchor: Rect) {
        self.close_picker();
        self.suggest_dismiss();
        let current = self.playback.speed();
        let items = caper_client::player::PLAYBACK_SPEEDS
            .iter()
            .enumerate()
            .map(|(i, &rate)| Item::VoiceSpeed(i, (current - rate).abs() < 0.01))
            .collect();
        let (ax, ay, aw, ah) = anchor;
        let mut menu = Menu::new(0, String::new(), items, ax + aw, ay, ay + ah, self.h);
        menu.title = "Playback speed";
        menu.x = menu.x.clamp(8.0, (self.w - MENU_W - 8.0).max(8.0));
        self.menu = Some(menu);
        self.menu_opened();
    }

    /// An image menu's finished copy: onto the clipboard, then its status.
    pub fn poll_menu_copy(&mut self) {
        let Some(menu) = &mut self.menu else { return };
        let Some(Ok(result)) = menu.copying.as_ref().map(|rx| rx.try_recv()) else {
            return;
        };
        menu.copying = None;
        menu.status = Some(crate::viewer::put_copied(self.hwnd, result));
        for item in &mut menu.items {
            if *item == Item::CopyingImage {
                *item = Item::CopyImage;
            }
        }
        self.overlay_changed();
    }

    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.overlay_changed();
            self.events |= EV_FOCUS;
        }
    }

    /// A menu opened: it takes focus (`uia::focused`).
    fn menu_opened(&mut self) {
        self.overlay_changed();
        self.events |= EV_FOCUS;
    }

    /// Clicks, Enter and UIA Invoke on a menu item.
    pub fn menu_activate(&mut self, k: usize) {
        // Copy image keeps the menu open to show its progress, as in egui.
        if let Some(menu) = &self.menu
            && menu.items.get(k) == Some(&Item::CopyImage)
            && let Some(image) = menu.image.clone()
        {
            let started = self.start_image_copy(&image);
            let Some(menu) = &mut self.menu else { return };
            match started {
                Ok(rx) => {
                    menu.copying = Some(rx);
                    menu.items[k] = Item::CopyingImage;
                    menu.status = None;
                }
                Err(e) => menu.status = Some(e),
            }
            return self.overlay_changed();
        }
        let Some(menu) = self.menu.take() else { return };
        self.overlay_changed();
        self.events |= EV_FOCUS;
        let Some(item) = menu.items.get(k).copied() else {
            return;
        };
        if item == Item::AttachFile {
            self.pick_files();
            return;
        }
        if item == Item::AttachVoiceNote {
            self.start_voice_note();
            return;
        }
        if item == Item::ScheduleMessage {
            self.open_schedule();
            return;
        }
        if let Item::VoiceSpeed(idx, _) = item {
            if let Some(&rate) = caper_client::player::PLAYBACK_SPEEDS.get(idx) {
                self.set_voice_speed(rate);
            }
            return;
        }
        if item == Item::SaveMedia {
            if let Some(media) = &menu.image {
                let _ = self.start_media_save(media);
            }
            return;
        }
        let Some(live) = &mut self.live else {
            return;
        };
        if matches!(
            item,
            Item::CopyImageLink | Item::CopyMediaLink | Item::OpenImage | Item::OpenMedia
        ) {
            if let Some(image) = &menu.image {
                if matches!(item, Item::CopyImageLink | Item::CopyMediaLink) {
                    if let Some(url) = live.media.resolve(image).url {
                        crate::set_clipboard(self.hwnd, &gfx::wide(&url));
                    }
                } else {
                    let unix = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    // An expiring URL opens once refreshed (`Update::Open`).
                    if let Some(url) = live.media.open(image, unix) {
                        crate::open_link(&url);
                    }
                }
            }
            return;
        }
        let Some(m) = live.message(&menu.id) else {
            return;
        };
        match item {
            Item::Reply if menu.in_thread => return self.select_thread_reply(&m.id),
            Item::Reply => return self.select_reply(menu.row),
            Item::Thread => return self.reply_in_thread(&m.id),
            Item::Forward => return self.open_forward(&m.id, false),
            Item::Edit if live.can_edit(&m) => return self.start_edit(m),
            Item::Delete if live.can_delete(&m) => self.open_dialog(Dialog::delete(m)),
            Item::History => return self.open_history(m),
            Item::Pin => live.pin(&m, true),
            Item::Unpin => live.pin(&m, false),
            Item::ViewReactions => return self.open_reactors(&m.id),
            Item::CopyText => crate::set_clipboard(self.hwnd, &gfx::wide(&m.content.text)),
            Item::CopyMessageLink => crate::set_clipboard(
                self.hwnd,
                &gfx::wide(&caper_client::message_links::url(&m.channel_id, &m.id)),
            ),
            Item::MarkUnread => live.mark_unread(&m, menu.in_thread),
            Item::Block | Item::Unblock => {
                let username = live
                    .member_usernames()
                    .get(m.author.id.as_str())
                    .copied()
                    .unwrap_or_default()
                    .to_owned();
                let account = core::BlockedAccount {
                    id: m.author.id.clone(),
                    username,
                    display_name: m.author.name.clone(),
                    avatar_id: m.author.avatar_id,
                    avatar_asset: m.author.avatar_asset.clone(),
                    avatar_url: m.author.avatar_url.clone(),
                };
                if item == Item::Unblock {
                    live.unblock_account(account);
                } else {
                    self.open_dialog(Dialog::block(account, None));
                    return;
                }
            }
            Item::CopySelection => crate::set_clipboard(self.hwnd, &menu.selection),
            Item::OpenLink => crate::open_link(&menu.link),
            Item::CopyLink => crate::set_clipboard(self.hwnd, &gfx::wide(&menu.link)),
            _ => {}
        }
        if let Err(e) = self.drain_live() {
            eprintln!("message action failed: {e:?}");
        }
    }

    pub(crate) fn open_dialog(&mut self, d: Dialog) {
        // The pickers show over dialogs, so none is left open under one.
        self.close_picker();
        self.close_gifs(false);
        self.set_composer_focus(false);
        let editing = matches!(
            d.kind,
            Kind::StartDirect
                | Kind::Browse
                | Kind::JoinInvite
                | Kind::CreateSpace
                | Kind::CreateChannel
                | Kind::Category
                | Kind::AddEmoji
                | Kind::InvitePeople
                | Kind::Profile
                | Kind::Forward
                | Kind::Roles
                | Kind::TypingStatus
                | Kind::InboxReply
        );
        self.dialog = Some(d);
        self.clear_hover_under_modal();
        if editing {
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    crate::TIMER_CARET,
                    GetCaretBlinkTime(),
                    None,
                );
            }
        }
        self.dialog_changed();
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// Up in an empty composer (no text, no files, nothing composing) opens
    /// your newest message there in Edit message, as on web, in Discord and
    /// in Slack: the channel's rows, or thread `root`'s. False leaves the key
    /// to the field. Suggestions and Ctrl/Shift were handled by the caller.
    pub fn edit_last(&mut self, root: Option<&str>) -> bool {
        let held = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) } < 0;
        if held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) {
            return false;
        }
        let field = match root {
            Some(_) => match &self.thread {
                Some(t) => &t.composer,
                None => return false,
            },
            None => &self.composer,
        };
        if !field.text.is_empty() || field.composing || !field.comp.is_empty() {
            return false;
        }
        let Some(live) = &self.live else { return false };
        if !live.composer_drafts(root).is_empty() {
            return false;
        }
        let Some(m) = live.last_editable(root) else {
            return false;
        };
        self.start_edit(m);
        true
    }

    pub fn close_dialog(&mut self) {
        if self.dialog_emoji_open() {
            self.close_picker();
        }
        if self.inbox_gifs_open() {
            self.close_gifs(false);
        }
        if let Some(d) = self.dialog.take() {
            if d.is_search() {
                self.dirty.header = true;
            }
            if matches!(d.kind, Kind::Profile | Kind::TypingStatus) {
                self.settings_back = None;
            }
            if d.inviting
                .as_deref()
                .and_then(crate::invite_people::InvitePeople::managed_space)
                .is_some()
                && let Some(live) = &mut self.live
            {
                live.space_icon.picking = None;
                live.space_icon.fetching = None;
                live.space_icon.animated = None;
            }
            // Closed some other way than back to the inbox: the row's
            // reply state goes too.
            if d.kind == Kind::InboxReply
                && let Some(live) = &mut self.live
                && live.drop_activity_reply()
            {
                live.close_activity();
            }
            // Closing the review is Later; the dock stays.
            if d.kind == Kind::Update {
                self.updates.dismiss();
            }
            unsafe {
                let _ = KillTimer(Some(self.hwnd), crate::TIMER_CARET);
                let _ = KillTimer(Some(self.hwnd), crate::updates::TIMER_RELEASE);
            }
            self.overlay_changed();
            self.events |= EV_SCREEN | EV_FOCUS;
        }
    }

    /// The reader dismissed the dialog (Close, Cancel, Escape, a click
    /// outside) or what it showed went away: the keyboard goes back to the
    /// composer rather than to nothing. Edit profile and Edit typing status
    /// opened from Settings return there instead.
    pub fn dismiss_dialog(&mut self) {
        // The forward picker's schedule card gives the picker back.
        if self.restore_forward() {
            return;
        }
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == Kind::AddEmoji)
        {
            return self.close_add_emoji();
        }
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == Kind::InboxReply)
        {
            return self.close_inbox_reply();
        }
        let back = self
            .dialog
            .as_ref()
            .filter(|d| matches!(d.kind, Kind::Profile | Kind::TypingStatus))
            .and(self.settings_back);
        self.close_dialog();
        if let Some(part) = back {
            self.return_to_settings(part);
            return;
        }
        self.set_composer_focus(true);
    }

    fn overlay_changed(&mut self) {
        self.dirty.overlay = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// After the dialog's text, caret, error or busy state changed.
    pub fn dialog_changed(&mut self) {
        let (g, w, h) = (&self.g, self.w, self.h);
        if let Some(d) = &mut self.dialog {
            if d.is_search() {
                let query = d.draft();
                let caret_u16 = d.field.caret.min(d.field.text.len());
                let cursor_bytes = String::from_utf16_lossy(&d.field.text[..caret_u16]).len();
                let query_changed = query != d.resolved;
                if let Some(st) = d.browse.as_mut().and_then(|b| b.search_state.as_mut()) {
                    if query_changed {
                        st.typeahead_dismissed = false;
                        st.typeahead_idx = 0;
                    }
                    st.refresh_typeahead(&query, cursor_bytes);
                }
                if query_changed {
                    d.resolved = query.clone();
                    let trimmed = query.trim();
                    let run_info =
                        d.browse
                            .as_ref()
                            .and_then(|b| b.search_state.as_ref())
                            .map(|st| {
                                (
                                    st.has_criteria(trimmed),
                                    st.scope,
                                    st.sort,
                                    st.sort_touched,
                                    st.filters.clone(),
                                )
                            });
                    if let Some((has_criteria, scope, sort, sort_touched, filters)) = run_info {
                        if !has_criteria {
                            if let Some(b) = d.browse.as_mut() {
                                b.rows.clear();
                                if let Some(st) = b.search_state.as_mut() {
                                    st.searching = false;
                                    st.has_more = false;
                                    st.error = None;
                                }
                            }
                            if let Some(live) = &mut self.live {
                                live.clear_search();
                            }
                        } else {
                            if let Some(st) =
                                d.browse.as_mut().and_then(|b| b.search_state.as_mut())
                            {
                                st.searching = true;
                                st.error = None;
                            }
                            if let Some(live) = &mut self.live {
                                live.run_search(
                                    trimmed,
                                    scope,
                                    sort,
                                    sort_touched,
                                    &filters,
                                    false,
                                );
                            }
                        }
                    }
                }
            }
            if d.kind == Kind::Profile {
                d.profile_changed();
            }
            if matches!(d.kind, Kind::StartDirect | Kind::InvitePeople) {
                d.username_changed(self.live.as_ref());
            }
            if d.kind == Kind::InvitePeople {
                d.invite_changed();
                d.settings_name_changed();
            }
            // Editing the link clears why the last one failed.
            if matches!(d.kind, Kind::CreateSpace | Kind::CreateChannel) {
                d.normalize_name();
            }
            if d.kind == Kind::AddEmoji {
                crate::space_emoji::type_name(&mut d.field);
            }
            if d.kind == Kind::Category {
                d.limit_category_name();
            }
            if d.kind == Kind::TypingStatus {
                d.limit_typing_verb();
            }
            if matches!(
                d.kind,
                Kind::JoinInvite
                    | Kind::CreateSpace
                    | Kind::CreateChannel
                    | Kind::Category
                    | Kind::AddEmoji
            ) {
                let typed = d.draft();
                if typed != d.resolved {
                    d.error = None;
                    d.resolved = typed;
                }
            }
            d.field.caret_on = true;
            if let Some(f) = &mut d.forwarding {
                f.note.caret_on = true;
            }
            if let Err(e) = d.relayout(g, w, h) {
                eprintln!("dialog layout failed: {e:?}");
            }
        }
        self.dirty.overlay = true;
        self.events |= EV_TEXT;
        self.need = true;
        self.ime_position();
        // A new pill's entrance steps on the arrival timer.
        if self.dialog.as_ref().is_some_and(Dialog::pill_arriving) {
            self.arm_arrivals();
        }
    }

    /// Clicks, Enter and UIA Invoke on a dialog part.
    pub fn dialog_activate(&mut self, part: Part) {
        let Some(d) = &mut self.dialog else { return };
        if !d.enabled(part) {
            return;
        }
        if d.forwarding.is_some() {
            return self.forward_dialog_activate(part);
        }
        if d.kind == Kind::Profile {
            return self.profile_edit_activate(part);
        }
        if d.kind == Kind::Reactions {
            return self.reactors_activate(part);
        }
        if d.schedule.is_some() {
            return self.schedule_activate(part);
        }
        if d.roles.is_some() {
            return self.roles_activate(part);
        }
        if d.kind == Kind::Update {
            return self.update_activate(part);
        }
        if d.kind == Kind::AddEmoji {
            return self.add_emoji_activate(part);
        }
        if d.kind == Kind::TypingStatus {
            return self.typing_status_activate(part);
        }
        if d.kind == Kind::InboxReply {
            return self.inbox_reply_activate(part);
        }
        // Join space and Not now answer the offer; closing it doesn't.
        if d.kind == Kind::Official && matches!(part, Part::Primary | Part::Cancel) {
            return self.official_activate(part);
        }
        if d.kind == Kind::InvitePeople
            && !matches!(
                part,
                Part::Field | Part::Suggest(_) | Part::Close | Part::Toggle
            )
        {
            return self.invite_people_activate(part);
        }
        match part {
            Part::Primary | Part::Cancel if d.kind == Kind::Invitation => {
                let (Some(live), Some(invitation)) = (&mut self.live, d.invitation.as_deref())
                else {
                    return;
                };
                d.busy = true;
                d.declining = part == Part::Cancel;
                d.error = None;
                live.answer_invitation(invitation, part == Part::Primary);
            }
            Part::Toggle => {
                d.private = !d.private;
            }
            Part::CategoryChoice(k) => d.choose_category(k),
            Part::Emoji if d.kind == Kind::Category => return self.toggle_category_emoji(),
            Part::EmojiRemove if d.kind == Kind::Category => {
                if let Some(c) = &mut d.category {
                    c.emoji = None;
                }
            }
            Part::DeleteOpen if d.kind == Kind::Category => {
                if let Some(c) = &mut d.category {
                    c.confirm = true;
                }
                d.error = None;
                d.field.focused = false;
                d.button = Some(Part::Cancel);
                self.events |= EV_FOCUS;
            }
            Part::Cancel if d.kind == Kind::Category && d.category_confirming() => {
                if let Some(c) = &mut d.category {
                    c.confirm = false;
                }
                d.error = None;
                d.button = None;
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            Part::Primary if d.kind == Kind::Category => {
                let (Some(live), Some(c)) = (&self.live, d.category.as_deref()) else {
                    return;
                };
                if c.confirm {
                    let Some(id) = c.id.clone() else { return };
                    d.busy = true;
                    d.error = None;
                    live.delete_category(id);
                } else {
                    let name = d.draft().trim().to_owned();
                    if name.is_empty() {
                        d.error = Some(crate::categories::EMPTY_NAME.into());
                    } else {
                        d.busy = true;
                        d.error = None;
                        live.save_category(c.id.clone(), name, c.emoji.clone());
                    }
                }
            }
            Part::Primary if matches!(d.kind, Kind::CreateSpace | Kind::CreateChannel) => {
                let Some(live) = &mut self.live else { return };
                // Web validates on submit and says why.
                let name = d.create_name();
                let channel = d.kind == Kind::CreateChannel;
                let invalid = if channel {
                    caper_client::names::channel_name_error(&name)
                } else {
                    caper_client::names::space_name_error(&name)
                };
                match invalid {
                    Some(e) => d.error = Some(e.into()),
                    None => {
                        d.busy = true;
                        d.error = None;
                        let category = d.category_choice.clone();
                        live.create(name, channel.then_some((d.private, category)));
                    }
                }
            }
            Part::Primary if d.kind == Kind::JoinInvite => {
                let Some(live) = &mut self.live else { return };
                // The last error stays until the answer replaces it.
                match d.invite.as_ref().map(|p| p.code.clone()) {
                    Some(code) => {
                        d.busy = true;
                        d.creating = true;
                        d.request = live.join_invite(code);
                    }
                    None => match caper_client::invites::invite_code(&d.draft()) {
                        Some(code) => {
                            d.busy = true;
                            d.request = live.preview_invite(code);
                        }
                        None => d.error = Some(caper_client::invites::INVALID_LINK.into()),
                    },
                }
            }
            Part::Cancel | Part::Close => return self.dismiss_dialog(),
            Part::Version(k) => {
                if let Some(v) = &mut d.history {
                    let revision = v.list.get(k).map(|v| v.revision);
                    v.selected = if v.selected == revision {
                        None
                    } else {
                        revision
                    };
                }
            }
            Part::Retry | Part::Older => {
                let older = d.history.as_ref().is_some_and(|v| !v.list.is_empty());
                return self.history_load(older);
            }
            Part::Field => {
                d.field.focused = true;
                self.events |= EV_FOCUS;
            }
            Part::Suggest(k) => {
                d.choose(k, self.live.as_ref());
                self.events |= EV_FOCUS;
            }
            Part::Channel(k) => return self.browse_open(k),
            Part::ManageRow(k) => return self.browse_manage(k),
            Part::SearchControl(slot) => return self.search_control(slot),
            Part::RemoveMember(k) if d.kind == Kind::StartDirect => {
                if !d.busy {
                    d.remove_person(k);
                    d.field.focused = true;
                    self.events |= EV_FOCUS;
                }
            }
            Part::LinkAction(OPEN_GROUP) if d.kind == Kind::StartDirect => {
                let (Some(live), Some((id, _))) = (&mut self.live, d.existing.clone()) else {
                    return;
                };
                if d.busy {
                    return;
                }
                live.open_direct(id);
                self.close_dialog();
                self.set_browsing(false);
                if let Err(e) = self.drain_live() {
                    eprintln!("dialog action failed: {e:?}");
                }
                return;
            }
            Part::LinkAction(NEW_GROUP) if d.kind == Kind::StartDirect => {
                let Some(live) = &mut self.live else { return };
                if d.busy {
                    return;
                }
                let usernames = d.start_group_usernames();
                d.busy = true;
                d.creating = true;
                d.error = None;
                live.create_group(usernames, true);
            }
            // A typed username is resolved and included first, so one
            // exact username opens its DM in one step.
            Part::Primary if d.kind == Kind::StartDirect => {
                let Some(live) = &mut self.live else { return };
                d.resolve_typed(live, true);
            }
            Part::Primary if d.kind == Kind::Block => {
                let (Some(live), Some((account, request))) = (&mut self.live, d.block.clone())
                else {
                    return;
                };
                d.busy = true;
                d.error = None;
                live.block(account, request);
            }
            Part::Primary if matches!(d.kind, Kind::LeaveSpace | Kind::LeaveChannel) => {
                let (Some(live), Some(leave)) = (&mut self.live, d.leave.clone()) else {
                    return;
                };
                d.busy = true;
                d.error = None;
                live.leave(&leave);
            }
            Part::Primary | Part::Reload => {
                let Some(live) = &mut self.live else { return };
                d.busy = true;
                d.error = None;
                d.request = match (d.kind, d.message.as_deref()) {
                    (Kind::Delete, Some(m)) => live.delete(m),
                    _ => d.request,
                };
            }
            Part::Title
            | Part::Note
            | Part::Error
            | Part::Column(_)
            | Part::Choose
            | Part::Hint
            | Part::Loading
            | Part::Preview
            | Part::Label
            | Part::Guide
            | Part::Heading(_)
            | Part::Line(_)
            | Part::Link
            | Part::Copy
            | Part::More
            | Part::LinkAction(_)
            | Part::Invitee(_)
            | Part::CancelInvite(_)
            | Part::LinkRow(_)
            | Part::Custom
            | Part::Number(_)
            | Part::Unit(_)
            | Part::Landing
            | Part::LandingChoice(_)
            | Part::CreateLink
            | Part::LinkCopy(_)
            | Part::LinkRevoke(_)
            | Part::SaveName
            | Part::Vanity(_)
            | Part::VanityText(_)
            | Part::Member(_)
            | Part::Unsaved
            | Part::Reset
            | Part::SaveChanges
            | Part::RemoveMember(_)
            | Part::DeleteOpen
            | Part::Release
            | Part::Changes
            | Part::ReactorTab(_)
            | Part::ReactorPerson(_)
            | Part::Forward(_)
            | Part::Profile(_)
            | Part::Emoji
            | Part::EmojiRemove
            | Part::CategoryLabel
            | Part::EmojiForm(_)
            | Part::SpaceEmoji(_)
            | Part::SpaceIcon(_)
            | Part::Schedule(_)
            | Part::Roles(_)
            | Part::TypingEmoji(_) => {}
        }
        self.dialog_changed();
        if let Err(e) = self.drain_live() {
            eprintln!("dialog action failed: {e:?}");
        }
    }

    /// Opens "New direct message" (egui's `open_start_direct`).
    pub fn open_start_direct(&mut self) {
        if let Some(live) = &self.live {
            live.load_people();
        }
        let mut d = Dialog::start_direct();
        d.me = self.live.as_ref().and_then(|l| l.account_id.clone());
        self.open_dialog(d);
    }

    /// The New message lookup's answer: the person becomes a pill (and the
    /// conversation opens when the primary button asked), or the error
    /// shows under the field with the typed username kept.
    pub fn direct_found(
        &mut self,
        request: u64,
        result: std::result::Result<core::Person, String>,
    ) {
        let Some(d) = self.dialog.as_mut().filter(|d| {
            d.kind == Kind::StartDirect && d.busy && !d.creating && d.request == request
        }) else {
            return;
        };
        d.busy = false;
        d.field.focused = true;
        let open = std::mem::take(&mut d.then_open);
        match result {
            Ok(p) => {
                d.add_person(p, self.live.as_ref());
                if let Some(live) = self.live.as_mut().filter(|_| open) {
                    d.open_start(live);
                }
            }
            Err(e) => d.error = Some(e),
        }
        self.dialog_changed();
    }

    /// A DM you asked for opened (None) or couldn't: the New DM dialog
    /// closes or says why; without it (your own DM) the header says why.
    pub fn direct_created(&mut self, error: Option<String>) {
        match (
            self.dialog.as_mut().filter(|d| d.kind == Kind::StartDirect),
            error,
        ) {
            (Some(_), None) => self.close_dialog(),
            (Some(d), Some(e)) => {
                d.busy = false;
                d.creating = false;
                d.field.focused = true;
                d.error = Some(e);
                self.dialog_changed();
            }
            (None, Some(e)) => {
                self.status = Some((e, true));
                self.dirty.header = true;
                self.need = true;
            }
            (None, None) => {}
        }
    }

    /// The Block dialog's block finished: it closes, or says why not.
    pub fn blocked(&mut self, error: Option<String>) {
        let Some(d) = self
            .dialog
            .as_mut()
            .filter(|d| d.kind == Kind::Block && d.busy)
        else {
            return;
        };
        match error {
            None => return self.close_dialog(),
            Some(e) => {
                d.busy = false;
                d.error = Some(e);
            }
        }
        self.dialog_changed();
    }

    /// The Leave or invitation dialog's request finished: it closes (the
    /// app has moved on), or says why not.
    pub fn left(&mut self, error: Option<String>) {
        // Invite people's invite or Cancel invite failed: it says why,
        // in web's words.
        if let (Some(d), Some(e)) = (
            self.dialog
                .as_mut()
                .filter(|d| d.kind == Kind::InvitePeople),
            &error,
        ) {
            // A save, or a channel's members: why shows by the name.
            if d.manage_failed(e) {
                return self.dialog_changed();
            }
            if d.busy {
                d.busy = false;
                d.error = Some(caper_client::invites::admin_error(e.clone()));
                return self.dialog_changed();
            }
        }
        let Some(d) = self.dialog.as_mut().filter(|d| {
            matches!(
                d.kind,
                Kind::LeaveSpace
                    | Kind::LeaveChannel
                    | Kind::Invitation
                    | Kind::CreateSpace
                    | Kind::CreateChannel
                    | Kind::Category
            ) && d.busy
        }) else {
            return;
        };
        match error {
            None => {
                // An accepted invitation's space or channel is opening: in the
                // narrow shell its conversation takes over from Browse.
                let accepted = d.kind == Kind::Invitation && !d.declining;
                self.close_dialog();
                if accepted {
                    self.set_browsing(false);
                }
                return;
            }
            Some(e) => {
                d.busy = false;
                d.declining = false;
                d.error = Some(e);
            }
        }
        self.dialog_changed();
    }

    pub fn deleted(&mut self, request: u64, error: Option<String>) {
        let Some(d) = self
            .dialog
            .as_mut()
            .filter(|d| d.kind == Kind::Delete && d.request == request)
        else {
            return;
        };
        match error {
            None => return self.close_dialog(),
            Some(e) => {
                d.busy = false;
                d.error = Some(if e.trim().is_empty() {
                    "Couldn\u{2019}t delete the message. Try again.".into()
                } else {
                    e
                });
            }
        }
        self.dialog_changed();
    }

    /// Input while the dialog or menu is open. None leaves the message to
    /// the normal handler (size, timers, IME).
    pub fn overlay_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        if self.dialog.is_some() {
            return self.dialog_input(msg, wp, x, y, ctrl, shift);
        }
        let done = Some(Some(LRESULT(0)));
        let menu = self.menu.as_mut()?;
        let inside = contains(menu.rect(), x, y);
        match msg {
            WM_MOUSEMOVE => {
                self.pointer = Some((x, y));
                let hover = menu.hit(x, y);
                let close_hover = contains(menu.close_rect(), x, y);
                if hover != menu.hover || close_hover != menu.close_hover {
                    menu.hover = hover;
                    menu.close_hover = close_hover;
                    self.dirty.overlay = true;
                    self.need = true;
                }
                if inside { done } else { None }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                match menu.hit(x, y) {
                    Some(k) if menu.items[k].enabled() => self.menu_activate(k),
                    Some(_) => {}
                    None if contains(menu.close_rect(), x, y) => self.close_menu(),
                    None if inside => {}
                    // A click outside closes it, as egui's popups do.
                    None => self.close_menu(),
                }
                done
            }
            WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_MBUTTONDBLCLK
                if inside =>
            {
                done
            }
            WM_SETCURSOR if inside => {
                let hand = menu.hit(x, y).is_some_and(|k| menu.items[k].enabled())
                    || contains(menu.close_rect(), x, y);
                unsafe {
                    SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN => {
                let n = menu.items.len();
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_ESCAPE => self.close_menu(),
                    VK_DOWN => menu.hover = Some(menu.hover.map_or(0, |k| (k + 1) % n)),
                    VK_UP => menu.hover = Some(menu.hover.map_or(n - 1, |k| (k + n - 1) % n)),
                    VK_RETURN | VK_SPACE => {
                        if let Some(k) = menu.hover {
                            self.menu_activate(k);
                        }
                    }
                    _ => return done,
                }
                self.dirty.overlay = true;
                self.events |= EV_FOCUS;
                self.need = true;
                done
            }
            WM_MOUSEWHEEL => {
                self.close_menu();
                None
            }
            _ => None,
        }
    }

    fn dialog_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
        ctrl: bool,
        shift: bool,
    ) -> Option<Option<LRESULT>> {
        if self.dialog.as_ref().is_some_and(|d| d.forwarding.is_some()) {
            return self.forward_dialog_input(msg, wp, x, y, ctrl, shift);
        }
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind == Kind::Profile)
        {
            return self.profile_edit_input(msg, wp, x, y, ctrl, shift);
        }
        let done = Some(Some(LRESULT(0)));
        let hwnd = self.hwnd;
        // Ctrl+V with copied files attaches them to an inbox reply.
        if msg == WM_KEYDOWN
            && ctrl
            && wp.0 == 'V' as usize
            && self
                .dialog
                .as_ref()
                .is_some_and(|d| d.kind == Kind::InboxReply)
            && self.paste_inbox_files()
        {
            return done;
        }
        let d = self.dialog.as_mut()?;
        if d.kind == Kind::Reactions && msg == WM_KEYDOWN {
            self.reactors_key(VIRTUAL_KEY(wp.0 as u16), shift);
            return done;
        }
        if d.schedule.is_some() && msg == WM_KEYDOWN {
            self.schedule_key(VIRTUAL_KEY(wp.0 as u16), shift);
            return done;
        }
        if d.roles.is_some() && msg == WM_KEYDOWN {
            self.roles_key(VIRTUAL_KEY(wp.0 as u16), ctrl, shift);
            return done;
        }
        match msg {
            WM_MOUSEMOVE => {
                self.pointer = Some((x, y));
                if d.notes_drag {
                    // Dragging over the update's notes selects them.
                    if let (Some(p), Some((a, _))) = (d.notes_point(&self.g, x, y), d.notes_sel) {
                        d.notes_sel = Some((a, p));
                        self.dirty.overlay = true;
                        self.need = true;
                    }
                } else if d.pressed == Some(Part::Field) {
                    let p = d.field_hit(x, y);
                    if p != d.field.caret {
                        d.field.move_to(p, true);
                        self.dialog_changed();
                    }
                } else {
                    let hover = d.hit(x, y);
                    if hover != d.hover {
                        d.hover = hover;
                        // Moving over a suggestion or Search hit selects it, as web's
                        // `onMouseMove`, so only one row is highlighted and Enter opens it.
                        if let Some(Part::Suggest(k)) = hover {
                            d.selected = k;
                        } else if d.is_search() {
                            match hover {
                                Some(Part::Channel(k)) => d.selected = k,
                                Some(Part::SearchControl(slot))
                                    if (crate::browse::SEARCH_SUGGEST_BASE
                                        ..crate::browse::SEARCH_SUGGEST_BASE + 16)
                                        .contains(&slot) =>
                                {
                                    if let Some(st) =
                                        d.browse.as_mut().and_then(|b| b.search_state.as_mut())
                                    {
                                        st.typeahead_idx =
                                            (slot - crate::browse::SEARCH_SUGGEST_BASE) as usize;
                                    }
                                }
                                _ => {}
                            }
                        }
                        self.dirty.overlay = true;
                        self.need = true;
                    }
                }
                done
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(hwnd);
                }
                let part = d.hit(x, y);
                // A click off More invite options closes it, and one off
                // the card closes a confirmation, before anything else.
                if d.kind == Kind::InvitePeople && d.invite_click_off(part, x, y) {
                    d.invite_back();
                    self.dialog_changed();
                    return done;
                }
                if part.is_none() && d.on_notes(x, y) {
                    let p = d.notes_point(&self.g, x, y);
                    d.notes_sel = p.map(|p| match d.notes_sel {
                        Some((a, _)) if shift => (a, p),
                        _ => (p, p),
                    });
                    d.notes_drag = true;
                    self.dirty.overlay = true;
                    self.need = true;
                    return done;
                }
                if d.notes_sel.take().is_some() {
                    self.dirty.overlay = true;
                }
                d.pressed = part;
                if part == Some(Part::Field) && !d.busy {
                    let p = d.field_hit(x, y);
                    d.field.move_to(p, shift);
                    d.field.focused = true;
                    self.events |= EV_FOCUS;
                    self.dialog_changed();
                } else if part.is_none() && !d.on_card(x, y) && !d.busy && !d.unsaved() {
                    self.dismiss_dialog();
                } else if d.schedule.is_some() && part.is_none() && d.on_card(x, y) {
                    self.schedule_commit_inputs();
                } else {
                    self.dirty.overlay = true;
                    self.need = true;
                }
                done
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                d.notes_drag = false;
                let pressed = d.pressed.take();
                let released = d.hit(x, y);
                self.dirty.overlay = true;
                self.need = true;
                if let Some(p) = pressed.filter(|p| Some(*p) == released && *p != Part::Field) {
                    self.dialog_activate(p);
                }
                done
            }
            WM_MOUSEWHEEL if d.schedule.is_some() => {
                let notches = (wp.0 >> 16) as u16 as i16;
                if notches != 0 {
                    let delta = if notches > 0 { 1 } else { -1 };
                    let hit = self.pointer.and_then(|(px, py)| d.hit(px, py));
                    self.schedule_wheel(hit, delta);
                }
                done
            }
            WM_MOUSEWHEEL
                if matches!(
                    d.kind,
                    Kind::History
                        | Kind::Browse
                        | Kind::InvitePeople
                        | Kind::Reactions
                        | Kind::Roles
                ) =>
            {
                let notches = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                d.scroll -= notches * 3.0 * LINE;
                self.dialog_changed();
                done
            }
            // Double-clicking the update's notes selects a word.
            WM_LBUTTONDBLCLK if d.hit(x, y).is_none() && d.on_notes(x, y) => {
                d.notes_sel = d.notes_word(&self.g, x, y);
                self.dirty.overlay = true;
                self.need = true;
                done
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click on a part, such as a switch turned straight back, arrives
            // as one; it presses again.
            WM_LBUTTONDBLCLK if d.hit(x, y).is_some() => {
                self.dialog_input(WM_LBUTTONDOWN, wp, x, y, ctrl, shift)
            }
            WM_LBUTTONDBLCLK | WM_MOUSEWHEEL => done,
            WM_SETCURSOR => {
                let at = self.pointer;
                let cursor = match at.and_then(|(x, y)| d.hit(x, y)) {
                    Some(Part::Field | Part::Number(_)) => IDC_IBEAM,
                    Some(Part::Schedule(k)) if crate::schedule::is_input(k) => IDC_IBEAM,
                    Some(p) if d.enabled(p) => IDC_HAND,
                    None if at.is_some_and(|(x, y)| d.on_notes(x, y)) => IDC_IBEAM,
                    _ => IDC_ARROW,
                };
                unsafe {
                    SetCursor(LoadCursorW(None, cursor).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                match vk {
                    // An open people list takes its keys first; Escape hides
                    // it, not the dialog.
                    VK_DOWN | VK_UP | VK_RETURN | VK_ESCAPE
                        if matches!(d.kind, Kind::StartDirect | Kind::InvitePeople)
                            && !d.suggestions.is_empty()
                            && !ctrl =>
                    {
                        let n = d.suggestions.len();
                        match vk {
                            VK_DOWN => d.selected = (d.selected + 1) % n,
                            VK_UP => d.selected = (d.selected + n - 1) % n,
                            VK_RETURN => {
                                let k = d.selected;
                                self.dialog_activate(Part::Suggest(k));
                                return done;
                            }
                            _ => d.hidden = true,
                        }
                        self.dialog_changed();
                    }
                    // Open Search inline typeahead suggestions take navigation keys first.
                    VK_DOWN | VK_UP | VK_RETURN | VK_TAB | VK_ESCAPE
                        if d.is_search()
                            && !ctrl
                            && d.browse
                                .as_ref()
                                .and_then(|b| b.search_state.as_ref())
                                .is_some_and(crate::browse::SearchState::showing_typeahead) =>
                    {
                        let mut accept_idx: Option<usize> = None;
                        if let Some(st) = d.browse.as_mut().and_then(|b| b.search_state.as_mut()) {
                            let n = st.typeahead.as_ref().map_or(0, |g| g.items.len());
                            match vk {
                                VK_DOWN if n > 0 => {
                                    st.typeahead_idx = (st.typeahead_idx + 1) % n;
                                }
                                VK_UP if n > 0 => {
                                    st.typeahead_idx = (st.typeahead_idx + n - 1) % n;
                                }
                                VK_RETURN | VK_TAB if n > 0 => {
                                    accept_idx = Some(st.typeahead_idx.min(n - 1));
                                }
                                VK_ESCAPE => {
                                    st.typeahead_dismissed = true;
                                    st.typeahead = None;
                                }
                                _ => {}
                            }
                        }
                        if let Some(idx) = accept_idx {
                            self.search_control(crate::browse::SEARCH_SUGGEST_BASE + idx as u8);
                            return done;
                        }
                        self.dialog_changed();
                    }
                    // Escape closes Search's open Scope dropdown or Filters drawer before closing Search.
                    VK_ESCAPE
                        if d.is_search()
                            && d.browse
                                .as_ref()
                                .and_then(|b| b.search_state.as_ref())
                                .is_some_and(|st| st.scope_menu_open || st.filters_open) =>
                    {
                        if let Some(st) = d.browse.as_mut().and_then(|b| b.search_state.as_mut()) {
                            if st.scope_menu_open {
                                st.scope_menu_open = false;
                            } else {
                                st.filters_open = false;
                            }
                        }
                        self.dialog_changed();
                    }
                    // While Search's Filters drawer or Scope dropdown is open, don't let
                    // arrows/Enter fall through to hidden result rows behind it.
                    VK_DOWN | VK_UP | VK_RETURN
                        if d.is_search()
                            && !ctrl
                            && d.browse
                                .as_ref()
                                .and_then(|b| b.search_state.as_ref())
                                .is_some_and(|st| st.filters_open || st.scope_menu_open) =>
                    {
                        let apply_filters = vk == VK_RETURN
                            && d.browse
                                .as_ref()
                                .and_then(|b| b.search_state.as_ref())
                                .is_some_and(|st| st.filters_open);
                        if apply_filters {
                            self.search_control(crate::browse::SEARCH_FILTERS_APPLY);
                            return done;
                        }
                    }
                    // The quick switcher's highlight follows Up and Down;
                    // Enter opens it.
                    VK_DOWN | VK_UP | VK_RETURN if d.switcher() && !ctrl => {
                        let n = d.browse_target_count();
                        if vk == VK_RETURN {
                            if n > 0 {
                                let k = d.switcher_selected();
                                self.dialog_activate(Part::Channel(k));
                            }
                            return done;
                        }
                        if n > 0 {
                            let k = d.switcher_selected();
                            d.selected = if vk == VK_DOWN {
                                (k + 1) % n
                            } else {
                                (k + n - 1) % n
                            };
                            d.reveal_switcher_row();
                        }
                        self.dialog_changed();
                    }
                    VK_ESCAPE if d.kind == Kind::InvitePeople && d.invite_layered() => {
                        d.invite_back();
                        self.dialog_changed();
                    }
                    VK_ESCAPE if !d.busy => self.dismiss_dialog(),
                    // A confirmation's Tab and arrows move between Cancel and
                    // its action; Enter and Space press the focused one.
                    VK_TAB | VK_LEFT | VK_RIGHT if d.button.is_some() => {
                        d.button = Some(if d.button == Some(Part::Cancel) {
                            Part::Primary
                        } else {
                            Part::Cancel
                        });
                        self.events |= crate::EV_FOCUS;
                        self.dialog_changed();
                    }
                    VK_RETURN | VK_SPACE if d.button.is_some() => {
                        if let Some(part) = d.button.filter(|p| d.enabled(*p)) {
                            self.dialog_activate(part);
                        }
                    }
                    // Enter invites the typed username.
                    VK_RETURN if d.kind == Kind::InvitePeople => {
                        // In Expire after or Max uses it creates the link,
                        // and in the name it saves, as web's forms submit.
                        let part = match d.number_focus() {
                            Some(crate::custom_links::NAME) if d.settings_channel().is_some() => {
                                Some(Part::SaveChanges)
                            }
                            Some(crate::custom_links::NAME) => Some(Part::SaveName),
                            Some(crate::custom_links::VANITY) => {
                                Some(Part::Vanity(crate::space_settings::VANITY_SAVE))
                            }
                            Some(crate::custom_links::EMOJI) => d.emoji_save_part(),
                            Some(_) => Some(Part::CreateLink),
                            None => d.field.focused.then_some(Part::Primary),
                        };
                        if let Some(part) = part {
                            self.dialog_activate(part);
                        }
                    }
                    // The history's body scrolls from the keyboard too.
                    VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END
                        if d.kind == Kind::History =>
                    {
                        let page = d.body.3 - 2.0 * LINE;
                        d.scroll += match vk {
                            VK_UP => -LINE,
                            VK_DOWN => LINE,
                            VK_PRIOR => -page,
                            VK_NEXT => page,
                            VK_HOME => -f32::MAX / 2.0,
                            _ => f32::MAX / 2.0,
                        };
                        self.dialog_changed();
                    }
                    // New message's Enter with a typed username makes it a
                    // pill (someone known, else the lookup's answer); with
                    // nothing typed it opens the conversation (below).
                    VK_RETURN if d.kind == Kind::StartDirect && !ctrl && !d.draft().is_empty() => {
                        if let Some(live) = &mut self.live {
                            d.resolve_typed(live, false);
                        }
                        self.dialog_changed();
                    }
                    // Backspace in its empty text input removes the last pill.
                    VK_BACK
                        if d.kind == Kind::StartDirect
                            && d.field.focused
                            && !d.busy
                            && d.field.text.is_empty()
                            && d.field.comp.is_empty()
                            && !d.field.composing
                            && !d.chosen.is_empty() =>
                    {
                        d.remove_person(d.chosen.len() - 1);
                        self.dialog_changed();
                    }
                    // Ctrl+Enter saves, as in the egui client; Enter opens
                    // New message's conversation.
                    VK_RETURN
                        if ctrl
                            || matches!(
                                d.kind,
                                Kind::StartDirect
                                    | Kind::JoinInvite
                                    | Kind::CreateSpace
                                    | Kind::CreateChannel
                                    | Kind::Category
                                    | Kind::AddEmoji
                                    | Kind::TypingStatus
                                    | Kind::InboxReply
                            ) =>
                    {
                        self.dialog_activate(Part::Primary)
                    }
                    _ if d.kind == Kind::InvitePeople && d.number_key(hwnd, vk, ctrl, shift) => {
                        self.dialog_changed();
                    }
                    _ if ctrl && vk == VIRTUAL_KEY('A' as u16) && d.kind == Kind::Update => {
                        d.notes_select_all();
                        self.dirty.overlay = true;
                        self.need = true;
                    }
                    _ if ctrl && vk == VIRTUAL_KEY('C' as u16) => {
                        let notes = d.notes_selected();
                        let (a, b) = d.field.selection();
                        if !notes.is_empty() {
                            crate::set_clipboard(hwnd, &notes);
                        } else if b > a {
                            crate::set_clipboard(hwnd, &d.field.text[a..b]);
                        }
                    }
                    _ if d.field.focused
                        && d.enabled(Part::Field)
                        && d.field.edit_key(hwnd, vk, ctrl, shift, false) =>
                    {
                        // A new query highlights its best match.
                        if d.switcher() {
                            d.selected = 0;
                            d.scroll = 0.0;
                        }
                        self.dialog_changed();
                    }
                    _ => return Some(None),
                }
                done
            }
            WM_CHAR => {
                let c = wp.0 as u16;
                if d.schedule.is_some() && !ctrl && c >= 0x20 && c != 0x7f {
                    self.schedule_char(c);
                    return done;
                }
                if d.switcher() {
                    d.selected = 0;
                    d.scroll = 0.0;
                }
                // Expire after and Max uses take their own characters.
                if d.kind == Kind::InvitePeople
                    && !ctrl
                    && c >= 0x20
                    && c != 0x7f
                    && d.number_char(c)
                {
                    self.dialog_changed();
                    return done;
                }
                if matches!(
                    d.kind,
                    Kind::StartDirect
                        | Kind::Browse
                        | Kind::JoinInvite
                        | Kind::CreateSpace
                        | Kind::CreateChannel
                        | Kind::Category
                        | Kind::AddEmoji
                        | Kind::InvitePeople
                        | Kind::Roles
                        | Kind::TypingStatus
                        | Kind::InboxReply
                ) && d.field.focused
                    && d.enabled(Part::Field)
                    && !ctrl
                    && c >= 0x20
                    && c != 0x7f
                {
                    d.field.insert(&[c]);
                    self.dialog_changed();
                }
                done
            }
            _ => None,
        }
    }

    /// Redraws the menu and dialog surfaces when they changed.
    pub fn draw_overlays(&mut self, modal_open_before: bool) -> windows::core::Result<()> {
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        if self.viewer.is_some() {
            self.dialog_card_p.hide()?;
            if std::mem::take(&mut self.dirty.overlay) {
                let g = &self.g;
                match &self.menu {
                    Some(menu) => {
                        let (w, h) = menu.size();
                        self.menu_p.ensure(g, px(w), px(h))?;
                        self.menu_p
                            .offset((menu.x * s).round(), (menu.y * s).round())?;
                        self.menu_p.draw(s, |dc| menu.draw(g, dc))?;
                    }
                    None => self.menu_p.hide()?,
                }
            }
            return self.draw_viewer();
        }
        if !std::mem::take(&mut self.dirty.overlay) {
            return Ok(());
        }
        let g = &self.g;
        match &self.menu {
            Some(menu) => {
                let (w, h) = menu.size();
                self.menu_p.ensure(g, px(w), px(h))?;
                self.menu_p
                    .offset((menu.x * s).round(), (menu.y * s).round())?;
                self.menu_p.draw(s, |dc| menu.draw(g, dc))?;
            }
            None => self.menu_p.hide()?,
        }
        if let Some(e) = &self.attachment_editor {
            self.dialog_card_p.hide()?;
            let settle_bg = modal_open_before && self.dialog_p.surface.is_none();
            self.dialog_p.ensure(g, px(self.w), px(self.h))?;
            if settle_bg {
                self.dialog_p.offset_settled(0.0, 0.0)?;
            } else {
                self.dialog_p.offset(0.0, 0.0)?;
            }
            self.dialog_p.draw(s, |dc| e.draw(g, dc, self.w))?;
            return Ok(());
        }
        match &self.dialog {
            Some(d) => {
                let settle_bg = modal_open_before && self.dialog_p.surface.is_none();
                if settle_bg {
                    self.dialog_p.offset_settled(0.0, 0.0)?;
                } else {
                    self.dialog_p.offset(0.0, 0.0)?;
                }
                // The scrim: one colour stretched over the window (softer when Search anchors to header).
                let (scrim, base_alpha) = crate::theme::scrim();
                let scrim_alpha = if d.is_search_anchored() {
                    base_alpha.min(0.32)
                } else {
                    base_alpha
                };
                self.dialog_p.fill(
                    g,
                    s,
                    (0.0, 0.0, px(self.w), px(self.h)),
                    gfx::color(scrim, scrim_alpha),
                )?;
                let settle_card = modal_open_before && self.dialog_card_p.surface.is_none();
                if let Some(ent) = &self.dialog_card_p.entrance {
                    ent.set_kind(if d.is_search_anchored() {
                        crate::motion::Kind::Dropdown
                    } else {
                        crate::motion::Kind::Dialog
                    });
                }
                self.dialog_card_p.ensure(g, px(self.w), px(self.h))?;
                if settle_card {
                    self.dialog_card_p.offset_settled(0.0, 0.0)?;
                } else {
                    self.dialog_card_p.offset(0.0, 0.0)?;
                }
                let (w, h) = (self.w, self.h);
                // The forward chooser's original draws its pictures.
                let mut tex = crate::files::D2d(g.dc.clone());
                let mut media = self
                    .live
                    .as_mut()
                    .filter(|_| d.forwarding.is_some())
                    .map(|l| crate::files::Ctx::new(&mut l.media, &mut tex));
                self.dialog_card_p
                    .draw(s, |dc| d.draw(g, dc, w, h, media.as_mut()))?;
                // Each frame of the version link's hover fade and a
                // switch's slide.
                unsafe {
                    if d.release_moving() || d.slides.moving() {
                        SetTimer(Some(self.hwnd), crate::updates::TIMER_RELEASE, 16, None);
                    } else {
                        let _ = KillTimer(Some(self.hwnd), crate::updates::TIMER_RELEASE);
                    }
                }
                if media.is_some_and(|m| m.media.busy()) {
                    unsafe {
                        SetTimer(Some(self.hwnd), crate::TIMER_LIVE, 100, None);
                    }
                }
            }
            None => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), crate::updates::TIMER_RELEASE);
                }
                self.dialog_p.hide()?;
                self.dialog_card_p.hide()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, username: &str) -> core::Person {
        core::Person {
            admin: false,
            id: id.into(),
            username: username.into(),
            display_name: username.to_uppercase(),
            avatar_id: None,
            avatar_asset: None,
            avatar_url: None,
        }
    }

    fn new_message() -> Dialog {
        let mut d = Dialog::start_direct();
        d.me = Some("me".into());
        d
    }

    #[test]
    fn new_message_pills_count_people_other_than_you_and_a_typed_username() {
        let mut d = new_message();
        assert!(!d.enabled(Part::Primary), "nobody chosen or typed");
        assert_eq!(d.start_placeholder(), "@username");
        // One exact username typed is one person: a DM in one step.
        d.field.text = gfx::wide("bob");
        assert!(d.enabled(Part::Primary));
        assert_eq!(
            (d.start_others(), d.primary_label()),
            (1, "Open conversation")
        );
        // Too short to name anyone.
        d.field.text = gfx::wide("bo");
        assert!(!d.enabled(Part::Primary));
        d.field.text.clear();
        d.add_person(person("b", "bob"), None);
        assert_eq!(d.start_placeholder(), "Add someone else");
        assert_eq!(
            (d.start_others(), d.primary_label()),
            (1, "Open conversation")
        );
        // A typed username already a pill isn't counted twice.
        d.field.text = gfx::wide("bob");
        assert_eq!(d.start_others(), 1);
        d.field.text = gfx::wide("carol");
        assert_eq!((d.start_others(), d.primary_label()), (2, "Start group"));
        d.field.text.clear();
        // Your own pill doesn't count: you and Bob is a DM with Bob.
        d.add_person(person("me", "self"), None);
        assert_eq!(
            (d.start_others(), d.primary_label()),
            (1, "Open conversation")
        );
        assert_eq!(d.start_group_usernames(), ["bob"]);
    }

    #[test]
    fn new_message_adds_each_person_once_up_to_nine_and_removes_at_once() {
        let mut d = new_message();
        d.field.text = gfx::wide("bo");
        d.add_person(person("b", "bob"), None);
        assert!(d.draft().is_empty(), "choosing clears the text");
        assert!(d.field.focused, "and keeps focus for the next name");
        d.add_person(person("b", "bob"), None);
        assert_eq!(d.chosen.len(), 1, "no duplicate pills");
        for k in 1..20 {
            d.add_person(person(&k.to_string(), &format!("user{k}")), None);
        }
        assert_eq!(d.chosen.len(), MAX_PILLS);
        assert!(d.start_full());
        assert_eq!(
            d.start_placeholder(),
            caper_client::model::GROUP_FULL_PLACEHOLDER
        );
        d.remove_person(0);
        assert_eq!(d.chosen.len(), MAX_PILLS - 1);
        assert_eq!(d.chosen[0].username, "user1");
        assert!(!d.start_full());
    }

    #[test]
    fn stable_top_keeps_top_edge_steady_when_dialog_height_changes() {
        let mut slot = None;
        let initial = stable_top(&mut slot, 1280.0, 900.0, 300.0, 24.0);
        assert_eq!(initial, 300.0);
        // Inline error grows card downward: top stays put.
        assert_eq!(stable_top(&mut slot, 1280.0, 900.0, 360.0, 24.0), 300.0);
        // Clearing error shrinks card: top still stays put.
        assert_eq!(stable_top(&mut slot, 1280.0, 900.0, 300.0, 24.0), 300.0);
        // Overflowing bottom margin nudges up only enough to preserve margin.
        assert_eq!(stable_top(&mut slot, 1280.0, 900.0, 700.0, 24.0), 176.0);
        // Resizing the window re-centers cleanly.
        assert_eq!(stable_top(&mut slot, 1280.0, 800.0, 300.0, 24.0), 250.0);
    }
}
