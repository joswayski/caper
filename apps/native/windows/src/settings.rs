//! Settings, one card over the conversation with every client's sections
//! in order: Profile (Edit profile), Typing status (its preview and Edit
//! typing status, `typing_settings`), Appearance, Notifications (Do Not
//! Disturb, "Notify me about" and voice starting), Voice & audio (voice
//! messages and the Audio test, `audio`), Startup (launch at login),
//! Privacy & blocked accounts (and Delete account), About (the version,
//! updates and What's new) and Log out. Account choices save as soon as
//! they change and revert with an inline error (the shared `Notifications`
//! and the core's Account operations, kept in `Live`). Also the sidebar's
//! account footer: your avatar and name (Do Not Disturb's moon and menu),
//! and its gear, which opens Settings, with "Notifications" (and "Feedback"
//! for the feedback team) stacked above them in the same panel.
//!
//! The same card shows the notification inbox (egui's `activity_dialog`):
//! the filters, Unread only with the count, each notification (opening it
//! closes the inbox over its conversation; its check marks it read), and
//! Load more. The shared `caper_client::activity::Inbox` keeps its state.
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icon_motion;
use crate::icons::{self, Icon};
use crate::overlay::{Rect, Tone};
use crate::theme::*;
use crate::{App, EV_FOCUS, EV_SCREEN, text};
use audio::Mic;
use caper_client::activity::Filter;
use caper_client::dates::{DateFormat, TimeFormat};
use caper_client::model::{
    DELETE_ACCOUNT_URL, DM_PRIVACY, NotificationLevel, PRIVACY_URL, TERMS_URL,
};
use caper_client::notifications::{
    Change, PAUSE_PRESETS, PausePreset, Scope, Status, account_level_label,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;
use windows::Win32::Foundation::{LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

pub mod audio;
pub mod clicker;
pub mod preferences;
pub mod support;

const CARD_W: f32 = 560.0;
const SETTINGS_CARD_W: f32 = 760.0;
/// Fixed height for the tabbed Settings dialog so switching between categories
/// never resizes or shifts the card vertically.
const SETTINGS_CARD_H: f32 = 660.0;
/// Fixed height for async-loading and filter-tabbed pages (Notifications inbox,
/// What's new, Feedback, Audio test, Caper Clicker).
const FIXED_PAGE_H: f32 = 600.0;

fn card_height(page: Page, content_h: f32, h: f32) -> f32 {
    let min_h = HEAD_H + 40.0;
    let max_h = (h - 48.0).max(min_h);
    match page {
        Page::Settings => SETTINGS_CARD_H.min(max_h),
        Page::Inbox | Page::WhatsNew | Page::Feedback | Page::AudioTest | Page::Clicker => {
            FIXED_PAGE_H.min(max_h)
        }
        Page::Connection => (HEAD_H + content_h + PAD).clamp(min_h, max_h),
    }
}
const NAV_W: f32 = 188.0;
const NAV_ITEM_H: f32 = 34.0;
const PAD: f32 = 24.0;
/// The title row above the scrolling body.
const HEAD_H: f32 = 64.0;
const ROW_H: f32 = 32.0;
const BUTTON_H: f32 = 30.0;
/// An inbox filter's chip.
const CHIP_H: f32 = 28.0;
/// An inbox row's title width leaves this much for its time and check.
const ROW_SIDE: f32 = 104.0;
/// Refreshes the open inbox's times and polls it, as egui's repaint.
pub const TIMER_INBOX: usize = 11;
/// Settings' version reads "Copied" until this fires.
pub const TIMER_VERSION_COPIED: usize = 47;
/// Redraws Settings while a switch's knob slides.
pub const TIMER_SWITCH: usize = 52;
/// The gap around a section's separator.
const SECTION_GAP: f32 = 22.0;
/// Under the choices Do Not Disturb overrides while it is on.
const DND_PAUSED: &str = "Paused while Do Not Disturb is on.";
pub const LEVELS: [NotificationLevel; 3] = [
    NotificationLevel::All,
    NotificationLevel::Mentions,
    NotificationLevel::Nothing,
];
/// The sidebar's account footer: a card as tall as the one-line message
/// field and 16 above the bottom like it, so their edges line up across the
/// window, as web's and macOS's account panels. `FOOT_H` is the band the
/// account row reserves, card and bottom margin; an attached voice drawer
/// (`App::attached_call_h`) grows the card upward.
const FOOT_CARD_H: f32 = crate::composer::LINE + 2.0 * crate::composer::PAD;
const FOOT_MARGIN: f32 = 16.0;
pub const FOOT_H: f32 = FOOT_CARD_H + FOOT_MARGIN;
/// Rail footer tiles (`Notifications` and team-only `Feedback`), pinned to
/// the bottom of the 60 DIP Space Rail.
const RAIL_FOOT_ITEM: f32 = 38.0;
const RAIL_FOOT_GAP: f32 = 8.0;
const RAIL_FOOT_PITCH: f32 = RAIL_FOOT_ITEM + RAIL_FOOT_GAP;
const MENU_W: f32 = 232.0;
const MENU_ITEM_H: f32 = 32.0;
/// A menu's heading row above its items.
const MENU_HEAD_H: f32 = 30.0;
/// A menu's hairline separator row.
const MENU_SEP_H: f32 = 9.0;
/// A menu item with a second line under its label.
const MENU_DETAIL_H: f32 = 44.0;
/// The Profile & Status menu's "Edit profile…" item, after Do Not
/// Disturb's presets (`PAUSE_PRESETS`).
pub const MENU_EDIT_PROFILE: usize = PAUSE_PRESETS.len();
/// The Profile & Status menu's first status row (`Status::ALL`); Do Not
/// Disturb's row folds the presets like a space's Mute space.
const MENU_STATUS: usize = PAUSE_PRESETS.len() + 1;
/// The account bar's microphone and speaker buttons and their device chevrons,
/// between your name and the gear.
const FOOT_BUTTON_W: f32 = 28.0;
const FOOT_CHEVRON_W: f32 = 16.0;

/// The Profile & Status menu's status row `k`, if it is one.
fn menu_status(k: usize) -> Option<Status> {
    Status::ALL.get(k.checked_sub(MENU_STATUS)?).copied()
}

/// The Profile & Status menu's item `k`: a status, a Do Not Disturb
/// preset, or Edit profile.
fn menu_item(k: usize) -> &'static str {
    if k == MENU_EDIT_PROFILE {
        "Edit profile\u{2026}"
    } else if let Some(status) = menu_status(k) {
        status.label()
    } else {
        PAUSE_PRESETS.get(k).map_or("", |p| p.0)
    }
}

/// The account bar's quick controls, left to right.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FootButton {
    Mute,
    InputOptions,
    Deafen,
    OutputOptions,
}

impl FootButton {
    pub const ALL: [Self; 4] = [
        Self::Mute,
        Self::InputOptions,
        Self::Deafen,
        Self::OutputOptions,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// What the account bar's menu lists: Profile & Status (clicking your avatar
/// or name), or the microphones or speakers (a chevron).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuKind {
    DoNotDisturb,
    Input,
    Output,
}

/// A line of the account bar's menu, top to bottom.
#[derive(Clone, PartialEq, Debug)]
enum Line {
    Heading(String),
    Item(usize),
    /// An item with a second line (`App::account_item_detail`).
    Detailed(usize),
    Separator,
}

impl Line {
    fn height(&self) -> f32 {
        match self {
            Self::Heading(_) => MENU_HEAD_H,
            Self::Item(_) => MENU_ITEM_H,
            Self::Detailed(_) => MENU_DETAIL_H,
            Self::Separator => MENU_SEP_H,
        }
    }

    fn item(&self) -> Option<usize> {
        match self {
            Self::Item(k) | Self::Detailed(k) => Some(*k),
            _ => None,
        }
    }
}

fn contains((x, y, w, h): Rect, px: f32, py: f32) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SPart {
    Close,
    /// Returns to Settings from a sub-page (Audio test, Connection details, What's new, Clicker).
    Back,
    /// A line of text, by its place in the body.
    Text(usize),
    Launch,
    DismissStartup,
    /// Keep Caper running when the window closes (`caper_client::background`).
    KeepRunning,
    /// Quit Caper completely from Settings → System.
    Quit,
    VoiceSend,
    /// Voice & audio's Input volume and Output volume: the same volumes
    /// as the Audio test's `MicVolume` and `SpeakerVolume`.
    InputVolume,
    OutputVolume,
    /// Opens the Audio test sub-page (`Page::AudioTest`).
    AudioTest,
    CheckUpdates,
    WhatsNew,
    RetryHighlights,
    InstalledRevision,
    /// "Version 2026.11.19.3": copies one line for bug reports.
    CopyVersion,
    ReleaseRevision(usize),
    /// "See what changed on GitHub" under a version without highlights.
    Changes,
    Level(usize),
    VoiceStarted,
    RetryNotifications,
    Privacy(usize),
    RetryPrivacy,
    Unblock(usize),
    RetryBlocks,
    Delete,
    PrivacyPolicy,
    Terms,
    /// Profile's Edit profile, Do Not Disturb's switch, timed presets
    /// (`PAUSE_PRESETS`), and Log out.
    EditProfile,
    /// Typing status's "Edit typing status", which opens its dialog
    /// (`typing_settings`).
    TypingStatus,
    DndToggle,
    Pause(usize),
    Logout,
    /// The inbox: a filter (`Filter::ALL`), Unread only, a shown row
    /// (opens it), a row's mark read check, its Reply and React (rows you
    /// can answer), Load more and Retry.
    Filter(usize),
    UnreadOnly,
    Open(usize),
    MarkRead(usize),
    Reply(usize),
    React(usize),
    LoadMore,
    RetryInbox,
    /// The Audio test: a microphone or speaker choice (the system
    /// default first), Refresh devices, the three sliders, Test
    /// speakers, Test microphone, the input meter and a sample's Play.
    Input(usize),
    Output(usize),
    RefreshDevices,
    MicVolume,
    SpeakerVolume,
    Enhancement,
    SpeakerTest,
    MicTest,
    Meter,
    /// The natural (false) or enhanced sample toggle, plus Play/Stop transport.
    Sample(bool),
    SamplePlay,
    /// Sidebar category tab on `Page::Settings` (`Tab::ALL`).
    Tab(usize),
    Connection,
    CopyReport,
    FeedbackRefresh,
    FeedbackMore,
    FeedbackArchived,
    FeedbackOpen(usize),
    FeedbackArchive(usize),
    ThemeObsidian,
    ThemePaper,
    /// A date format, by its place in `DateFormat::ALL`.
    DateFormat(usize),
    /// A time format, by its place in `TimeFormat::ALL`.
    TimeFormat(usize),
    /// Interactive Squishy Caper mascot in Settings → About.
    AboutMascot,
    /// Interactive Squishy Caper canvas inside `Page::Clicker`.
    ClickerMascot,
    ClickerGolden,
    ClickerUpgrade(usize),
    ClickerGenerator(usize),
    /// The store's 1× / 10× / Max, by its place in `BuyMode::ALL`.
    ClickerBuyMode(usize),
    ClickerReset,
    ClickerResetCancel,
}

impl SPart {
    fn switch_text(self) -> (&'static str, &'static str) {
        match self {
            Self::VoiceSend => (
                "Send voice messages immediately",
                "Send as soon as you stop recording. When off, recordings stay in the composer so you can review them first.",
            ),
            Self::Launch => (
                "Launch at login",
                "Automatically open Caper when you sign in to your computer.",
            ),
            Self::KeepRunning => (
                caper_client::background::SETTING_TITLE,
                caper_client::background::SETTING_DETAIL,
            ),
            Self::VoiceStarted => (
                "When a voice call starts in a space",
                "Get notified when someone starts a voice call in one of your spaces.",
            ),
            _ => unreachable!("not a settings switch"),
        }
    }

    /// A stable number per part, for UI Automation's runtime ids.
    pub fn index(self) -> usize {
        match self {
            Self::Close => 0,
            Self::Launch => 1,
            Self::DismissStartup => 2,
            Self::VoiceStarted => 3,
            Self::RetryNotifications => 4,
            Self::RetryPrivacy => 5,
            Self::RetryBlocks => 6,
            Self::Delete => 7,
            Self::Level(k) => 8 + k,
            Self::Privacy(k) => 12 + k,
            Self::Filter(k) => 20 + k,
            Self::UnreadOnly => 30,
            Self::LoadMore => 31,
            Self::RetryInbox => 32,
            Self::RefreshDevices => 33,
            Self::MicVolume => 34,
            Self::SpeakerVolume => 35,
            Self::Enhancement => 36,
            Self::SpeakerTest => 37,
            Self::MicTest => 38,
            Self::Meter => 39,
            Self::Sample(e) => 40 + usize::from(e),
            Self::SamplePlay => 42,
            Self::Tab(k) => 94 + k,
            Self::VoiceSend => 43,
            Self::CheckUpdates => 44,
            Self::WhatsNew => 45,
            Self::RetryHighlights => 46,
            Self::InstalledRevision => 47,
            Self::InputVolume => 48,
            Self::OutputVolume => 50,
            Self::Connection => 49,
            Self::CopyReport => 51,
            Self::FeedbackRefresh => 52,
            Self::FeedbackMore => 53,
            Self::FeedbackArchived => 54,
            Self::CopyVersion => 55,
            Self::Changes => 56,
            Self::ThemeObsidian => 57,
            Self::ThemePaper => 58,
            Self::KeepRunning => 59,
            Self::EditProfile => 60,
            Self::Quit => 61,
            Self::TypingStatus => 90,
            Self::Back => 91,
            Self::DndToggle => 92,
            Self::AudioTest => 93,
            Self::Logout => 62,
            Self::Pause(k) => 63 + k,
            Self::DateFormat(k) => 70 + k,
            Self::TimeFormat(k) => 76 + k,
            Self::AboutMascot => 80,
            Self::ClickerMascot => 81,
            Self::ClickerGolden => 82,
            Self::ClickerReset => 83,
            Self::ClickerResetCancel => 84,
            Self::ClickerBuyMode(k) => 85 + k,
            Self::ClickerUpgrade(k) => 5000 + k,
            Self::ClickerGenerator(k) => 5100 + k,
            Self::FeedbackOpen(k) => 2_000_000 + 2 * k,
            Self::FeedbackArchive(k) => 2_000_001 + 2 * k,
            Self::ReleaseRevision(k) => 4000 + k,
            Self::Input(k) => 2000 + k,
            Self::Output(k) => 3000 + k,
            Self::Text(k) => 100 + k,
            Self::Unblock(k) => 1000 + k,
            Self::Open(k) => 1_000_000 + 2 * k,
            Self::MarkRead(k) => 1_000_001 + 2 * k,
            Self::Reply(k) => 3_000_000 + 2 * k,
            Self::React(k) => 3_000_001 + 2 * k,
            Self::PrivacyPolicy => 5200,
            Self::Terms => 5201,
        }
    }

    pub fn is_radio(self) -> bool {
        matches!(
            self,
            Self::Level(_)
                | Self::Privacy(_)
                | Self::Filter(_)
                | Self::Input(_)
                | Self::Output(_)
                | Self::DateFormat(_)
                | Self::TimeFormat(_)
                | Self::ClickerBuyMode(_)
        )
    }

    /// The input and output volumes, drawn as Fill bars.
    pub fn is_volume(self) -> bool {
        matches!(
            self,
            Self::MicVolume | Self::SpeakerVolume | Self::InputVolume | Self::OutputVolume
        )
    }

    pub fn is_slider(self) -> bool {
        matches!(
            self,
            Self::MicVolume
                | Self::SpeakerVolume
                | Self::Enhancement
                | Self::InputVolume
                | Self::OutputVolume
        )
    }

    pub fn is_toggle(self) -> bool {
        matches!(
            self,
            Self::Launch
                | Self::KeepRunning
                | Self::VoiceSend
                | Self::VoiceStarted
                | Self::DndToggle
                | Self::UnreadOnly
        )
    }

    fn is_button(self) -> bool {
        matches!(
            self,
            Self::DismissStartup
                | Self::Quit
                | Self::AudioTest
                | Self::CheckUpdates
                | Self::WhatsNew
                | Self::RetryHighlights
                | Self::InstalledRevision
                | Self::CopyVersion
                | Self::ReleaseRevision(_)
                | Self::Changes
                | Self::RetryNotifications
                | Self::RetryPrivacy
                | Self::RetryBlocks
                | Self::Unblock(_)
                | Self::LoadMore
                | Self::RetryInbox
                | Self::Reply(_)
                | Self::React(_)
                | Self::RefreshDevices
                | Self::SpeakerTest
                | Self::MicTest
                | Self::Sample(_)
                | Self::SamplePlay
                | Self::Tab(_)
                | Self::Connection
                | Self::CopyReport
                | Self::FeedbackRefresh
                | Self::FeedbackMore
                | Self::FeedbackArchived
                | Self::FeedbackOpen(_)
                | Self::FeedbackArchive(_)
                | Self::ThemeObsidian
                | Self::ThemePaper
                | Self::EditProfile
                | Self::TypingStatus
                | Self::Pause(_)
                | Self::Logout
                | Self::ClickerGolden
                | Self::ClickerReset
                | Self::ClickerResetCancel
        )
    }

    /// A button's leading icon, as web draws it.
    fn icon(self) -> Option<Icon> {
        match self {
            Self::CopyReport => Some(Icon::Copy),
            Self::Reply(_) => Some(Icon::Reply),
            Self::React(_) => Some(Icon::SmilePlus),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    Section,
    Label,
    Detail,
    Error,
    Code,
    /// A fixed-height update status row; the full text remains accessible.
    Status(bool),
    /// A blocked account: its avatar (or initials on this colour) before
    /// the name.
    Person(u32),
    /// An inbox row's title: who it is from.
    Title,
    /// Caper Clicker's centred lines: the big caper count, a muted note
    /// (rates, the tip) and a green line (banners, a squish's earnings).
    Hero,
    Center,
    Pop,
    /// A Caper Clicker badge card, unlocked or not: "name\ndescription".
    Badge(bool),
}

struct Item {
    part: SPart,
    /// Body-local, before scrolling.
    rect: Rect,
    text: String,
    style: Style,
    /// A person's initials and avatar.
    face: Option<(String, crate::avatars::Avatar)>,
}

/// What Settings shows, gathered from the app and the account each layout.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Snapshot {
    /// Launch at login as the OS has it; None when it can't change here.
    pub launch: Option<bool>,
    pub startup_error: Option<String>,
    /// Whether closing the window keeps Caper running; None without a
    /// connection, when closing always quits.
    pub keep_running: Option<bool>,
    pub voice_send: bool,
    pub updates: crate::updates::Check,
    pub highlights: Option<crate::updates::History>,
    /// Signed in: the account sections show.
    pub account: bool,
    pub level: Option<NotificationLevel>,
    pub voice_started: bool,
    /// Do Not Disturb's end ("Until 3:45 PM") while it is on, and why its
    /// last change failed.
    pub pause: Option<String>,
    pub pause_error: Option<String>,
    /// Your name, @username, colour, initials and avatar (Profile).
    pub me: Option<(String, String, u32, String, crate::avatars::Avatar)>,
    pub notify_load_error: Option<String>,
    pub notify_error: Option<String>,
    pub privacy: Option<String>,
    pub privacy_error: Option<String>,
    /// Your typing status as others see it, once loaded, and why loading
    /// or saving it failed.
    pub typing: Option<caper_client::typing_status::Indicator>,
    pub typing_error: Option<String>,
    /// Each blocked account's name, @username, colour, initials and avatar.
    pub blocks: Option<Vec<(String, String, u32, String, crate::avatars::Avatar)>>,
    pub blocks_error: Option<String>,
    pub block_busy: bool,
    pub block_error: Option<String>,
    /// The inbox page's state.
    pub inbox: Option<InboxSnap>,
    /// The Audio test's state.
    pub audio: Option<audio::AudioSnap>,
    /// Your input and output volume, for Voice & audio's sliders.
    pub volumes: Option<(u16, u16)>,
    /// Voice has statistics: Connection details can open.
    pub connection: bool,
    pub support: Option<support::Snapshot>,
    /// Audio diagnostics under the Audio test, for accounts with debugging
    /// on, while the microphone is captured (the test or a call).
    pub diagnostics: Option<String>,
    /// The version was just copied: it reads "Copied".
    pub version_copied: bool,
    pub theme_id: String,
    /// This device's date format.
    pub date_format: DateFormat,
    /// This device's time format.
    pub time_format: TimeFormat,
}

/// What the inbox shows (`Live::inbox_snapshot`).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct InboxSnap {
    /// The chosen filter's place in `Filter::ALL`.
    pub filter: usize,
    pub unread_only: bool,
    pub unread_count: u64,
    pub rows: Vec<InboxRow>,
    pub loading: bool,
    /// Said in place of rows: loading until the filter first answers, then
    /// the empty state's title (a poll keeps it).
    pub placeholder: Option<&'static str>,
    /// The empty state's line under its title.
    pub empty_detail: Option<&'static str>,
    /// The rows are the previous filter's, dimmed and inert until its page
    /// answers.
    pub stale: bool,
    pub error: Option<String>,
    /// Older notifications exist (Load more).
    pub more: bool,
    /// Retry can run: nothing loads and no read is in flight.
    pub retry: bool,
}

/// One notification as the inbox shows it.
#[derive(Clone, PartialEq, Debug)]
pub struct InboxRow {
    /// Its group's names: "A", "A and B" or "A and N others".
    pub actor: String,
    /// The check's accessible label.
    pub mark: String,
    pub unread: bool,
    pub time: String,
    /// What happened, for reactions, requests and invitations.
    pub description: Option<String>,
    pub body: String,
    /// Its space and channel.
    pub place: String,
    /// It offers Reply and React: its conversation takes your messages.
    pub answerable: bool,
}

/// Which card is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Settings,
    AudioTest,
    Inbox,
    WhatsNew,
    Feedback,
    Connection,
    Clicker,
}

/// Sidebar categories inside `Page::Settings`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Account,
    Appearance,
    Notifications,
    Voice,
    Privacy,
    System,
    About,
}

impl Tab {
    pub const ALL: [Self; 7] = [
        Self::Account,
        Self::Appearance,
        Self::Notifications,
        Self::Voice,
        Self::Privacy,
        Self::System,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Account => "Account",
            Self::Appearance => "Appearance",
            Self::Notifications => "Notifications",
            Self::Voice => "Voice & audio",
            Self::Privacy => "Privacy",
            Self::System => "System",
            Self::About => "About",
        }
    }

    pub fn visible(self, account: bool) -> bool {
        match self {
            Self::Account | Self::Notifications | Self::Privacy => account,
            Self::Appearance | Self::Voice | Self::System | Self::About => true,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Account => Icon::User,
            Self::Appearance => Icon::Palette,
            Self::Notifications => Icon::Bell,
            Self::Voice => Icon::Mic,
            Self::Privacy => Icon::Shield,
            Self::System => Icon::Monitor,
            Self::About => Icon::Info,
        }
    }
}

pub struct Settings {
    pub page: Page,
    pub tab: Tab,
    /// True when this sub-page was opened from Settings and shows a Back button.
    pub has_back: bool,
    /// Currently selected Voice studio comparison track: false = Natural, true = Enhanced.
    pub sample_mode: bool,
    /// Active drag-scrub fraction on the waveform canvas (suppresses playback snap-back).
    pub scrub: Option<f32>,
    /// Live Multi-strata waveform engine shared with chat voice messages.
    pub strata: RefCell<caper_client::voice_note::StrataMeter>,
    items: Vec<Item>,
    separators: Vec<f32>,
    /// Boxes behind parts of the body (body-local) and their borders.
    frames: Vec<(Rect, u32)>,
    pub snap: Snapshot,
    pub scroll: f32,
    content_h: f32,
    pub hover: Option<SPart>,
    pub pressed: Option<SPart>,
    /// `focus` came from a click or from opening, not the keyboard: as
    /// web's `:focus-visible`, the ring waits until Tab moves it.
    pub pointer_focus: bool,
    pub focus: Option<SPart>,
    /// Client DIPs: the card, left nav rail (on Settings), and its scrolling body.
    card: Rect,
    nav: Rect,
    body: Rect,
    /// The card's top as first laid out for this page and window size.
    top: Option<(Page, f32, f32, f32)>,
    /// Launch at login as last read or set, and why reading or changing it
    /// failed.
    pub launch: bool,
    pub startup_error: Option<String>,
    pub notice: String,
    /// The version reads "Copied" until `TIMER_VERSION_COPIED`.
    pub version_copied: bool,
    pub slides: Slides<SPart>,
    /// Body-local Y of the Sound check header row for live clock placement.
    pub(super) audio_clock_y: f32,
    pub about_squishy: caper_client::squishy::SquishyCaper,
    pub about_squishy_batcher: caper_client::squishy::SquishBatcher,
    pub about_squishy_last: Option<std::time::Instant>,
    pub clicker: Option<clicker::ClickerState>,
}

impl Settings {
    pub fn new(launch: bool, startup_error: Option<String>) -> Self {
        Self {
            page: Page::Settings,
            tab: Tab::Account,
            has_back: false,
            sample_mode: false,
            scrub: None,
            strata: RefCell::new(caper_client::voice_note::StrataMeter::new(
                caper_client::voice_note::StrataTheme::Prismatic,
            )),
            items: Vec::new(),
            separators: Vec::new(),
            frames: Vec::new(),
            snap: Snapshot::default(),
            scroll: 0.0,
            content_h: 0.0,
            hover: None,
            pressed: None,
            pointer_focus: true,
            focus: Some(SPart::Close),
            card: (0.0, 0.0, 0.0, 0.0),
            nav: (0.0, 0.0, 0.0, 0.0),
            body: (0.0, 0.0, 0.0, 0.0),
            top: None,
            launch,
            startup_error,
            notice: String::new(),
            version_copied: false,
            slides: Slides::default(),
            audio_clock_y: 0.0,
            about_squishy: caper_client::squishy::SquishyCaper::new(!crate::files::motion()),
            about_squishy_batcher: Default::default(),
            about_squishy_last: None,
            clicker: None,
        }
    }

    /// The notification inbox.
    pub fn inbox() -> Self {
        Self {
            page: Page::Inbox,
            ..Self::new(false, None)
        }
    }

    pub fn enabled(&self, part: SPart) -> bool {
        let s = &self.snap;
        let inbox = s.inbox.as_ref();
        let audio = s.audio.as_ref();
        match part {
            SPart::FeedbackRefresh | SPart::FeedbackMore => {
                matches!(
                    &s.support,
                    Some(support::Snapshot::Feedback { busy: false, .. })
                )
            }
            SPart::Launch => s.launch.is_some(),
            SPart::KeepRunning => s.keep_running.is_some(),
            SPart::VoiceSend | SPart::WhatsNew => s.highlights.is_some(),
            SPart::CheckUpdates => {
                s.updates.can_check && s.updates.status != caper_client::updates::Status::Checking
            }
            SPart::RetryHighlights => s.highlights.as_ref().is_some_and(|h| !h.loading),
            // Not while saving: a change made then waits its turn
            // (`Notifications::begin`), and greying the group out flashes it.
            SPart::Level(_) | SPart::VoiceStarted | SPart::DndToggle | SPart::Pause(_) => {
                s.level.is_some()
            }
            SPart::Privacy(_) => s.privacy.is_some(),
            SPart::Unblock(_) => !s.block_busy,
            SPart::Open(_) | SPart::MarkRead(_) | SPart::Reply(_) | SPart::React(_) => {
                inbox.is_some_and(|i| !i.stale)
            }
            SPart::LoadMore => inbox.is_some_and(|i| !i.loading),
            SPart::RetryInbox => inbox.is_some_and(|i| i.retry),
            SPart::Input(_) | SPart::Output(_) => audio.is_some_and(|a| {
                !matches!(a.mic, Mic::Preparing | Mic::Recording | Mic::Finishing)
            }),
            SPart::RefreshDevices => audio.is_some_and(|a| !a.refreshing),
            SPart::Enhancement => {
                audio.is_some_and(|a| !matches!(a.mic, Mic::Recording | Mic::Finishing))
            }
            SPart::MicTest => {
                audio.is_some_and(|a| !matches!(a.mic, Mic::Preparing | Mic::Finishing))
            }
            SPart::SamplePlay | SPart::Sample(_) => audio.is_some_and(|a| {
                a.recorded.is_some_and(|(_, silent)| !silent)
                    && !matches!(a.mic, Mic::Preparing | Mic::Recording | Mic::Finishing)
            }),
            SPart::ClickerUpgrade(k) => self.clicker.as_ref().is_some_and(|c| {
                c.game
                    .visible_upgrades()
                    .get(k)
                    .is_some_and(|u| c.game.capers >= u.cost)
            }),
            SPart::ClickerGenerator(k) => self.clicker.as_ref().is_some_and(|c| {
                caper_client::clicker::GENERATORS
                    .get(k)
                    .is_some_and(|g| c.game.offer(g, c.buy_mode).affordable)
            }),
            SPart::Meter => false,
            _ => true,
        }
    }

    /// Whether a radio is chosen or a switch or box is on.
    pub fn checked(&self, part: SPart) -> bool {
        let s = &self.snap;
        match part {
            SPart::Launch => s.launch.unwrap_or(false),
            SPart::KeepRunning => s.keep_running.unwrap_or(false),
            SPart::VoiceSend => s.voice_send,
            SPart::VoiceStarted => s.voice_started,
            SPart::DndToggle => s.pause.is_some(),
            SPart::Level(k) => s.level == Some(LEVELS[k]),
            SPart::Privacy(k) => s.privacy.as_deref() == Some(DM_PRIVACY[k].0),
            SPart::DateFormat(k) => s.date_format == DateFormat::ALL[k],
            SPart::TimeFormat(k) => s.time_format == TimeFormat::ALL[k],
            SPart::Filter(k) => s.inbox.as_ref().is_some_and(|i| i.filter == k),
            SPart::UnreadOnly => s.inbox.as_ref().is_some_and(|i| i.unread_only),
            SPart::Input(k) => s.audio.as_ref().is_some_and(|a| a.input == Some(k)),
            SPart::Output(k) => s.audio.as_ref().is_some_and(|a| a.output == Some(k)),
            SPart::ClickerBuyMode(k) => self
                .clicker
                .as_ref()
                .is_some_and(|c| caper_client::clicker::BuyMode::ALL.get(k) == Some(&c.buy_mode)),
            _ => false,
        }
    }

    /// Visible sidebar tabs on `Page::Settings`.
    fn visible_tabs(&self) -> Vec<(usize, Tab)> {
        if self.page != Page::Settings {
            return Vec::new();
        }
        Tab::ALL
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, t)| t.visible(self.snap.account))
            .collect()
    }

    /// The parts shown, in reading order, Back (when shown), Close, sidebar tabs, then body items.
    fn sidebar_logout(&self) -> bool {
        self.page == Page::Settings && self.nav.2 > 0.0 && self.snap.account
    }

    pub fn parts(&self) -> Vec<SPart> {
        self.has_back
            .then_some(SPart::Back)
            .into_iter()
            .chain(std::iter::once(SPart::Close))
            .chain(self.visible_tabs().into_iter().map(|(k, _)| SPart::Tab(k)))
            .chain(self.sidebar_logout().then_some(SPart::Logout))
            .chain(self.items.iter().map(|i| i.part))
            .collect()
    }

    /// A part's accessible name: its text or label.
    pub fn name(&self, part: SPart) -> String {
        match part {
            SPart::Back => "Back to settings".into(),
            SPart::DndToggle => "Do Not Disturb".into(),
            SPart::Logout => "Log out".into(),
            SPart::Tab(k) => Tab::ALL
                .get(k)
                .map_or_else(String::new, |t| t.label().into()),
            SPart::Close if self.page == Page::AudioTest => "Close audio test".into(),
            SPart::Close if self.page == Page::Inbox => "Close notifications".into(),
            SPart::Close if self.page == Page::WhatsNew => "Close What’s new".into(),
            SPart::Close if self.page == Page::Feedback => "Close feedback".into(),
            SPart::Close if self.page == Page::Connection => "Close connection details".into(),
            SPart::Close if self.page == Page::Clicker => "Close Caper Clicker".into(),
            SPart::Close => "Close settings".into(),
            SPart::AboutMascot => "Squishy Caper".into(),
            SPart::CopyVersion if !self.snap.version_copied => {
                caper_client::updates::InstalledVersion::current().accessible_name
            }
            _ => self
                .items
                .iter()
                .find(|i| i.part == part)
                .map(|i| i.text.clone())
                .unwrap_or_default(),
        }
    }

    /// A part's rectangle in client DIPs, as scrolled.
    pub fn part_rect(&self, part: SPart) -> Option<Rect> {
        if part == SPart::Back {
            if !self.has_back {
                return None;
            }
            let (cx, cy, _, _) = self.card;
            return Some((cx + PAD - 6.0, cy + 18.0, 28.0, 28.0));
        }
        if part == SPart::Close {
            let (cx, cy, cw, _) = self.card;
            return Some((cx + cw - PAD - 28.0 + 6.0, cy + 18.0, 28.0, 28.0));
        }
        if let SPart::Tab(k) = part {
            if self.page != Page::Settings || self.nav.2 <= 0.0 {
                return None;
            }
            let pos = self.visible_tabs().iter().position(|(idx, _)| *idx == k)?;
            let (nx, ny, nw, _) = self.nav;
            return Some((
                nx + 10.0,
                ny + 10.0 + pos as f32 * (NAV_ITEM_H + 4.0),
                nw - 20.0,
                NAV_ITEM_H,
            ));
        }
        if part == SPart::Logout && self.sidebar_logout() {
            let (nx, ny, nw, nh) = self.nav;
            return Some((
                nx + 10.0,
                ny + nh - NAV_ITEM_H - 12.0,
                nw - 20.0,
                NAV_ITEM_H,
            ));
        }
        let item = self.items.iter().find(|i| i.part == part)?;
        Some(self.client(item.rect))
    }

    fn client(&self, (x, y, w, h): Rect) -> Rect {
        let (bx, by, _, _) = self.body;
        (bx + PAD + x, by + y - self.scroll, w, h)
    }

    /// The enabled control under (x, y).
    pub fn hit(&self, x: f32, y: f32) -> Option<SPart> {
        if self
            .part_rect(SPart::Back)
            .is_some_and(|r| contains(r, x, y))
        {
            return Some(SPart::Back);
        }
        if self
            .part_rect(SPart::Close)
            .is_some_and(|r| contains(r, x, y))
        {
            return Some(SPart::Close);
        }
        for (k, _) in self.visible_tabs() {
            let part = SPart::Tab(k);
            if self.part_rect(part).is_some_and(|r| contains(r, x, y)) {
                return Some(part);
            }
        }
        if self.sidebar_logout()
            && self
                .part_rect(SPart::Logout)
                .is_some_and(|r| contains(r, x, y))
        {
            return Some(SPart::Logout);
        }
        if !contains(self.body, x, y) {
            return None;
        }
        // Last first: an inbox row's check lies on the row.
        self.items
            .iter()
            .rev()
            .filter(|i| !matches!(i.part, SPart::Text(_) | SPart::Meter) && self.enabled(i.part))
            .find(|i| contains(self.client(i.rect), x, y))
            .map(|i| i.part)
    }

    pub fn on_card(&self, x: f32, y: f32) -> bool {
        contains(self.card, x, y)
    }

    fn max_scroll(&self) -> f32 {
        (self.content_h - self.body.3).max(0.0)
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll());
    }

    pub fn focus_part(&mut self, part: SPart) {
        if !self.enabled(part) {
            return;
        }
        self.focus = Some(part);
        self.pointer_focus = false;
        if let Some(item) = self.items.iter().find(|i| i.part == part) {
            let (_, top, _, height) = item.rect;
            if top < self.scroll {
                self.scroll = top;
            }
            if top + height > self.scroll + self.body.3 {
                self.scroll = top + height - self.body.3;
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        }
    }

    fn tab(&mut self, backwards: bool) {
        let parts: Vec<_> = self
            .parts()
            .into_iter()
            .filter(|p| !matches!(p, SPart::Text(_) | SPart::Meter) && self.enabled(*p))
            .collect();
        if parts.is_empty() {
            return;
        }
        let current = self.focus.and_then(|p| parts.iter().position(|v| *v == p));
        let next = match (current, backwards) {
            (Some(i), true) => (i + parts.len() - 1) % parts.len(),
            (Some(i), false) => (i + 1) % parts.len(),
            (None, true) => parts.len() - 1,
            (None, false) => 0,
        };
        self.focus_part(parts[next]);
    }

    /// Lays the card out for a `w` × `h` window.
    pub fn relayout(&mut self, g: &Gfx, snap: Snapshot, w: f32, h: f32) -> Result<()> {
        if self.page == Page::Settings && !self.tab.visible(snap.account) {
            self.tab = Tab::Appearance;
        }
        let target_w = if self.page == Page::Settings {
            SETTINGS_CARD_W
        } else {
            CARD_W
        };
        let card_w = target_w.min(w - 48.0).max(280.0);
        let nav_w = if self.page == Page::Settings && card_w >= 540.0 {
            NAV_W
        } else {
            0.0
        };
        let inner = (card_w - nav_w - 2.0 * PAD).max(200.0);
        let mut b = Builder {
            g,
            inner,
            // Top breathing room below the dialog header hairline so top controls
            // (such as Voice & audio's Refresh button) never touch it.
            y: 14.0,
            items: Vec::new(),
            separators: Vec::new(),
            frames: Vec::new(),
            texts: 0,
            audio_clock_y: 0.0,
        };
        if let (Page::Inbox, Some(inbox)) = (self.page, &snap.inbox) {
            b.inbox(inbox)?;
        } else if self.page == Page::Settings {
            b.settings(&snap, self.tab, nav_w > 0.0, self.sample_mode, &self.notice)?;
        } else if self.page == Page::AudioTest {
            if let Some(a) = &snap.audio {
                b.audio(a, self.sample_mode)?;
            }
            if let Some(json) = &snap.diagnostics {
                b.separator();
                b.text("Audio diagnostics", Style::Section)?;
                b.y += 4.0;
                b.text(
                    "Local diagnostics only. No audio, device identifiers, or credentials. Nothing is uploaded.",
                    Style::Detail,
                )?;
                b.y += 8.0;
                b.button(SPart::CopyReport, "Copy diagnostics")?;
                if !self.notice.is_empty() {
                    b.text(&self.notice, Style::Detail)?;
                }
                b.text(json, Style::Code)?;
            }
        } else if let (Page::Clicker, Some(clicker)) = (self.page, &self.clicker) {
            b.clicker(clicker)?;
        } else if let (Page::WhatsNew, Some(history)) = (self.page, &snap.highlights) {
            b.highlights(history)?;
        } else if let Some(support) = &snap.support {
            b.support(support)?;
            if !self.notice.is_empty() {
                b.text(&self.notice, Style::Detail)?;
            }
        }
        let mut content_h = b.y;
        let card_h = card_height(self.page, content_h, h);
        // About's legal links rest on the pane's bottom edge, centered on Log
        // out's row (12 above the card's bottom), unless the content reaches it.
        let about = self.page == Page::Settings && self.tab == Tab::About;
        let body_bottom = if about { 12.0 } else { PAD };
        if about {
            let center = card_h - HEAD_H - 12.0 - NAV_ITEM_H / 2.0;
            for item in &mut b.items {
                if matches!(item.part, SPart::PrivacyPolicy | SPart::Terms) {
                    item.rect.1 = item.rect.1.max(center - item.rect.3 / 2.0);
                    content_h = content_h.max(item.rect.1 + item.rect.3);
                }
            }
        }
        let cx = ((w - card_w) / 2.0).round();
        let cy = match self.top {
            Some((page, tw, th, top))
                if page == self.page && tw == w && th == h && card_h <= h - top - 24.0 =>
            {
                top
            }
            _ => ((h - card_h) / 2.0).max(24.0).round(),
        };
        self.top = Some((self.page, w, h, cy));
        self.card = (cx, cy, card_w, card_h);
        self.nav = (cx, cy + HEAD_H, nav_w, card_h - HEAD_H);
        self.body = (
            cx + nav_w,
            cy + HEAD_H,
            card_w - nav_w,
            card_h - HEAD_H - body_bottom,
        );
        self.items = b.items;
        self.separators = b.separators;
        self.frames = b.frames;
        self.audio_clock_y = b.audio_clock_y;
        self.content_h = content_h;
        self.snap = snap;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        Ok(())
    }
}

impl Builder<'_> {
    /// Settings' active category pane.
    fn settings(
        &mut self,
        snap: &Snapshot,
        tab: Tab,
        has_sidebar: bool,
        sample_mode: bool,
        notice: &str,
    ) -> Result<()> {
        const CARD_PAD: f32 = 14.0;
        let b = self;
        let inner = b.inner;
        let card_inner = (inner - 2.0 * CARD_PAD).max(160.0);
        match tab {
            Tab::Account if snap.account => {
                b.text("Profile", Style::Section)?;
                b.y += 8.0;
                if let Some((name, username, color, initials, avatar)) = &snap.me {
                    b.profile(name, username, *color, initials, avatar)?;
                }
                b.y += 18.0;
                b.text("Typing status", Style::Section)?;
                b.y += 8.0;
                let typing_top = b.y;
                b.y += CARD_PAD;
                let edit_w = b.width("Edit typing status", Style::Label)? + 24.0;
                let text_w = (card_inner - edit_w - 12.0).max(120.0);
                let preview_line = match &snap.typing {
                    Some(shown) => {
                        let mut line = shown.emojis.concat();
                        if !line.is_empty() {
                            line.push(' ');
                        }
                        line.push_str(&shown.label);
                        (line, Style::Label)
                    }
                    None if snap.typing_error.is_none() => {
                        ("Loading\u{2026}".into(), Style::Detail)
                    }
                    None => (String::new(), Style::Detail),
                };
                let note =
                    "Add emoji and swap \u{201c}is typing\u{2026}\u{201d} for a word of your own.";
                let ph = if preview_line.0.is_empty() {
                    0.0
                } else {
                    b.measure(&preview_line.0, preview_line.1, text_w)?
                };
                let nh = b.measure(note, Style::Detail, text_w)?;
                let left_h = (ph + if ph > 0.0 { 4.0 } else { 0.0 } + nh).max(BUTTON_H);
                if ph > 0.0 {
                    b.items.push(Item {
                        part: SPart::Text(b.texts),
                        rect: (CARD_PAD, b.y, text_w, ph),
                        text: preview_line.0,
                        style: preview_line.1,
                        face: None,
                    });
                    b.texts += 1;
                }
                b.items.push(Item {
                    part: SPart::Text(b.texts),
                    rect: (
                        CARD_PAD,
                        b.y + ph + if ph > 0.0 { 4.0 } else { 0.0 },
                        text_w,
                        nh,
                    ),
                    text: note.into(),
                    style: Style::Detail,
                    face: None,
                });
                b.texts += 1;
                b.push(
                    SPart::TypingStatus,
                    (
                        inner - CARD_PAD - edit_w,
                        b.y + (left_h - BUTTON_H) / 2.0,
                        edit_w,
                        BUTTON_H,
                    ),
                    "Edit typing status",
                );
                b.y += left_h;
                if let Some(e) = &snap.typing_error {
                    b.y += 8.0;
                    let eh = b.measure(e, Style::Error, card_inner)?;
                    b.items.push(Item {
                        part: SPart::Text(b.texts),
                        rect: (CARD_PAD, b.y, card_inner, eh),
                        text: e.clone(),
                        style: Style::Error,
                        face: None,
                    });
                    b.texts += 1;
                    b.y += eh;
                }
                b.y += CARD_PAD;
                b.frames.push((
                    (0.0, typing_top, inner, b.y - typing_top),
                    crate::theme::border(),
                ));
                if !has_sidebar {
                    b.separator();
                    b.button(SPart::Logout, "Log out")?;
                }
            }
            Tab::Appearance | Tab::Account => {
                b.text("Appearance", Style::Section)?;
                b.y += 4.0;
                b.text("Choose how Caper looks on this device.", Style::Detail)?;
                b.y += 12.0;
                let card_gap = 12.0;
                let card_w = (inner - card_gap) / 2.0;
                let card_h = 98.0;
                for (i, (part, label)) in
                    [(SPart::ThemeObsidian, "Dark"), (SPart::ThemePaper, "Light")]
                        .into_iter()
                        .enumerate()
                {
                    let x = i as f32 * (card_w + card_gap);
                    b.items.push(Item {
                        part,
                        rect: (x, b.y, card_w, card_h),
                        text: label.into(),
                        style: Style::Label,
                        face: None,
                    });
                }
                b.y += card_h + 20.0;
                b.text("Date format", Style::Label)?;
                b.y += 4.0;
                let today = chrono::Local::now().date_naive();
                for (k, format) in DateFormat::ALL.into_iter().enumerate() {
                    if !format.listed(snap.date_format) {
                        continue;
                    }
                    b.row(
                        SPart::DateFormat(k),
                        &format!("{} \u{b7} {}", format.label(), format.example(today)),
                    );
                    if format == DateFormat::Auto {
                        b.text(
                            &format!(
                                "Using {} \u{2014} follows Windows Region settings.",
                                format.order().label()
                            ),
                            Style::Detail,
                        )?;
                    }
                }
                b.y += 18.0;
                b.text("Time format", Style::Label)?;
                b.y += 4.0;
                for (k, format) in TimeFormat::ALL.into_iter().enumerate() {
                    if !format.listed(snap.time_format) {
                        continue;
                    }
                    b.row(
                        SPart::TimeFormat(k),
                        &format!("{} \u{b7} {}", format.label(), format.example()),
                    );
                    if format == TimeFormat::Auto {
                        b.text(
                            &format!(
                                "Using {} \u{2014} follows Windows Region settings.",
                                format.clock().label()
                            ),
                            Style::Detail,
                        )?;
                    }
                }
            }
            Tab::Notifications if snap.account => {
                b.text("Notifications", Style::Section)?;
                b.y += 10.0;
                let dnd_top = b.y;
                b.y += CARD_PAD;
                let dnd_note = match (&snap.pause, snap.level) {
                    (Some(until), _) => format!("On \u{b7} {until}"),
                    (None, Some(_)) => {
                        "Pause notifications across all your devices. Unread counts still update."
                            .into()
                    }
                    (None, None) => "Loading\u{2026}".into(),
                };
                let title_h = b.measure("Do Not Disturb", Style::Label, card_inner - 56.0)?;
                let note_h = b.measure(
                    "Pause notifications across all your devices. Unread counts still update.",
                    Style::Detail,
                    card_inner - 56.0,
                )?;
                let toggle_h = (title_h + 2.0 + note_h).max(ROW_H);
                b.items.push(Item {
                    part: SPart::DndToggle,
                    rect: (CARD_PAD, b.y, card_inner, toggle_h),
                    text: dnd_note,
                    style: Style::Label,
                    face: None,
                });
                b.y += toggle_h + 12.0;
                if snap.pause.is_some() {
                    let info = "Notifications are paused across your devices.";
                    let info_h = b.measure(info, Style::Detail, card_inner)?;
                    b.items.push(Item {
                        part: SPart::Text(b.texts),
                        rect: (
                            CARD_PAD,
                            b.y + (BUTTON_H - info_h).max(0.0) / 2.0,
                            card_inner,
                            info_h,
                        ),
                        text: info.into(),
                        style: Style::Detail,
                        face: None,
                    });
                    b.texts += 1;
                    b.y += BUTTON_H.max(info_h);
                } else {
                    let mut x = CARD_PAD;
                    let right = inner - CARD_PAD;
                    for (k, (label, preset)) in PAUSE_PRESETS.iter().enumerate() {
                        if matches!(preset, PausePreset::Forever) {
                            continue;
                        }
                        let w = b.width(label, Style::Label)? + 20.0;
                        if x > CARD_PAD && x + w > right {
                            x = CARD_PAD;
                            b.y += BUTTON_H + 8.0;
                        }
                        b.push(SPart::Pause(k), (x, b.y, w, BUTTON_H), label);
                        x += w + 6.0;
                    }
                    b.y += BUTTON_H;
                }
                if let Some(e) = &snap.pause_error {
                    b.y += 8.0;
                    let eh = b.measure(e, Style::Error, card_inner)?;
                    b.items.push(Item {
                        part: SPart::Text(b.texts),
                        rect: (CARD_PAD, b.y, card_inner, eh),
                        text: e.clone(),
                        style: Style::Error,
                        face: None,
                    });
                    b.texts += 1;
                    b.y += eh;
                }
                b.y += CARD_PAD;
                b.frames
                    .push(((0.0, dnd_top, inner, b.y - dnd_top), crate::theme::border()));
                b.y += 18.0;
                b.text("Notify me about", Style::Label)?;
                if snap.pause.is_some() {
                    b.text(DND_PAUSED, Style::Detail)?;
                }
                b.y += 4.0;
                for (k, level) in LEVELS.iter().enumerate() {
                    b.row(SPart::Level(k), account_level_label(*level));
                }
                b.y += 12.0;
                b.switch_row(SPart::VoiceStarted)?;
                if snap.pause.is_some() {
                    b.y += 2.0;
                    b.text(DND_PAUSED, Style::Detail)?;
                }
                if snap.level.is_none()
                    && let Some(e) = &snap.notify_load_error
                {
                    b.y += 6.0;
                    b.text(e, Style::Error)?;
                    b.button(SPart::RetryNotifications, "Try again")?;
                }
                if let Some(e) = &snap.notify_error {
                    b.y += 6.0;
                    b.text(e, Style::Error)?;
                }
            }
            Tab::Voice => {
                if let Some(a) = &snap.audio {
                    b.audio(a, sample_mode)?;
                }
                b.separator();
                b.text("Voice messages", Style::Section)?;
                b.y += 8.0;
                b.switch_row(SPart::VoiceSend)?;
                if snap.connection {
                    b.y += 12.0;
                    b.button(SPart::Connection, "Connection details")?;
                }
                if let Some(json) = &snap.diagnostics {
                    b.separator();
                    b.text("Audio diagnostics", Style::Section)?;
                    b.y += 4.0;
                    b.text(
                        "Local diagnostics only. No audio, device identifiers, or credentials. Nothing is uploaded.",
                        Style::Detail,
                    )?;
                    b.y += 8.0;
                    b.button(SPart::CopyReport, "Copy diagnostics")?;
                    if !notice.is_empty() {
                        b.text(notice, Style::Detail)?;
                    }
                    b.text(json, Style::Code)?;
                }
            }
            Tab::Privacy if snap.account => {
                b.text("Privacy & blocked accounts", Style::Section)?;
                b.y += 8.0;
                b.text("Who can message you", Style::Label)?;
                b.y += 4.0;
                for (k, (_, label, detail)) in DM_PRIVACY.iter().enumerate() {
                    b.row(SPart::Privacy(k), label);
                    if let Some(detail) = detail {
                        b.text(detail, Style::Detail)?;
                    }
                }
                if let Some(e) = &snap.privacy_error {
                    b.y += 6.0;
                    b.text(e, Style::Error)?;
                    if snap.privacy.is_none() {
                        b.button(SPart::RetryPrivacy, "Try again")?;
                    }
                }
                b.y += 18.0;
                b.text("Blocked accounts", Style::Label)?;
                b.y += 6.0;
                match &snap.blocks {
                    None if snap.blocks_error.is_none() => {
                        b.text("Loading\u{2026}", Style::Detail)?
                    }
                    None => {}
                    Some(list) if list.is_empty() => {
                        if snap.blocks_error.is_none() {
                            b.text("You haven\u{2019}t blocked anyone.", Style::Detail)?;
                        }
                    }
                    Some(list) => {
                        for (k, (name, username, color, initials, avatar)) in
                            list.iter().enumerate()
                        {
                            b.person(k, name, username, *color, initials, avatar)?;
                        }
                    }
                }
                if let Some(e) = &snap.blocks_error {
                    b.text(e, Style::Error)?;
                    b.button(SPart::RetryBlocks, "Try again")?;
                }
                if let Some(e) = &snap.block_error {
                    b.text(e, Style::Error)?;
                }
                b.y += 14.0;
                let dh = b.measure("Delete account", Style::Label, inner)?;
                let dw = b.width("Delete account", Style::Label)?;
                b.items.push(Item {
                    part: SPart::Delete,
                    rect: (0.0, b.y, dw, dh),
                    text: "Delete account".into(),
                    style: Style::Error,
                    face: None,
                });
                b.y += dh;
            }
            Tab::System => {
                b.text("System", Style::Section)?;
                b.y += 8.0;
                b.switch_row(SPart::Launch)?;
                if let Some(e) = &snap.startup_error {
                    b.y += 6.0;
                    b.text(e, Style::Error)?;
                    b.y += 4.0;
                    b.button(SPart::DismissStartup, "Dismiss")?;
                }
                b.y += 12.0;
                b.switch_row(SPart::KeepRunning)?;
                b.y += 16.0;
                b.button(SPart::Quit, "Quit Caper")?;
            }
            Tab::About | Tab::Notifications | Tab::Privacy => {
                b.text("About", Style::Section)?;
                b.y += 6.0;
                let installed = caper_client::updates::InstalledVersion::current();
                if installed.copy_text.is_none() {
                    b.text(&installed.label, Style::Label)?;
                } else {
                    let label = if snap.version_copied {
                        caper_client::updates::VERSION_COPIED
                    } else {
                        installed.label.as_str()
                    };
                    let h = b.measure(label, Style::Label, b.inner)?.max(22.0);
                    let w = b.width(label, Style::Label)? + 22.0;
                    b.items.push(Item {
                        part: SPart::CopyVersion,
                        rect: (0.0, b.y + 4.0, w, h),
                        text: label.into(),
                        style: Style::Label,
                        face: None,
                    });
                    b.y += h + 12.0;
                }
                let mut x = 0.0;
                for (part, label) in [
                    (SPart::CheckUpdates, "Check for updates"),
                    (SPart::WhatsNew, "What’s new"),
                ] {
                    let w = b.width(label, Style::Label)? + 24.0;
                    b.items.push(Item {
                        part,
                        rect: (x, b.y, w, BUTTON_H),
                        text: label.into(),
                        style: Style::Label,
                        face: None,
                    });
                    x += w + 8.0;
                }
                b.y += BUTTON_H + 8.0;
                let (message, error) = snap.updates.message();
                if !message.is_empty() {
                    b.text(&message, Style::Status(error))?;
                }
                const MASCOT_SIZE: f32 = 120.0;
                b.y += 24.0;
                let mx = ((b.inner - MASCOT_SIZE) / 2.0).max(0.0);
                b.items.push(Item {
                    part: SPart::AboutMascot,
                    rect: (mx, b.y, MASCOT_SIZE, MASCOT_SIZE),
                    text: "Squishy Caper".into(),
                    style: Style::Label,
                    face: None,
                });
                b.y += MASCOT_SIZE + 12.0;
                // Privacy and Terms follow the content here, centered horizontally;
                // layout then pins them to the pane's bottom edge, level with Log out.
                let legal = [(SPart::PrivacyPolicy, "Privacy"), (SPart::Terms, "Terms")];
                let mut metrics = Vec::with_capacity(legal.len());
                let mut total_w = 0.0_f32;
                let mut link_h = 0.0_f32;
                for (i, &(part, label)) in legal.iter().enumerate() {
                    let h = b.measure(label, Style::Label, b.inner)?;
                    let w = b.width(label, Style::Label)?;
                    if i > 0 {
                        total_w += 24.0;
                    }
                    total_w += w;
                    link_h = link_h.max(h);
                    metrics.push((part, label, w, h));
                }
                let mut lx = ((b.inner - total_w) / 2.0).max(0.0);
                for (part, label, w, h) in metrics {
                    b.items.push(Item {
                        part,
                        rect: (lx, b.y, w, h),
                        text: label.into(),
                        style: Style::Label,
                        face: None,
                    });
                    lx += w + 24.0;
                }
                b.y += link_h;
            }
        }
        Ok(())
    }

    /// Profile: bordered card with your picture, name and @username, then Edit profile.
    fn profile(
        &mut self,
        name: &str,
        username: &str,
        color: u32,
        initials: &str,
        avatar: &crate::avatars::Avatar,
    ) -> Result<()> {
        const CARD_PAD: f32 = 14.0;
        let top = self.y;
        self.y += CARD_PAD;
        let edit = self.width("Edit profile", Style::Label)? + 24.0;
        let label = if username.is_empty() {
            name.to_owned()
        } else {
            format!("{name} @{username}")
        };
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (
                CARD_PAD,
                self.y,
                (self.inner - 2.0 * CARD_PAD - edit - 10.0).max(80.0),
                32.0,
            ),
            text: label,
            style: Style::Person(color),
            face: Some((initials.into(), avatar.clone())),
        });
        self.texts += 1;
        self.push(
            SPart::EditProfile,
            (self.inner - CARD_PAD - edit, self.y + 1.0, edit, BUTTON_H),
            "Edit profile",
        );
        self.y += 32.0 + CARD_PAD;
        self.frames
            .push(((0.0, top, self.inner, self.y - top), crate::theme::border()));
        Ok(())
    }

    fn switch_row(&mut self, part: SPart) -> Result<()> {
        let (title, note) = part.switch_text();
        let height = (self.measure(title, Style::Label, self.inner - 56.0)?
            + 2.0
            + self.measure(note, Style::Detail, self.inner - 56.0)?)
        .max(ROW_H);
        self.push(part, (0.0, self.y, self.inner, height), title);
        self.y += height;
        Ok(())
    }

    fn highlights(&mut self, history: &crate::updates::History) -> Result<()> {
        self.button(
            SPart::InstalledRevision,
            &caper_client::updates::version_label(),
        )?;
        self.y += 12.0;
        if history.loading {
            self.text("Loading release highlights…", Style::Detail)?;
        } else if let Some(error) = &history.error {
            self.text(error, Style::Error)?;
            self.button(SPart::RetryHighlights, "Retry")?;
        } else if history.releases.is_empty() {
            self.text("No release highlights for this version yet.", Style::Detail)?;
            if caper_client::updates::changes_url("", caper_client::whats_new::REVISION).is_some() {
                self.y += 8.0;
                self.button(SPart::Changes, caper_client::updates::CHANGES_LABEL)?;
            }
        } else {
            // Like captures: one list under the installed version; only older
            // releases name theirs.
            for (k, release) in history.releases.iter().enumerate() {
                if let Some(label) = &release.label {
                    self.button(SPart::ReleaseRevision(k), label)?;
                }
                for (title, body) in &release.highlights {
                    self.y += 10.0;
                    self.text(title, Style::Label)?;
                    self.text(body, Style::Detail)?;
                }
                self.separator();
            }
        }
        // The header's close, Escape or a click outside closes it.
        Ok(())
    }

    /// The inbox, as egui's `activity_dialog` stacks it.
    fn inbox(&mut self, s: &InboxSnap) -> Result<()> {
        // The filters wrap like egui's selectable row.
        let mut x = 0.0;
        for (k, filter) in Filter::ALL.iter().enumerate() {
            let w = self.width(filter.label(), Style::Label)? + 20.0;
            if x > 0.0 && x + w > self.inner {
                x = 0.0;
                self.y += CHIP_H + 6.0;
            }
            self.push(SPart::Filter(k), (x, self.y, w, CHIP_H), filter.label());
            x += w + 6.0;
        }
        self.y += CHIP_H + 10.0;
        let unread = format!("Unread only ({})", s.unread_count);
        self.push(
            SPart::UnreadOnly,
            (0.0, self.y, self.inner.min(220.0), ROW_H),
            &unread,
        );
        self.y += ROW_H + 10.0;
        if let Some(e) = &s.error {
            self.text(e, Style::Error)?;
            self.button(SPart::RetryInbox, "Retry")?;
            self.y += 6.0;
        }
        if let Some(placeholder) = s.placeholder {
            if let Some(detail) = s.empty_detail {
                self.text(placeholder, Style::Title)?;
                self.text(detail, Style::Detail)?;
            } else {
                self.text(placeholder, Style::Detail)?;
            }
        }
        for (k, row) in s.rows.iter().enumerate() {
            let top = self.y;
            // The row opens it; its title line ends in the time and, while
            // unread, the check.
            let open = self.items.len();
            let title = format!("{}{}", if row.unread { "\u{25cf} " } else { "" }, row.actor);
            let th = self.measure(&title, Style::Title, self.inner - ROW_SIDE)?;
            self.items.push(Item {
                part: SPart::Open(k),
                rect: (0.0, top, self.inner, 0.0),
                text: title,
                style: Style::Title,
                face: None,
            });
            let line = (th + 8.0).max(28.0);
            let mark = if row.unread { 32.0 } else { 0.0 };
            let tw = self.width(&row.time, Style::Detail)?;
            let tm = self.measure(&row.time, Style::Detail, 1e6)?;
            self.items.push(Item {
                part: SPart::Text(self.texts),
                rect: (self.inner - mark - tw, top + (line - tm) / 2.0, tw, tm),
                text: row.time.clone(),
                style: Style::Detail,
                face: None,
            });
            self.texts += 1;
            if row.unread {
                self.push(
                    SPart::MarkRead(k),
                    (self.inner - 28.0, top + (line - 28.0) / 2.0, 28.0, 28.0),
                    &row.mark,
                );
            }
            self.y = top + line;
            if let Some(d) = &row.description {
                self.text(d, Style::Detail)?;
            }
            if !row.body.is_empty() {
                self.text(&row.body, Style::Label)?;
            }
            if !row.place.is_empty() {
                self.text(&row.place, Style::Detail)?;
            }
            self.items[open].rect.3 = self.y - top + 4.0;
            // Reply and React sit under the row, outside what opens it.
            if row.answerable {
                self.y += 8.0;
                let mut x = 0.0;
                for (part, label) in [(SPart::Reply(k), "Reply"), (SPart::React(k), "React")] {
                    let w = self.width(label, Style::Label)? + 24.0 + crate::overlay::BUTTON_ICON_W;
                    self.push(part, (x, self.y, w, BUTTON_H), label);
                    x += w + 8.0;
                }
                self.y += BUTTON_H;
            }
            self.y += 10.0;
            self.separators.push(self.y);
            self.y += 10.0;
        }
        if s.more {
            self.button(SPart::LoadMore, "Load more")?;
        }
        Ok(())
    }

    fn push(&mut self, part: SPart, rect: Rect, text: &str) {
        self.items.push(Item {
            part,
            rect,
            text: text.into(),
            style: Style::Label,
            face: None,
        });
    }
}

impl Settings {
    /// Draws the scrim and the card over a `w` × `h` window.
    pub fn draw(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        unsafe {
            let (scrim, scrim_alpha) = crate::theme::scrim();
            dc.Clear(Some(&gfx::color(scrim, scrim_alpha)));
            let (cx, cy, cw, ch) = self.card;
            let card = rect(cx, cy, cx + cw, cy + ch);
            fill_round(dc, card, RADIUS_DIALOG, &g.brushes.surface);
            stroke_round(dc, card, RADIUS_DIALOG, &g.brushes.border);
            let heading = match self.page {
                Page::Settings => "Settings",
                Page::AudioTest => "Audio test",
                Page::Inbox => "Notifications",
                Page::WhatsNew => "What’s new",
                Page::Feedback
                    if matches!(
                        &self.snap.support,
                        Some(support::Snapshot::Feedback { archived: true, .. })
                    ) =>
                {
                    "Archived feedback"
                }
                Page::Feedback => "Feedback",
                Page::Connection => "Connection details",
                Page::Clicker => "Caper Clicker",
            };
            let title_x = if let Some((x, y, w, h)) = self.part_rect(SPart::Back) {
                let on = self.hover == Some(SPart::Back)
                    || (self.focus == Some(SPart::Back) && !self.pointer_focus);
                if on {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::ChevronLeft,
                    rect(x + 5.0, y + 5.0, x + w - 5.0, y + h - 5.0),
                    if on {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
                cx + PAD + 30.0
            } else {
                cx + PAD
            };
            let title = g.layout(&gfx::wide(heading), &g.formats.dialog_title, 1e6)?;
            text::draw(dc, &title, title_x, cy + 22.0, &g.brushes.text);
            if let Some((x, y, w, h)) = self.part_rect(SPart::Close) {
                let on = self.hover == Some(SPart::Close)
                    || (self.focus == Some(SPart::Close) && !self.pointer_focus);
                if on {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Close,
                    rect(x + 5.0, y + 5.0, x + w - 5.0, y + h - 5.0),
                    if on {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            // Header bottom hairline and Settings left navigation sidebar.
            if self.page == Page::Settings {
                dc.FillRectangle(
                    &rect(cx, cy + HEAD_H - 1.0, cx + cw, cy + HEAD_H),
                    &g.brushes.border,
                );
                if self.nav.2 > 0.0 {
                    let (nx, ny, nw, nh) = self.nav;
                    // The sidebar is flush with the card's left and bottom
                    // edges: round only its bottom-left corner to the card's,
                    // then restroke the card border it painted over.
                    let sidebar = g.solid(crate::theme::surface_sidebar())?;
                    fill_round(dc, rect(nx, ny, nx + nw, ny + nh), RADIUS_DIALOG, &sidebar);
                    dc.FillRectangle(&rect(nx, ny, nx + nw, ny + RADIUS_DIALOG), &sidebar);
                    dc.FillRectangle(&rect(nx + RADIUS_DIALOG, ny, nx + nw, ny + nh), &sidebar);
                    dc.FillRectangle(
                        &rect(nx + nw - 1.0, ny, nx + nw, ny + nh),
                        &g.brushes.border,
                    );
                    stroke_round(dc, card, RADIUS_DIALOG, &g.brushes.border);
                    for (k, tab) in self.visible_tabs() {
                        let part = SPart::Tab(k);
                        if let Some((tx, ty, tw, th)) = self.part_rect(part) {
                            let active = self.tab == tab;
                            let hovered = self.hover == Some(part);
                            let focused = self.focus == Some(part) && !self.pointer_focus;
                            let tr = rect(tx, ty, tx + tw, ty + th);
                            if active {
                                fill_round(dc, tr, RADIUS_ITEM, &g.brushes.selected);
                                fill_round(
                                    dc,
                                    rect(tx + 2.0, ty + 7.0, tx + 5.0, ty + th - 7.0),
                                    1.5,
                                    &g.brushes.terracotta_bright,
                                );
                            } else if hovered {
                                fill_round(dc, tr, RADIUS_ITEM, &g.brushes.hover);
                            }
                            if focused {
                                stroke_round(
                                    dc,
                                    rect(tx - 2.0, ty - 2.0, tx + tw + 2.0, ty + th + 2.0),
                                    RADIUS_ITEM + 2.0,
                                    &g.brushes.terracotta,
                                );
                            }
                            let icon_tint = if active {
                                crate::theme::terracotta_bright()
                            } else if hovered {
                                crate::theme::text()
                            } else {
                                crate::theme::text_muted()
                            };
                            icons::draw(
                                dc,
                                tab.icon(),
                                rect(
                                    tx + 12.0,
                                    ty + (th - 15.0) / 2.0,
                                    tx + 27.0,
                                    ty + (th + 15.0) / 2.0,
                                ),
                                icon_tint,
                                1.0,
                            );
                            let label = g.layout(
                                &gfx::wide(tab.label()),
                                if active {
                                    &g.formats.direct_unread
                                } else {
                                    &g.formats.dialog_note
                                },
                                (tw - 42.0).max(1.0),
                            )?;
                            let m = gfx::metrics(&label);
                            let brush = if active || hovered {
                                &g.brushes.text
                            } else {
                                &g.brushes.muted
                            };
                            text::draw(dc, &label, tx + 35.0, ty + (th - m.height) / 2.0, brush);
                        }
                    }
                    if let Some((lx, ly, lw, lh)) = self.part_rect(SPart::Logout)
                        && self.sidebar_logout()
                    {
                        dc.FillRectangle(
                            &rect(nx + 10.0, ly - 10.0, nx + nw - 10.0, ly - 9.0),
                            &g.brushes.border,
                        );
                        let hovered = self.hover == Some(SPart::Logout);
                        let focused = self.focus == Some(SPart::Logout) && !self.pointer_focus;
                        let lr = rect(lx, ly, lx + lw, ly + lh);
                        if hovered {
                            fill_round(dc, lr, RADIUS_ITEM, &g.brushes.hover);
                        }
                        if focused {
                            stroke_round(
                                dc,
                                rect(lx - 2.0, ly - 2.0, lx + lw + 2.0, ly + lh + 2.0),
                                RADIUS_ITEM + 2.0,
                                &g.brushes.terracotta,
                            );
                        }
                        let tint = if hovered {
                            crate::theme::error()
                        } else {
                            crate::theme::text_muted()
                        };
                        icons::draw(
                            dc,
                            Icon::LogOut,
                            rect(
                                lx + 12.0,
                                ly + (lh - 15.0) / 2.0,
                                lx + 27.0,
                                ly + (lh + 15.0) / 2.0,
                            ),
                            tint,
                            1.0,
                        );
                        let label = g.layout(
                            &gfx::wide("Log out"),
                            &g.formats.dialog_note,
                            (lw - 42.0).max(1.0),
                        )?;
                        let m = gfx::metrics(&label);
                        let brush = if hovered {
                            &g.brushes.error
                        } else {
                            &g.brushes.muted
                        };
                        text::draw(dc, &label, lx + 35.0, ly + (lh - m.height) / 2.0, brush);
                    }
                }
            }
            let (bx, by, bw, bh) = self.body;
            dc.PushAxisAlignedClip(&rect(bx, by, bx + bw, by + bh), D2D1_ANTIALIAS_MODE_ALIASED);
            for &s in &self.separators {
                let y = by + s - self.scroll;
                dc.FillRectangle(
                    &rect(bx + PAD, y, bx + bw - PAD, y + 1.0),
                    &g.brushes.border,
                );
            }
            self.draw_frames(g, dc)?;
            for item in &self.items {
                let r = self.client(item.rect);
                if r.1 + r.3 < by || r.1 > by + bh {
                    continue;
                }
                self.draw_item(g, dc, item, r)?;
            }
            // A filter's page is loading: the previous rows stay, dimmed.
            let stale = self.snap.inbox.as_ref().is_some_and(|i| i.stale);
            if let Some(first) = self.items.iter().find(|i| i.part == SPart::Open(0))
                && stale
            {
                let top = self.client(first.rect).1.max(by);
                let veil =
                    dc.CreateSolidColorBrush(&gfx::color(crate::theme::surface(), 0.55), None)?;
                dc.FillRectangle(&rect(bx, top, bx + bw, by + bh), &veil);
            }
            dc.PopAxisAlignedClip();
        }
        Ok(())
    }

    fn draw_item(&self, g: &Gfx, dc: &ID2D1DeviceContext, item: &Item, r: Rect) -> Result<()> {
        let (x, y, w, h) = r;
        let enabled = self.enabled(item.part);
        let hover = self.hover == Some(item.part);
        let on = self.checked(item.part);
        let label_brush = if enabled {
            &g.brushes.text
        } else {
            &g.brushes.muted
        };
        if self.focus == Some(item.part) && !self.pointer_focus {
            // Web's `:focus-visible` outline: 2 wide and 2 out, its corners
            // concentric with the control's. Text-only parts start at their
            // first glyph, so the ring gets extra room at the sides.
            const OUT: f32 = 3.0;
            let (side, radius) = match item.part {
                SPart::CopyVersion | SPart::Delete | SPart::PrivacyPolicy | SPart::Terms => {
                    (6.0, RADIUS)
                }
                SPart::ThemeObsidian | SPart::ThemePaper => (OUT, RADIUS_CARD + OUT),
                _ => (OUT, RADIUS + OUT),
            };
            unsafe {
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(x - side, y - OUT, x + w + side, y + h + OUT),
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &g.brushes.terracotta,
                    2.0,
                    None,
                );
            }
        }
        match item.part {
            SPart::Text(_) if matches!(item.style, Style::Badge(_)) => {
                self.draw_badge(g, dc, item, r)?;
            }
            SPart::ClickerGenerator(_) | SPart::ClickerUpgrade(_) | SPart::ClickerBuyMode(_) => {
                self.draw_store_part(g, dc, item, r, enabled, hover)?;
            }
            SPart::Text(_) => {
                let (format, brush) = style(g, item.style);
                let mut tx = x;
                if let (Style::Person(color), Some((initials, avatar))) = (item.style, &item.face) {
                    crate::avatars::circle(
                        g,
                        dc,
                        avatar,
                        (x + 12.0, y + h / 2.0, 12.0),
                        color,
                        initials,
                    )?;
                    tx += 32.0;
                }
                let l = g.layout(&gfx::wide(&item.text), format, (w - (tx - x)).max(1.0))?;
                if matches!(item.style, Style::Status(_)) {
                    unsafe {
                        l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        l.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &g.dwrite.CreateEllipsisTrimmingSign(format)?,
                        )?;
                    }
                }
                if matches!(item.style, Style::Hero | Style::Center | Style::Pop) {
                    unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
                }
                crate::emoji::apply(&l, &item.text, 13.0, 1.0)?;
                let m = gfx::metrics(&l);
                let ty = if matches!(item.style, Style::Person(_)) {
                    y + (h - m.height) / 2.0
                } else {
                    y
                };
                text::draw(dc, &l, tx, ty, brush);
            }
            SPart::Launch | SPart::KeepRunning | SPart::VoiceSend | SPart::VoiceStarted => {
                let (title, note) = item.part.switch_text();
                let tw = w - 56.0;
                let t = g.layout(&gfx::wide(title), &g.formats.dialog_note, tw)?;
                text::draw(dc, &t, x, y, label_brush);
                let th = gfx::metrics(&t).height;
                let n = g.layout(&gfx::wide(note), &g.formats.direct_note, tw)?;
                text::draw(dc, &n, x, y + th + 2.0, &g.brushes.muted);
                switch(
                    g,
                    dc,
                    x + w - 40.0,
                    y + (h - 22.0) / 2.0,
                    enabled,
                    self.slides.at(item.part, on),
                    hover,
                )?;
            }
            SPart::DndToggle => {
                let tw = w - 56.0;
                let t = g.layout(&gfx::wide("Do Not Disturb"), &g.formats.dialog_note, tw)?;
                text::draw(dc, &t, x, y, label_brush);
                let th = gfx::metrics(&t).height;
                let n = g.layout(&gfx::wide(&item.text), &g.formats.direct_note, tw)?;
                let note_brush = if on && enabled {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(dc, &n, x, y + th + 2.0, note_brush);
                switch(
                    g,
                    dc,
                    x + w - 40.0,
                    y + (h - 22.0) / 2.0,
                    enabled,
                    self.slides.at(item.part, on),
                    hover,
                )?;
            }
            SPart::UnreadOnly => {
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, w - 52.0)?;
                let m = gfx::metrics(&l);
                text::draw(dc, &l, x, y + (h - m.height) / 2.0, label_brush);
                switch(
                    g,
                    dc,
                    x + w - 40.0,
                    y + (h - 22.0) / 2.0,
                    enabled,
                    self.slides.at(item.part, on),
                    hover,
                )?;
            }
            SPart::Filter(_) => {
                let r = rect(x, y, x + w, y + h);
                if on {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.selected);
                } else if hover {
                    fill_round(dc, r, RADIUS_ITEM, &g.brushes.hover);
                }
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                let m = gfx::metrics(&l);
                let brush = if on || hover {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(
                    dc,
                    &l,
                    x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
                    y + (h - m.height) / 2.0,
                    brush,
                );
            }
            SPart::Open(_) => {
                if hover {
                    fill_round(
                        dc,
                        rect(x - 8.0, y - 4.0, x + w + 8.0, y + h),
                        RADIUS,
                        &g.brushes.hover,
                    );
                }
                let l = g.layout(
                    &gfx::wide(&item.text),
                    &g.formats.direct_unread,
                    (w - ROW_SIDE).max(1.0),
                )?;
                crate::emoji::apply(&l, &item.text, 13.0, 1.0)?;
                let m = gfx::metrics(&l);
                let line = (m.height + 8.0).max(28.0);
                text::draw(dc, &l, x, y + (line - m.height) / 2.0, label_brush);
            }
            SPart::MarkRead(_) => {
                if hover {
                    fill_round(dc, rect(x, y, x + w, y + h), RADIUS, &g.brushes.hover);
                }
                icons::draw(
                    dc,
                    Icon::Check,
                    rect(x + 6.0, y + 6.0, x + w - 6.0, y + h - 6.0),
                    if hover {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            p if p.is_slider() => self.draw_slider(g, dc, item, r)?,
            SPart::Meter => self.draw_meter(g, dc, r)?,
            SPart::Level(_)
            | SPart::Privacy(_)
            | SPart::DateFormat(_)
            | SPart::TimeFormat(_)
            | SPart::Input(_)
            | SPart::Output(_) => {
                let (mx, my) = (x + 8.0, y + h / 2.0);
                let ring = if !enabled {
                    crate::theme::border()
                } else if on || hover {
                    crate::theme::terracotta_bright()
                } else {
                    crate::theme::text_muted()
                };
                if item.part.is_radio() {
                    let e = D2D1_ELLIPSE {
                        point: windows_numerics::Vector2 { X: mx, Y: my },
                        radiusX: 7.5,
                        radiusY: 7.5,
                    };
                    unsafe { dc.DrawEllipse(&e, &g.solid(ring)?, 1.5, None) };
                    if on {
                        let dot = D2D1_ELLIPSE {
                            radiusX: 4.0,
                            radiusY: 4.0,
                            ..e
                        };
                        unsafe {
                            dc.FillEllipse(&dot, &g.solid(crate::theme::terracotta_bright())?)
                        };
                    }
                } else {
                    let b = rect(mx - 8.0, my - 8.0, mx + 8.0, my + 8.0);
                    if on {
                        fill_round(dc, b, RADIUS_SMALL, &g.solid(crate::theme::terracotta())?);
                        icons::draw(
                            dc,
                            Icon::Check,
                            rect(b.left + 2.0, b.top + 2.0, b.right - 2.0, b.bottom - 2.0),
                            0xFFFFFF,
                            1.0,
                        );
                    } else {
                        stroke_round(dc, b, RADIUS_SMALL, &g.solid(ring)?);
                    }
                }
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, w - 26.0)?;
                let m = gfx::metrics(&l);
                text::draw(dc, &l, x + 26.0, my - m.height / 2.0, label_brush);
            }
            SPart::Delete => {
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                if hover {
                    unsafe {
                        l.SetUnderline(
                            true,
                            DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: item.text.len() as u32,
                            },
                        )?;
                    }
                }
                text::draw(dc, &l, x, y, &g.brushes.error);
            }
            SPart::PrivacyPolicy | SPart::Terms => {
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                if hover {
                    unsafe {
                        l.SetUnderline(
                            true,
                            DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: item.text.len() as u32,
                            },
                        )?;
                    }
                }
                text::draw(
                    dc,
                    &l,
                    x,
                    y,
                    if hover {
                        &g.brushes.text
                    } else {
                        &g.brushes.muted
                    },
                );
            }
            // Version text that copies on click: subtle hover pill + Copy/Check icon
            // so it is clearly clickable and easy to grab for reports.
            SPart::CopyVersion => {
                if hover {
                    fill_round(
                        dc,
                        rect(x - 6.0, y - 2.0, x + w + 6.0, y + h + 2.0),
                        RADIUS,
                        &g.brushes.hover,
                    );
                }
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                let lm = gfx::metrics(&l);
                let tw = lm.widthIncludingTrailingWhitespace.ceil();
                let ty = y + (h - lm.height) / 2.0;
                if hover {
                    unsafe {
                        l.SetUnderline(
                            true,
                            DWRITE_TEXT_RANGE {
                                startPosition: 0,
                                length: item.text.encode_utf16().count() as u32,
                            },
                        )?;
                    }
                }
                text::draw(dc, &l, x, ty, &g.brushes.text);
                let icon_x = x + tw + 6.0;
                let icon_y = y + (h - 14.0) / 2.0;
                let icon = if self.snap.version_copied {
                    Icon::Check
                } else {
                    Icon::Copy
                };
                icons::draw(
                    dc,
                    icon,
                    rect(icon_x, icon_y, icon_x + 14.0, icon_y + 14.0),
                    if hover || self.snap.version_copied {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
            }
            part @ (SPart::ThemeObsidian | SPart::ThemePaper) => {
                let is_paper = part == SPart::ThemePaper;
                let selected = if is_paper {
                    self.snap.theme_id == "paper"
                } else {
                    self.snap.theme_id != "paper"
                };
                let pressed = self.pressed == Some(part) && hover;
                draw_theme_card(g, dc, r, is_paper, selected, hover, pressed)?;
            }
            SPart::AboutMascot => {
                crate::squishy::draw(g, dc, r, &self.about_squishy)?;
            }
            SPart::ClickerMascot => {
                if let Some(c) = &self.clicker {
                    crate::squishy::draw(g, dc, r, &c.squishy)?;
                }
            }
            SPart::Sample(e) => {
                let selected = self.sample_mode == e;
                let pill = rect(x, y, x + w, y + h);
                let radius = (h / 2.0).min(17.0);
                if selected {
                    fill_round(dc, pill, radius, &g.brushes.selected);
                    stroke_round(dc, pill, radius, &g.brushes.terracotta);
                } else if hover && enabled {
                    fill_round(dc, pill, radius, &g.brushes.hover);
                    stroke_round(dc, pill, radius, &g.brushes.border);
                } else {
                    stroke_round(dc, pill, radius, &g.brushes.border);
                }
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                let m = gfx::metrics(&l);
                let brush = if selected || (hover && enabled) {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(
                    dc,
                    &l,
                    x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
                    y + (h - m.height) / 2.0,
                    brush,
                );
            }
            SPart::RefreshDevices | SPart::WhatsNew => {
                let pill = rect(x, y, x + w, y + h);
                if enabled && self.pressed == Some(item.part) && hover {
                    fill_round(dc, pill, RADIUS, &g.brushes.selected);
                } else if enabled && hover {
                    fill_round(dc, pill, RADIUS, &g.brushes.hover);
                }
                let l = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, 1e6)?;
                let m = gfx::metrics(&l);
                let brush = if enabled && hover {
                    &g.brushes.text
                } else {
                    &g.brushes.muted
                };
                text::draw(
                    dc,
                    &l,
                    x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
                    y + (h - m.height) / 2.0,
                    brush,
                );
            }
            part if part.is_button() => {
                let state = if !enabled {
                    0
                } else if self.pressed == Some(part) && hover {
                    3
                } else if hover {
                    2
                } else {
                    1
                };
                let (label, tone) = match part {
                    SPart::SamplePlay | SPart::ClickerGolden => (item.text.as_str(), Tone::Primary),
                    SPart::MicTest => {
                        let tone = match self
                            .snap
                            .audio
                            .as_ref()
                            .map(|a| (a.mic, a.recorded.is_some_and(|(_, silent)| !silent)))
                        {
                            Some((Mic::Recording, _)) => Tone::Danger,
                            Some((_, true)) => Tone::Secondary,
                            _ => Tone::Primary,
                        };
                        (item.text.as_str(), tone)
                    }
                    _ => (item.text.as_str(), Tone::Secondary),
                };
                let button_icon = match part {
                    SPart::SamplePlay => Some(
                        if self
                            .snap
                            .audio
                            .as_ref()
                            .is_some_and(|a| matches!(a.mic, Mic::Playing(_)))
                        {
                            Icon::Square
                        } else {
                            Icon::PlayFilled
                        },
                    ),
                    SPart::SpeakerTest => Some(
                        if self.snap.audio.as_ref().is_some_and(|a| a.speaker_testing) {
                            Icon::Square
                        } else {
                            Icon::Volume
                        },
                    ),
                    SPart::MicTest => match self.snap.audio.as_ref().map(|a| (a.mic, a.recorded)) {
                        Some((Mic::Recording, _)) => Some(Icon::Square),
                        Some((Mic::Preparing | Mic::Finishing, _)) => None,
                        Some((_, Some(_))) => Some(Icon::Retry),
                        _ => Some(Icon::Mic),
                    },
                    _ => part.icon(),
                };
                if let Some(icon) = button_icon {
                    crate::overlay::draw_icon_button(g, dc, icon, label, r, tone, state)?;
                } else {
                    crate::overlay::draw_button(g, dc, label, r, tone, state)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Clickable miniature app preview card for Obsidian (Dark) or Paper (Light).
fn draw_theme_card(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    (x, y, w, h): Rect,
    is_paper: bool,
    selected: bool,
    hover: bool,
    pressed: bool,
) -> Result<()> {
    struct Palette {
        frame: u32,
        sidebar: u32,
        convo: u32,
        brand: u32,
        primary: u32,
        muted: u32,
        action: u32,
        name: &'static str,
    }
    let palette = if is_paper {
        Palette {
            frame: 0xECEEF2,
            sidebar: 0xF1F2F6,
            convo: 0xFFFFFF,
            brand: 0x567D3B,
            primary: 0x111217,
            muted: 0x656876,
            action: 0x111217,
            name: "Light",
        }
    } else {
        Palette {
            frame: 0x090A0C,
            sidebar: 0x0D0E11,
            convo: 0x121317,
            brand: 0x638E46,
            primary: 0xF4F4F6,
            muted: 0x8F919C,
            action: 0xF4F4F6,
            name: "Dark",
        }
    };

    let card = rect(x, y, x + w, y + h);
    let fill = if pressed {
        crate::theme::surface_composer()
    } else if hover {
        if crate::theme::is_light() {
            0xEAECF1
        } else {
            0x212126
        }
    } else {
        crate::theme::surface_raised()
    };
    fill_round(dc, card, RADIUS_CARD, &g.solid(fill)?);
    if selected {
        let halo = rect(x - 1.5, y - 1.5, x + w + 1.5, y + h + 1.5);
        let halo_brush = unsafe {
            dc.CreateSolidColorBrush(&gfx::color(crate::theme::terracotta_bright(), 0.28), None)?
        };
        stroke_round(dc, halo, RADIUS_CARD + 1.5, &halo_brush);
    }
    let border = if selected {
        crate::theme::terracotta_bright()
    } else if hover {
        if crate::theme::is_light() {
            0xB8BDC9
        } else {
            0x3F3F48
        }
    } else {
        crate::theme::border()
    };
    stroke_round(dc, card, RADIUS_CARD, &g.solid(border)?);

    let sx = x + 10.0;
    let sy = y + 10.0;
    let sw = w - 20.0;
    let sh = 52.0;
    let swatch = rect(sx, sy, sx + sw, sy + sh);
    fill_round(dc, swatch, RADIUS_CARD - 10.0, &g.solid(palette.frame)?);
    let swatch_border = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x808080, 0.24), None)? };
    stroke_round(dc, swatch, RADIUS_CARD - 10.0, &swatch_border);

    let ix = sx + 6.0;
    let iy = sy + 6.0;
    let iw = sw - 12.0;
    let ih = sh - 12.0;
    let sb_w = (iw * 0.28).floor();
    fill_round(
        dc,
        rect(ix, iy, ix + sb_w, iy + ih),
        5.0,
        &g.solid(palette.sidebar)?,
    );
    let cv_x = ix + sb_w + 5.0;
    let cv_w = (iw - sb_w - 5.0).max(16.0);
    fill_round(
        dc,
        rect(cv_x, iy, cv_x + cv_w, iy + ih),
        6.0,
        &g.solid(palette.convo)?,
    );

    let sb_bar_w = (sb_w - 10.0).max(6.0);
    fill_round(
        dc,
        rect(ix + 5.0, iy + 6.0, ix + 5.0 + sb_bar_w * 0.78, iy + 10.5),
        2.25,
        &g.solid(palette.brand)?,
    );
    let muted_brush = unsafe { dc.CreateSolidColorBrush(&gfx::color(palette.muted, 0.72), None)? };
    fill_round(
        dc,
        rect(ix + 5.0, iy + 14.5, ix + 5.0 + sb_bar_w * 0.56, iy + 19.0),
        2.25,
        &muted_brush,
    );
    fill_round(
        dc,
        rect(ix + 5.0, iy + 23.0, ix + 5.0 + sb_bar_w * 0.66, iy + 27.5),
        2.25,
        &muted_brush,
    );

    let cv_bar_w = (cv_w - 12.0).max(12.0);
    let primary_brush =
        unsafe { dc.CreateSolidColorBrush(&gfx::color(palette.primary, 0.78), None)? };
    fill_round(
        dc,
        rect(
            cv_x + 6.0,
            iy + 6.0,
            cv_x + 6.0 + cv_bar_w * 0.68,
            iy + 10.5,
        ),
        2.25,
        &primary_brush,
    );
    fill_round(
        dc,
        rect(
            cv_x + 6.0,
            iy + 14.5,
            cv_x + 6.0 + cv_bar_w * 0.48,
            iy + 19.0,
        ),
        2.25,
        &muted_brush,
    );
    fill_round(
        dc,
        rect(
            cv_x + cv_w - 32.0,
            iy + ih - 14.5,
            cv_x + cv_w - 6.0,
            iy + ih - 6.0,
        ),
        4.25,
        &g.solid(palette.action)?,
    );

    let meta_y = sy + sh + 9.0;
    let title_l = g.layout(&gfx::wide(palette.name), &g.formats.direct_unread, sw)?;
    text::draw(dc, &title_l, sx + 2.0, meta_y, &g.brushes.text);
    Ok(())
}

/// Each switch's knob position, so a change slides it across over
/// `motion::FAST` on the shared ease, as web's `transform var(--motion-fast)
/// var(--ease-out)`. A switch drawn for the first time, or any while Windows
/// animations are off, rests at its end.
pub struct Slides<K>(RefCell<HashMap<K, Slide>>);

#[derive(Clone, Copy)]
struct Slide {
    on: bool,
    from: f32,
    since: Instant,
    drawn: f32,
}

impl<K> Default for Slides<K> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

fn end(on: bool) -> f32 {
    if on { 1.0 } else { 0.0 }
}

impl<K: Copy + Eq + Hash> Slides<K> {
    /// Where `key`'s knob is now, from 0 (off) to 1 (on), as it shows `on`.
    pub fn at(&self, key: K, on: bool) -> f32 {
        self.at_time(key, on, Instant::now(), crate::files::motion())
    }

    fn at_time(&self, key: K, on: bool, now: Instant, motion: bool) -> f32 {
        let mut slides = self.0.borrow_mut();
        let s = slides.entry(key).or_insert(Slide {
            on,
            from: end(on),
            since: now,
            drawn: end(on),
        });
        if s.on != on {
            // A change mid-slide turns back from where the knob is.
            let from = if motion { s.drawn } else { end(on) };
            *s = Slide {
                on,
                from,
                since: now,
                drawn: from,
            };
        }
        let k = now.saturating_duration_since(s.since).as_secs_f64() / crate::motion::FAST;
        s.drawn = if k >= 1.0 {
            end(on)
        } else {
            s.from + (end(on) - s.from) * crate::motion::ease(k) as f32
        };
        s.drawn
    }

    /// Whether a knob last drawn short of its end needs another frame.
    pub fn moving(&self) -> bool {
        self.0.borrow().values().any(|s| s.drawn != end(s.on))
    }
}

/// `a` mixed toward `b` by `t`, per channel.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((a + (b - a) * t).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// A switch at (x, y): its knob `on` (0 to 1) of the way to the end, the
/// track turning terracotta with it.
pub(crate) fn switch(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    enabled: bool,
    on: f32,
    hover: bool,
) -> Result<()> {
    let track = rect(x, y, x + 40.0, y + 22.0);
    let fill = if enabled {
        mix(crate::theme::border(), crate::theme::terracotta(), on)
    } else {
        crate::theme::surface_raised()
    };
    // Mid-slide colours skip `Gfx::solid`'s lasting cache.
    fill_round(dc, track, RADIUS_PILL, &crate::files::alpha(dc, fill, 1.0)?);
    if hover {
        stroke_round(
            dc,
            track,
            RADIUS_PILL,
            &g.solid(crate::theme::terracotta_bright())?,
        );
    }
    let e = D2D1_ELLIPSE {
        point: windows_numerics::Vector2 {
            X: x + 11.0 + 18.0 * on,
            Y: y + 11.0,
        },
        radiusX: 8.0,
        radiusY: 8.0,
    };
    // As web's and Linux's: the text colour, so Paper's knob stays dark
    // against its light track.
    let knob = if enabled {
        crate::theme::text()
    } else {
        crate::theme::text_muted()
    };
    unsafe { dc.FillEllipse(&e, &g.solid(knob)?) };
    Ok(())
}

fn style(g: &Gfx, s: Style) -> (&IDWriteTextFormat, &ID2D1SolidColorBrush) {
    match s {
        Style::Title => (&g.formats.direct_unread, &g.brushes.text),
        Style::Section => (&g.formats.section, &g.brushes.muted),
        Style::Label | Style::Person(_) => (&g.formats.dialog_note, &g.brushes.text),
        Style::Detail | Style::Status(false) => (&g.formats.direct_note, &g.brushes.muted),
        Style::Error | Style::Status(true) => (&g.formats.error, &g.brushes.error),
        Style::Code => (&g.formats.mono, &g.brushes.text),
        Style::Hero => (&g.formats.title, &g.brushes.text),
        Style::Center => (&g.formats.direct_note, &g.brushes.muted),
        Style::Pop => (&g.formats.toast_button, &g.brushes.terracotta_bright),
        Style::Badge(_) => (&g.formats.quote_name, &g.brushes.text),
    }
}

/// Stacks the body's items from the top.
struct Builder<'a> {
    g: &'a Gfx,
    inner: f32,
    y: f32,
    items: Vec<Item>,
    separators: Vec<f32>,
    frames: Vec<(Rect, u32)>,
    texts: usize,
    audio_clock_y: f32,
}

impl Builder<'_> {
    fn measure(&self, text: &str, s: Style, w: f32) -> Result<f32> {
        let l = self.g.layout(&gfx::wide(text), style(self.g, s).0, w)?;
        Ok(gfx::metrics(&l).height)
    }

    fn width(&self, text: &str, s: Style) -> Result<f32> {
        let l = self.g.layout(&gfx::wide(text), style(self.g, s).0, 1e6)?;
        Ok(gfx::metrics(&l).widthIncludingTrailingWhitespace)
    }

    fn text(&mut self, text: &str, s: Style) -> Result<()> {
        // Notes under a choice line up with its label.
        let indent = if s == Style::Detail && self.after_choice() {
            26.0
        } else {
            0.0
        };
        let h = if matches!(s, Style::Status(_)) {
            self.measure("Updates", s, self.inner)?
        } else {
            self.measure(text, s, self.inner - indent)?
        };
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (indent, self.y, self.inner - indent, h),
            text: text.into(),
            style: s,
            face: None,
        });
        self.texts += 1;
        // A group's label stands a little apart from the choices under it.
        self.y += h + if s == Style::Label { 6.0 } else { 2.0 };
        Ok(())
    }

    fn after_choice(&self) -> bool {
        self.items.last().is_some_and(|i| i.part.is_radio())
    }

    fn row(&mut self, part: SPart, label: &str) {
        self.items.push(Item {
            part,
            rect: (0.0, self.y, self.inner, ROW_H),
            text: label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += ROW_H;
    }

    fn button(&mut self, part: SPart, label: &str) -> Result<()> {
        let icon = if part.icon().is_some() {
            crate::overlay::BUTTON_ICON_W
        } else {
            0.0
        };
        let w = self.width(label, Style::Label)? + 24.0 + icon;
        self.items.push(Item {
            part,
            rect: (0.0, self.y, w, BUTTON_H),
            text: label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += BUTTON_H + 4.0;
        Ok(())
    }

    fn person(
        &mut self,
        k: usize,
        name: &str,
        username: &str,
        color: u32,
        initials: &str,
        avatar: &crate::avatars::Avatar,
    ) -> Result<()> {
        let unblock = self.width("Unblock", Style::Label)? + 24.0;
        let label = if username.is_empty() {
            name.to_owned()
        } else {
            format!("{name} @{username}")
        };
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect: (0.0, self.y, self.inner - unblock - 8.0, 32.0),
            text: label,
            style: Style::Person(color),
            face: Some((initials.into(), avatar.clone())),
        });
        self.texts += 1;
        self.items.push(Item {
            part: SPart::Unblock(k),
            rect: (self.inner - unblock, self.y + 1.0, unblock, BUTTON_H),
            text: "Unblock".into(),
            style: Style::Label,
            face: None,
        });
        self.y += 36.0;
        Ok(())
    }

    fn separator(&mut self) {
        self.y += SECTION_GAP;
        self.separators.push(self.y);
        self.y += SECTION_GAP;
    }
}

/// The account bar's popover menu (Profile & Status, or input/output devices).
pub struct AccountMenu {
    pub hover: Option<usize>,
    pub kind: MenuKind,
    /// Whether Do Not Disturb's row shows its presets.
    pub pause_open: bool,
}

/// Whether Launch at login can change here: only against the production
/// server, as egui keeps fixture runs off the OS registration (it is shared
/// with the installed Caper).
fn launch_allowed() -> bool {
    crate::live::production()
}

impl App {
    /// Opens Settings (egui's `open_settings`): reads launch at login and
    /// loads the account's choices.
    pub fn open_settings(&mut self) {
        self.settings_scroll = 0.0;
        self.settings_pointer_return = true;
        self.open_settings_inner(true);
    }

    /// Returns to Settings from a sub-dialog or sub-page, restoring scroll
    /// and focus without re-triggering device refreshes or entrance flashes.
    pub fn return_to_settings(&mut self, part: SPart) {
        let scroll = self.settings_scroll;
        let pointer = self.settings_pointer_return;
        self.open_settings_inner(false);
        if let Some(s) = &mut self.settings {
            s.scroll = scroll.clamp(0.0, s.max_scroll());
            if pointer {
                s.focus = Some(part);
                s.pointer_focus = true;
            } else {
                s.focus_part(part);
            }
        }
        self.dirty.settings = true;
        self.need = true;
    }

    fn open_settings_inner(&mut self, refresh_all: bool) {
        self.close_settings();
        self.account_menu = None;
        self.close_dm_menu();
        self.close_menu();
        self.close_dialog();
        self.close_gifs(false);
        self.set_composer_focus(false);
        self.clear_side_focus();
        let (launch, error) = if launch_allowed() {
            match caper_client::startup::enabled() {
                Ok(on) => (on, None),
                Err(e) => (false, Some(format!("Could not read startup settings: {e}"))),
            }
        } else {
            (false, None)
        };
        self.settings = Some(Settings::new(launch, error));
        self.clear_hover_under_modal();
        if refresh_all && let Some(live) = &mut self.live {
            live.load_settings();
        }
        self.settings_changed();
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    fn save_settings_return(&mut self, part: SPart) {
        self.settings_back = Some(part);
        if let Some(s) = &self.settings {
            self.settings_scroll = s.scroll;
            self.settings_pointer_return = s.pointer_focus;
        }
    }

    /// Switches Settings to the Voice & audio tab, refreshing devices.
    fn open_audio_test(&mut self) {
        if let Some(s) = &mut self.settings {
            s.page = Page::Settings;
            s.tab = Tab::Voice;
            s.scroll = 0.0;
            s.hover = None;
            s.pressed = None;
            s.notice.clear();
        }
        if let Some(live) = &mut self.live {
            live.voice.refresh_devices();
        }
        self.settings_changed();
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// Opens the notification inbox (egui's Notifications button): its
    /// first page loads, and it refreshes every second while open.
    pub fn open_inbox(&mut self) {
        self.close_settings();
        self.account_menu = None;
        self.close_dm_menu();
        self.close_menu();
        self.close_dialog();
        self.close_gifs(false);
        self.set_composer_focus(false);
        self.clear_side_focus();
        self.settings = Some(Settings::inbox());
        self.clear_hover_under_modal();
        if let Some(live) = &mut self.live {
            live.open_activity();
        }
        unsafe { SetTimer(Some(self.hwnd), TIMER_INBOX, 1000, None) };
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.settings_changed();
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    /// The open inbox's second: it polls when due and redraws when what it
    /// shows changed (a relative time, say). Nothing while the window is in
    /// the background or minimized; the first second back catches up.
    pub fn inbox_tick(&mut self) {
        if !self.in_front() {
            return;
        }
        if let Some(live) = &mut self.live {
            live.poll_activity();
        }
        let snap = self.settings_snapshot();
        if self.settings.as_ref().is_some_and(|s| {
            matches!(s.page, Page::Inbox | Page::Feedback | Page::Connection) && s.snap != snap
        }) {
            self.settings_changed();
        }
    }

    /// Parks `TIMER_INBOX` while the window is inactive so an open Inbox,
    /// Feedback or Connection page does not wake the process every second.
    pub fn sync_inbox_timer(&self, active: bool) {
        let needs = active
            && self
                .settings
                .as_ref()
                .is_some_and(|s| matches!(s.page, Page::Inbox | Page::Feedback | Page::Connection));
        unsafe {
            if needs {
                SetTimer(Some(self.hwnd), TIMER_INBOX, 1000, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_INBOX);
            }
        }
    }

    /// The inbox's rows or count changed, or it closed to open one.
    pub fn inbox_changed(&mut self) {
        let shown = self.live.as_ref().is_some_and(|l| l.activity.shown);
        if self
            .settings
            .as_ref()
            .is_some_and(|s| s.page == Page::Inbox)
        {
            if shown {
                self.settings_changed();
            } else {
                self.close_settings();
            }
        }
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.dirty.narrow = true;
        self.need = true;
    }

    /// Close, Back, Escape and a click outside give the keyboard back to
    /// the composer, or return to Settings from a sub-page opened from it.
    fn close_settings_refocus(&mut self) {
        let back = self
            .settings
            .as_ref()
            .filter(|s| {
                matches!(
                    s.page,
                    Page::AudioTest | Page::Connection | Page::Clicker | Page::WhatsNew
                )
            })
            .and(self.settings_back);
        self.close_settings();
        // The Caper Clicker over the sign-in form gives it the keys back.
        if self.signin.is_some() {
            self.set_signin_focus(true);
            return;
        }
        if let Some(part) = back {
            self.return_to_settings(part);
            return;
        }
        if self.side_focus.is_none() {
            self.set_composer_focus(true);
        }
    }

    pub fn close_settings(&mut self) {
        if let Some(mut s) = self.settings.take() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SWITCH);
            }
            if matches!(
                s.page,
                Page::AudioTest | Page::Connection | Page::Clicker | Page::WhatsNew
            ) {
                self.settings_back = None;
            }
            if s.page == Page::Clicker || (s.page == Page::Settings && s.tab == Tab::About) {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
                }
                if let Some(c) = &mut s.clicker {
                    c.save();
                    if let (Some((squishes, flings)), Some(live)) = (c.flush(), &self.live) {
                        live.report_squishes(squishes, flings);
                    }
                }
                if let (Some((squishes, flings)), Some(live)) =
                    (s.about_squishy_batcher.take(), &self.live)
                {
                    live.report_squishes(squishes, flings);
                }
            }
            if matches!(s.page, Page::Feedback | Page::Connection) {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_INBOX);
                }
            }
            if s.page == Page::Connection
                && let Some(live) = &self.live
            {
                live.voice.set_watching_diagnostics(false);
            }
            if s.page == Page::Feedback
                && let Some(live) = &mut self.live
            {
                live.feedback_shown = false;
                self.dirty.rail = true;
                self.dirty.sidebar = true;
            }
            if s.page == Page::WhatsNew
                && let Some(live) = &mut self.live
            {
                live.whats_new.dismiss();
                live.save_highlights_read();
            }
            if matches!(s.page, Page::Settings | Page::AudioTest) {
                self.audio_closed();
            }
            if s.page == Page::Inbox {
                if let Some(live) = &mut self.live {
                    live.close_activity();
                }
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_INBOX);
                }
                self.dirty.rail = true;
                self.dirty.sidebar = true;
            }
            self.dirty.settings = true;
            self.need = true;
            self.events |= EV_SCREEN | EV_FOCUS;
            self.resume_gifs();
        }
    }

    fn settings_snapshot(&self) -> Snapshot {
        let s = self.settings.as_ref();
        let active_theme = if crate::theme::is_light() {
            caper_client::themes::paper()
        } else {
            caper_client::themes::obsidian()
        };
        let mut snap = Snapshot {
            launch: launch_allowed().then(|| s.is_some_and(|s| s.launch)),
            startup_error: s.and_then(|s| s.startup_error.clone()),
            keep_running: self.live.as_ref().map(|_| self.keep_running()),
            voice_send: self
                .live
                .as_ref()
                .is_some_and(|l| l.preferences.voice_send_on_stop()),
            updates: crate::updates::Check::new(&self.updates),
            highlights: self.live.as_ref().map(|l| l.highlights.clone()),
            version_copied: s.is_some_and(|s| s.version_copied),
            theme_id: active_theme.id,
            date_format: self
                .live
                .as_ref()
                .and_then(|l| l.preferences.get(caper_client::dates::KEY))
                .map_or_else(DateFormat::default, DateFormat::from_value),
            time_format: self
                .live
                .as_ref()
                .and_then(|l| l.preferences.get(caper_client::dates::TIME_KEY))
                .map_or_else(TimeFormat::default, TimeFormat::from_value),
            ..Snapshot::default()
        };
        if let Some(live) = self.live.as_ref().filter(|_| self.c.is_live()) {
            live.settings_snapshot(&mut snap);
            snap.support = s.and_then(|s| support::snapshot(live, s.page));
            if s.is_some_and(|s| s.page == Page::Inbox) {
                snap.inbox = Some(live.inbox_snapshot());
            }
            if s.is_some_and(|s| s.page == Page::Settings) {
                snap.connection = live.voice.connection_details_available();
                let p = &live.voice.preferences;
                snap.volumes = Some((p.input_percent, p.master_percent));
            }
            if s.is_some_and(|s| {
                s.page == Page::AudioTest || (s.page == Page::Settings && s.tab == Tab::Voice)
            }) {
                snap.audio = Some(audio::snapshot(&live.voice));
                snap.diagnostics = support::audio_diagnostics(live);
            }
        }
        snap
    }

    /// Settings' state or the account's choices changed: laid out again.
    pub fn settings_changed(&mut self) {
        let snap = self.settings_snapshot();
        let (g, w, h) = (&self.g, self.w, self.h);
        if let Some(s) = &mut self.settings {
            if let Err(e) = s.relayout(g, snap, w, h) {
                eprintln!("settings layout failed: {e:?}");
            }
            // A focused part that went away, such as Retry once it worked,
            // hands focus to Close rather than to nothing.
            if s.focus.is_some_and(|f| !s.parts().contains(&f)) {
                s.focus = Some(SPart::Close);
                self.events |= EV_FOCUS;
            }
        }
        let audio_active = self.settings.as_ref().is_some_and(|s| {
            (s.page == Page::AudioTest || (s.page == Page::Settings && s.tab == Tab::Voice))
                && s.snap
                    .audio
                    .as_ref()
                    .is_some_and(|a| a.mic == Mic::Recording || matches!(a.mic, Mic::Playing(_)))
        });
        self.arm_audio_timer(audio_active);
        self.dirty.settings = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// Clicks, Enter and UIA Invoke or Toggle on a Settings part.
    pub fn settings_activate(&mut self, part: SPart) {
        let Some(s) = &mut self.settings else { return };
        if !s.enabled(part) {
            return;
        }
        match part {
            SPart::Back => return self.close_settings_refocus(),
            SPart::AudioTest => return self.open_audio_test(),
            SPart::Tab(k) => {
                if let Some(&next) = Tab::ALL.get(k) {
                    let prev = s.tab;
                    if prev != next {
                        s.tab = next;
                        s.scroll = 0.0;
                        s.hover = None;
                        s.pressed = None;
                        s.notice.clear();
                        if prev == Tab::About {
                            unsafe {
                                let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
                            }
                            s.about_squishy_last = None;
                            if let (Some((squishes, flings)), Some(live)) =
                                (s.about_squishy_batcher.take(), &self.live)
                            {
                                live.report_squishes(squishes, flings);
                            }
                        } else if next == Tab::About {
                            caper_client::voice::warm_squishy_sounds();
                            s.about_squishy =
                                caper_client::squishy::SquishyCaper::new(!crate::files::motion());
                            s.about_squishy_last = Some(std::time::Instant::now());
                            unsafe {
                                SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
                            }
                        }
                        if prev == Tab::Voice {
                            self.audio_closed();
                        } else if next == Tab::Voice
                            && let Some(live) = &mut self.live
                        {
                            live.voice.refresh_devices();
                        }
                        self.settings_changed();
                        self.events |= EV_SCREEN | EV_FOCUS;
                    }
                }
                return;
            }
            SPart::Connection => {
                // Closing the details comes back here.
                self.save_settings_return(part);
                self.open_support(Page::Connection);
                self.settings_back = Some(part);
                if let Some(s) = &mut self.settings {
                    s.has_back = true;
                }
                self.settings_changed();
                return;
            }
            SPart::CopyReport
            | SPart::FeedbackRefresh
            | SPart::FeedbackMore
            | SPart::FeedbackArchived
            | SPart::FeedbackOpen(_)
            | SPart::FeedbackArchive(_) => return self.support_activate(part),
            SPart::Close => return self.close_settings_refocus(),
            SPart::WhatsNew => {
                self.save_settings_return(part);
                self.open_highlights();
                self.settings_back = Some(part);
                if let Some(s) = &mut self.settings {
                    s.has_back = true;
                }
                self.settings_changed();
                return;
            }
            SPart::RetryHighlights => {
                if let Some(live) = &mut self.live {
                    live.load_highlights(true);
                }
            }
            SPart::CheckUpdates => self.updates.check_now(),
            SPart::CopyVersion => {
                if let Some(copy) = caper_client::updates::InstalledVersion::current().copy_text {
                    crate::set_clipboard(self.hwnd, &crate::gfx::wide(&copy));
                    s.version_copied = true;
                    unsafe {
                        SetTimer(
                            Some(self.hwnd),
                            TIMER_VERSION_COPIED,
                            crate::invite_people::COPIED_MS,
                            None,
                        );
                    }
                    self.events |= crate::EV_VERSION_COPIED;
                    self.settings_changed();
                    return;
                }
            }
            SPart::InstalledRevision => {
                if let Some(url) =
                    caper_client::updates::commit_url(caper_client::whats_new::REVISION)
                {
                    crate::open_link(&url);
                }
            }
            SPart::Changes => {
                if let Some(url) =
                    caper_client::updates::changes_url("", caper_client::whats_new::REVISION)
                {
                    crate::open_link(&url);
                }
            }
            SPart::ReleaseRevision(k) => {
                if let Some(url) = s
                    .snap
                    .highlights
                    .as_ref()
                    .and_then(|h| h.releases.get(k))
                    .and_then(|r| caper_client::updates::commit_url(&r.revision))
                {
                    crate::open_link(&url);
                }
            }
            SPart::ThemeObsidian => {
                if let Some(live) = &mut self.live {
                    live.preferences
                        .set(caper_client::themes::THEME_PREF_KEY, "obsidian".into());
                }
                self.apply_theme(false);
                self.settings_changed();
                return;
            }
            SPart::ThemePaper => {
                if let Some(live) = &mut self.live {
                    live.preferences
                        .set(caper_client::themes::THEME_PREF_KEY, "paper".into());
                }
                self.apply_theme(true);
                self.settings_changed();
                return;
            }
            SPart::DateFormat(k) => {
                self.apply_date_format(DateFormat::ALL[k]);
                self.settings_changed();
                return;
            }
            SPart::TimeFormat(k) => {
                self.apply_time_format(TimeFormat::ALL[k]);
                self.settings_changed();
                return;
            }
            SPart::VoiceSend => {
                if let Some(live) = &mut self.live {
                    live.preferences
                        .set("voice-send-on-stop-v1", (!s.snap.voice_send).to_string());
                }
            }
            SPart::KeepRunning => {
                let on = s.snap.keep_running != Some(true);
                if let Some(live) = &mut self.live {
                    live.preferences
                        .set(caper_client::background::KEY, on.to_string());
                }
                // The tray icon shows only while closing keeps Caper running.
                self.sync_tray();
            }
            SPart::Input(_)
            | SPart::Output(_)
            | SPart::RefreshDevices
            | SPart::SpeakerTest
            | SPart::MicTest
            | SPart::SamplePlay
            | SPart::Sample(_) => return self.audio_activate(part),
            // Sliders move by dragging or RangeValue.
            p if p.is_slider() => return,
            SPart::Launch => {
                let wanted = !s.launch;
                match caper_client::startup::set_enabled(wanted) {
                    Ok(()) => {
                        s.launch = wanted;
                        s.startup_error = None;
                    }
                    Err(e) => {
                        s.startup_error = Some(format!("Could not change startup settings: {e}"))
                    }
                }
            }
            SPart::DismissStartup => s.startup_error = None,
            SPart::Quit => {
                self.quit = true;
                return;
            }
            SPart::Delete => crate::open_link(DELETE_ACCOUNT_URL),
            SPart::PrivacyPolicy => crate::open_link(PRIVACY_URL),
            SPart::Terms => crate::open_link(TERMS_URL),
            SPart::Logout => return self.logout(),
            // The reply dialog replaces the inbox, which closes here.
            SPart::Reply(k) => return self.open_inbox_reply(k, false),
            SPart::React(k) => return self.open_inbox_reply(k, true),
            // Closing the dialog comes back here (`dismiss_dialog`).
            SPart::TypingStatus => {
                self.save_settings_return(part);
                self.open_typing_status();
                if self.settings.is_some() {
                    self.settings_back = None;
                }
                return;
            }
            // Closing the editor comes back here (`dismiss_dialog`).
            SPart::EditProfile => {
                self.save_settings_return(part);
                self.open_profile_editor();
                if self.settings.is_some() {
                    self.settings_back = None;
                }
                return;
            }
            SPart::AboutMascot => {
                let flung = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                s.about_squishy.poke(flung);
                caper_client::voice::play_squishy_sound(
                    caper_client::squishy::SquishySound::for_release(s.about_squishy.mood),
                    s.about_squishy.pokes,
                );
                let flush = s.about_squishy_batcher.record(
                    1,
                    u32::from(s.about_squishy.mood == caper_client::squishy::Mood::Dizzy),
                );
                if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                    live.report_squishes(squishes, flings);
                }
                s.about_squishy_last = Some(std::time::Instant::now());
                unsafe {
                    SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
                }
            }
            SPart::ClickerMascot => {
                let flung = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let flush = s.clicker.as_mut().and_then(|c| c.poke(flung));
                if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                    live.report_squishes(squishes, flings);
                }
            }
            SPart::ClickerGolden => {
                if let Some(c) = &mut s.clicker
                    && let Some((msg, _)) = c.game.claim_golden()
                {
                    caper_client::voice::play_squishy_sound(
                        caper_client::squishy::SquishySound::Dizzy,
                        c.game.total_clicks as u32,
                    );
                    c.set_banner(msg);
                    c.save();
                }
            }
            SPart::ClickerUpgrade(k) => {
                if let Some(c) = &mut s.clicker
                    && let Some(up_id) = c.game.visible_upgrades().get(k).map(|u| u.id)
                    && c.game.buy_upgrade(up_id)
                {
                    caper_client::voice::play_squishy_sound(
                        caper_client::squishy::SquishySound::Blep,
                        c.game.upgrades.len() as u32,
                    );
                    c.banner.clear();
                    c.save();
                }
            }
            SPart::ClickerGenerator(k) => {
                if let Some(c) = &mut s.clicker
                    && let Some(def) = caper_client::clicker::GENERATORS.get(k)
                    && c.game.buy_generator(def.id, c.buy_mode)
                {
                    caper_client::voice::play_squishy_sound(
                        caper_client::squishy::SquishySound::Boing,
                        c.game.owned_count(def.id),
                    );
                    c.save();
                }
            }
            SPart::ClickerBuyMode(k) => {
                if let Some(c) = &mut s.clicker
                    && let Some(mode) = caper_client::clicker::BuyMode::ALL.get(k)
                {
                    c.buy_mode = *mode;
                }
            }
            SPart::ClickerResetCancel => {
                if let Some(c) = &mut s.clicker {
                    c.confirm_reset = false;
                }
            }
            SPart::ClickerReset => {
                if let Some(c) = &mut s.clicker {
                    if c.confirm_reset {
                        c.confirm_reset = false;
                        c.game.reset_game();
                        c.set_banner("Jar rinsed clean. Fresh brine!".into());
                        c.last_earned.clear();
                        c.save();
                    } else {
                        c.confirm_reset = true;
                    }
                }
            }
            SPart::Text(_) => {}
            _ => {
                let voice = !s.snap.voice_started;
                let paused = s.snap.pause.is_some();
                let Some(live) = &mut self.live else { return };
                match part {
                    SPart::Level(k) => {
                        live.change_notifications(Scope::Account, Change::Level(Some(LEVELS[k])))
                    }
                    SPart::VoiceStarted => {
                        live.change_notifications(Scope::Account, Change::VoiceStarted(Some(voice)))
                    }
                    SPart::DndToggle => {
                        if paused {
                            live.pause(None);
                        } else {
                            let forever = PAUSE_PRESETS
                                .iter()
                                .position(|(_, p)| matches!(p, PausePreset::Forever));
                            live.pause(forever);
                        }
                    }
                    SPart::Pause(k) => live.pause(Some(k)),
                    SPart::RetryNotifications => live.load_notifications(),
                    SPart::Privacy(k) => live.save_privacy(DM_PRIVACY[k].0),
                    SPart::RetryPrivacy => live.load_privacy(),
                    SPart::Unblock(k) => live.unblock(k),
                    SPart::RetryBlocks => live.load_blocks(),
                    SPart::Filter(k) => live.set_activity_filter(Filter::ALL[k]),
                    SPart::UnreadOnly => live.toggle_unread_only(),
                    SPart::Open(k) => live.activity_action(k, true),
                    SPart::MarkRead(k) => live.activity_action(k, false),
                    SPart::LoadMore => live.load_activity(true, false),
                    SPart::RetryInbox => live.load_activity(false, true),
                    _ => {}
                }
                // A read changes the sidebar's count.
                self.dirty.sidebar = true;
                // Do Not Disturb's moon on your avatar and member row, and
                // the rail bell, follow at once.
                if matches!(part, SPart::DndToggle | SPart::Pause(_)) {
                    self.mutes_changed();
                }
                // An opened notification closes the inbox in this same frame,
                // over its row, rather than once its navigation drains.
                if matches!(part, SPart::Open(_)) {
                    self.inbox_changed();
                }
            }
        }
        self.settings_changed();
    }

    fn open_clicker(&mut self) {
        self.save_settings_return(SPart::Close);
        if let Some(s) = &mut self.settings {
            s.page = Page::Clicker;
            s.has_back = self.signin.is_none();
            s.scroll = 0.0;
            s.top = None;
            s.hover = None;
            s.pressed = None;
            s.focus = Some(SPart::Close);
            s.clicker = Some(clicker::ClickerState::load());
        }
        unsafe {
            SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
        }
        self.settings_changed();
    }

    /// The sign-in wordmark's caper (web's `/clicker` link): opens the
    /// Caper Clicker over the form, signed out on its local save.
    pub fn open_wordmark_clicker(&mut self) {
        self.set_signin_focus(false);
        self.close_settings();
        self.settings = Some(Settings::new(false, None));
        self.open_clicker();
        // Closing it goes back to the form, not to Settings.
        self.settings_back = None;
        self.events |= EV_SCREEN | EV_FOCUS;
    }

    pub fn pause_clicker_timer(&mut self) {
        if self.settings.as_ref().is_some_and(|s| {
            s.page == Page::Clicker || (s.page == Page::Settings && s.tab == Tab::About)
        }) {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
            }
            if let Some(s) = &mut self.settings {
                s.about_squishy_last = None;
            }
        }
    }

    pub fn resume_clicker_timer(&mut self) {
        if let Some(s) = self.settings.as_mut().filter(|s| s.page == Page::Clicker) {
            if let Some(c) = &mut s.clicker {
                // Keep real-time earnings accurate on resume without physics jump.
                let _ = c.step();
            }
            unsafe {
                SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
            }
            self.settings_changed();
        } else if let Some(s) = self
            .settings
            .as_mut()
            .filter(|s| s.page == Page::Settings && s.tab == Tab::About)
            && !s.about_squishy.is_idle_at_rest()
        {
            s.about_squishy_last = Some(std::time::Instant::now());
            unsafe {
                SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
            }
        }
    }

    pub fn clicker_tick(&mut self) {
        if let Some(s) = self
            .settings
            .as_mut()
            .filter(|s| s.page == Page::Settings && s.tab == Tab::About)
        {
            if unsafe { IsIconic(self.hwnd).as_bool() || GetForegroundWindow() != self.hwnd } {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
                }
                s.about_squishy_last = None;
                return;
            }
            let now = std::time::Instant::now();
            let dt = s
                .about_squishy_last
                .map_or(1.0 / 60.0, |last| now.duration_since(last).as_secs_f32());
            s.about_squishy_last = Some(now);
            s.about_squishy.set_reduced_motion(!crate::files::motion());
            if s.about_squishy.is_idle_at_rest() {
                if let (Some((squishes, flings)), Some(live)) =
                    (s.about_squishy_batcher.take(), &self.live)
                {
                    live.report_squishes(squishes, flings);
                }
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
                }
                s.about_squishy_last = None;
                return;
            }
            s.about_squishy.step(dt);
            if let (Some((squishes, flings)), Some(live)) =
                (s.about_squishy_batcher.tick(dt), &self.live)
            {
                live.report_squishes(squishes, flings);
            }
            self.dirty.settings = true;
            self.need = true;
            return;
        }
        let Some(s) = self.settings.as_mut().filter(|s| s.page == Page::Clicker) else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
            }
            return;
        };
        if unsafe { IsIconic(self.hwnd).as_bool() || GetForegroundWindow() != self.hwnd } {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), clicker::TIMER_CLICKER);
            }
            return;
        }
        let (before, flush, after, idle_at_rest) = match s.clicker.as_mut() {
            Some(c) => {
                let before = c.layout_sig();
                let flush = c.step();
                let after = c.layout_sig();
                (
                    Some(before),
                    flush,
                    Some(after),
                    c.squishy.is_idle_at_rest(),
                )
            }
            None => (None, None, None, true),
        };
        if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
            live.report_squishes(squishes, flings);
        }
        if before != after {
            self.settings_changed();
        } else if !idle_at_rest {
            self.dirty.settings = true;
            self.need = true;
        }
    }

    /// Settings' version reads its label again after "Copied".
    pub fn version_copied_tick(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_VERSION_COPIED);
        }
        if let Some(s) = &mut self.settings {
            s.version_copied = false;
            self.settings_changed();
        }
    }

    /// Input while Settings is open: it is modal, as egui's dialog.
    pub fn settings_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
    ) -> Option<Option<LRESULT>> {
        let done = Some(Some(LRESULT(0)));
        let s = self.settings.as_mut()?;
        match msg {
            WM_MOUSEMOVE => {
                self.pointer = Some((x, y));
                if let Some(p) = s.pressed.filter(|p| p.is_slider()) {
                    if let Some(v) = s.gauge_at(p, x) {
                        self.set_gauge(p, v, false);
                    }
                    return done;
                }
                if s.pressed == Some(SPart::Meter) {
                    if let Some(frac) = s.meter_scrub_at(x) {
                        s.scrub = Some(frac);
                        self.dirty.settings = true;
                        self.need = true;
                    }
                    return done;
                }
                if s.page == Page::Settings
                    && s.tab == Tab::About
                    && let Some(bounds) = s.part_rect(SPart::AboutMascot)
                {
                    if s.about_squishy.pressed || contains(bounds, x, y) {
                        let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
                        s.about_squishy.move_pointer(nx, ny);
                        s.about_squishy_last = Some(std::time::Instant::now());
                        unsafe {
                            SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
                        }
                        self.dirty.settings = true;
                        self.need = true;
                        if s.about_squishy.pressed {
                            return done;
                        }
                    } else if s.about_squishy.hovering {
                        s.about_squishy.leave_pointer();
                        self.dirty.settings = true;
                        self.need = true;
                    }
                }
                if s.page == Page::Clicker
                    && let Some(bounds) = s.part_rect(SPart::ClickerMascot)
                    && let Some(c) = &mut s.clicker
                {
                    if c.dragging || contains(bounds, x, y) {
                        let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
                        c.move_pointer(nx, ny);
                        self.dirty.settings = true;
                        self.need = true;
                        if c.dragging {
                            return done;
                        }
                    } else {
                        c.squishy.leave_pointer();
                    }
                }
                let hover = s.hit(x, y);
                if hover != s.hover {
                    s.hover = hover;
                    self.dirty.settings = true;
                    self.need = true;
                }
                done
            }
            WM_LBUTTONDOWN => {
                let part = s.hit(x, y);
                s.focus = part;
                s.pointer_focus = true;
                s.pressed = part;
                // A slider follows the pointer until it lets go.
                if let Some(p) = part.filter(|p| p.is_slider()) {
                    unsafe { SetCapture(self.hwnd) };
                    if let Some(v) = s.gauge_at(p, x) {
                        self.set_gauge(p, v, false);
                    }
                    return done;
                }
                if part == Some(SPart::AboutMascot)
                    && let Some(bounds) = s.part_rect(SPart::AboutMascot)
                {
                    let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
                    s.about_squishy.press(nx, ny);
                    caper_client::voice::play_squishy_sound(
                        caper_client::squishy::SquishySound::Squish,
                        s.about_squishy.pokes,
                    );
                    s.about_squishy_last = Some(std::time::Instant::now());
                    unsafe {
                        SetCapture(self.hwnd);
                        SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
                    }
                    self.dirty.settings = true;
                    self.need = true;
                    return done;
                }
                if part == Some(SPart::ClickerMascot)
                    && let Some(bounds) = s.part_rect(SPart::ClickerMascot)
                {
                    let (nx, ny) = crate::squishy::to_normalized(x, y, bounds);
                    if let Some(c) = s.clicker.as_mut() {
                        c.press(nx, ny);
                    }
                    unsafe { SetCapture(self.hwnd) };
                    self.dirty.settings = true;
                    self.need = true;
                    return done;
                }
                // Clicking or dragging the unified waveform pauses playback while
                // dragging and seeks cleanly on release with zero snap-back.
                if part.is_none()
                    && s.can_scrub_meter()
                    && let Some((mx, my, mw, mh)) = s.part_rect(SPart::Meter)
                    && contains((mx, my, mw, mh), x, y)
                    && let Some(frac) = s.meter_scrub_at(x)
                {
                    s.pressed = Some(SPart::Meter);
                    s.scrub = Some(frac);
                    unsafe { SetCapture(self.hwnd) };
                    self.audio_scrub_start(frac);
                    return done;
                }
                if part.is_none() && !s.on_card(x, y) {
                    self.close_settings_refocus();
                } else {
                    self.dirty.settings = true;
                    self.need = true;
                }
                done
            }
            WM_LBUTTONUP => {
                let pressed = s.pressed.take();
                if let Some(p) = pressed.filter(|p| p.is_slider()) {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let Some(v) = s.gauge_at(p, x) {
                        self.set_gauge(p, v, true);
                    }
                    return done;
                }
                if pressed == Some(SPart::Meter) {
                    let frac = s.meter_scrub_at(x).or(s.scrub);
                    s.scrub = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let Some(frac) = frac {
                        self.audio_seek(frac);
                    }
                    return done;
                }
                if pressed == Some(SPart::AboutMascot) {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if s.about_squishy.pressed {
                        let flung = s.about_squishy.release();
                        caper_client::voice::play_squishy_sound(
                            caper_client::squishy::SquishySound::for_release(s.about_squishy.mood),
                            s.about_squishy.pokes,
                        );
                        let flush = s.about_squishy_batcher.record(1, u32::from(flung));
                        if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                            live.report_squishes(squishes, flings);
                        }
                        s.about_squishy_last = Some(std::time::Instant::now());
                        unsafe {
                            SetTimer(Some(self.hwnd), clicker::TIMER_CLICKER, 16, None);
                        }
                    }
                    self.dirty.settings = true;
                    self.need = true;
                    return done;
                }
                if pressed == Some(SPart::ClickerMascot) {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let flush = s.clicker.as_mut().and_then(clicker::ClickerState::release);
                    if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                        live.report_squishes(squishes, flings);
                    }
                    self.settings_changed();
                    return done;
                }
                self.dirty.settings = true;
                self.need = true;
                if let Some(p) = pressed.filter(|p| s.hit(x, y) == Some(*p)) {
                    self.settings_activate(p);
                }
                done
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if s.pressed == Some(SPart::Meter) => {
                s.pressed = None;
                s.scrub = None;
                self.dirty.settings = true;
                self.need = true;
                done
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if s.pressed == Some(SPart::AboutMascot) => {
                s.pressed = None;
                if s.about_squishy.pressed {
                    let flung = s.about_squishy.release();
                    let flush = s.about_squishy_batcher.record(1, u32::from(flung));
                    if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                        live.report_squishes(squishes, flings);
                    }
                }
                self.dirty.settings = true;
                self.need = true;
                done
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if s.pressed == Some(SPart::ClickerMascot) => {
                s.pressed = None;
                let flush = s.clicker.as_mut().and_then(clicker::ClickerState::release);
                if let (Some((squishes, flings)), Some(live)) = (flush, &self.live) {
                    live.report_squishes(squishes, flings);
                }
                self.settings_changed();
                done
            }
            WM_MOUSEWHEEL => {
                let notches = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                s.scroll_by(-notches * 48.0);
                s.hover = self.pointer.and_then(|(x, y)| s.hit(x, y));
                self.dirty.settings = true;
                self.events |= EV_SCREEN;
                self.need = true;
                done
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click on a part, such as a switch turned straight back, arrives
            // as one; it presses again.
            // A double-click puts a volume back to 100%.
            WM_LBUTTONDBLCLK if s.hit(x, y).is_some_and(SPart::is_volume) => {
                let p = s.hit(x, y).unwrap_or(SPart::MicVolume);
                s.focus = Some(p);
                s.pointer_focus = true;
                self.set_gauge(p, crate::fill_bar::value::DEFAULT, true);
                done
            }
            WM_LBUTTONDBLCLK if s.hit(x, y).is_some() => {
                self.settings_input(WM_LBUTTONDOWN, wp, x, y)
            }
            WM_LBUTTONDBLCLK => done,
            WM_SETCURSOR => {
                let hand = self.pointer.is_some_and(|(x, y)| {
                    s.hit(x, y).is_some()
                        || (s.can_scrub_meter()
                            && s.part_rect(SPart::Meter).is_some_and(|r| contains(r, x, y)))
                });
                unsafe {
                    SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                }
                Some(Some(LRESULT(1)))
            }
            WM_KEYDOWN => {
                let page = s.body.3 - 48.0;
                let key = VIRTUAL_KEY(wp.0 as u16);
                // A focused volume steps by 5 with the arrows, Home and End.
                if let Some(p) = s.focus.filter(|p| p.is_volume())
                    && let Some((v, ..)) = s.gauge(p)
                {
                    use crate::fill_bar::value::{self, Key};
                    let step = match key {
                        VK_LEFT | VK_DOWN => Some(Key::Down),
                        VK_RIGHT | VK_UP => Some(Key::Up),
                        VK_HOME => Some(Key::Home),
                        VK_END => Some(Key::End),
                        _ => None,
                    };
                    if let Some(step) = step {
                        s.pointer_focus = false;
                        self.set_gauge(p, value::key(v, step), true);
                        return done;
                    }
                }
                match key {
                    VK_TAB => {
                        let backwards = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                        s.tab(backwards);
                        self.events |= EV_FOCUS;
                    }
                    VK_RETURN | VK_SPACE => {
                        if let Some(part) = s.focus {
                            self.settings_activate(part);
                        }
                        return done;
                    }
                    VK_ESCAPE => {
                        self.close_settings_refocus();
                        return done;
                    }
                    VK_UP => s.scroll_by(-48.0),
                    VK_DOWN => s.scroll_by(48.0),
                    VK_PRIOR => s.scroll_by(-page),
                    VK_NEXT => s.scroll_by(page),
                    VK_HOME => s.scroll_by(-f32::MAX / 2.0),
                    VK_END => s.scroll_by(f32::MAX / 2.0),
                    _ => return done,
                }
                self.dirty.settings = true;
                self.events |= EV_SCREEN;
                self.need = true;
                done
            }
            WM_CHAR => done,
            _ => None,
        }
    }

    // ---- the account footer and its menu ----

    /// The footer's gear (client DIPs).
    pub fn gear_rect(&self) -> Rect {
        (
            RAIL_W + self.sidebar_w() - 12.0 - 8.0 - 28.0,
            self.h - FOOT_H + (FOOT_CARD_H - 28.0) / 2.0,
            28.0,
            28.0,
        )
    }

    pub fn foot_shown(&self) -> bool {
        self.navigation_shown()
            && self.live.as_ref().is_some_and(|l| l.account_id.is_some())
            && self.c.is_live()
    }

    pub fn on_gear(&self, x: f32, y: f32) -> bool {
        self.foot_shown() && contains(self.gear_rect(), x, y)
    }

    /// Your avatar and name before the quick controls (client DIPs): Profile & Status menu.
    pub fn me_rect(&self) -> Rect {
        let (x, _) = self.foot_span();
        let (gx, gy, _, gh) = self.gear_rect();
        let right = self
            .visible_foot_buttons()
            .first()
            .map_or(gx, |&b| self.foot_button_rect(b).0);
        (x + 4.0, gy - 4.0, right - 4.0 - (x + 4.0), gh + 8.0)
    }

    pub fn on_me(&self, x: f32, y: f32) -> bool {
        self.foot_shown() && contains(self.me_rect(), x, y)
    }

    /// Mute and Deafen with their device chevrons show beside the gear, as
    /// on web, Linux and macOS; a narrow window leaves your name the room.
    pub fn foot_buttons_shown(&self) -> bool {
        self.foot_shown() && !self.is_narrow()
    }

    /// Visible quick controls beside the gear: Mic & Deafen split controls
    /// on desktop, none in narrow mode (the attached voice drawer carries them).
    pub fn visible_foot_buttons(&self) -> &'static [FootButton] {
        if !self.foot_shown() || self.is_narrow() {
            &[]
        } else {
            &FootButton::ALL
        }
    }

    /// Quick control `b` (client DIPs), right to left from the gear.
    pub fn foot_button_rect(&self, b: FootButton) -> Rect {
        let (gx, gy, _, gh) = self.gear_rect();
        let mut x = gx - 2.0;
        for &f in self.visible_foot_buttons().iter().rev() {
            x -= match f {
                FootButton::Mute | FootButton::Deafen => FOOT_BUTTON_W,
                FootButton::InputOptions | FootButton::OutputOptions => FOOT_CHEVRON_W,
            };
            if f == b {
                break;
            }
        }
        let w = match b {
            FootButton::Mute | FootButton::Deafen => FOOT_BUTTON_W,
            FootButton::InputOptions | FootButton::OutputOptions => FOOT_CHEVRON_W,
        };
        (x, gy - 2.0, w, gh + 4.0)
    }

    pub fn foot_button_at(&self, x: f32, y: f32) -> Option<FootButton> {
        self.visible_foot_buttons()
            .iter()
            .copied()
            .find(|&b| contains(self.foot_button_rect(b), x, y))
    }

    /// Clicks, Enter and UIA Invoke on the account bar's quick controls.
    /// Mute and Deafen apply to the next call when none is under way, as on web.
    pub fn foot_button_activate(&mut self, b: FootButton) {
        match b {
            FootButton::Mute => {
                if let Some(live) = &mut self.live {
                    live.toggle_mute();
                }
            }
            FootButton::Deafen => {
                if let Some(live) = &mut self.live {
                    live.toggle_deafen();
                }
            }
            FootButton::InputOptions => self.toggle_account_menu(MenuKind::Input),
            FootButton::OutputOptions => self.toggle_account_menu(MenuKind::Output),
        }
        self.dirty.sidebar = true;
        self.dirty.narrow = true;
        self.need = true;
    }

    /// A quick control's accessible name and tooltip.
    pub fn foot_button_name(&self, b: FootButton) -> String {
        let audio = self.live.as_ref().map(|l| &l.voice.state.audio);
        match b {
            FootButton::Mute if audio.is_some_and(|a| a.muted) => "Unmute",
            FootButton::Mute => "Mute",
            FootButton::Deafen if audio.is_some_and(|a| a.deafened) => "Undeafen",
            FootButton::Deafen => "Deafen",
            FootButton::InputOptions => "Input options",
            FootButton::OutputOptions => "Output options",
        }
        .into()
    }

    /// Your name's tooltip and help text: Do Not Disturb's end while it
    /// is your status.
    pub fn me_tip(&self) -> String {
        match self.live.as_ref().map(crate::live::Live::status) {
            Some(Status::DoNotDisturb) => self.pause_heading(),
            _ => "Set status or edit profile".into(),
        }
    }

    /// Do Not Disturb and its end while it is on.
    pub fn pause_heading(&self) -> String {
        match self.live.as_ref().and_then(crate::live::Live::paused) {
            Some(until) => format!("Do Not Disturb \u{b7} {until}"),
            None => "Do Not Disturb".into(),
        }
    }

    /// The open menu's heading, its accessible name.
    pub fn account_menu_name(&self) -> String {
        match self.account_menu.as_ref().map(|m| m.kind) {
            Some(MenuKind::Input) => "Input device".into(),
            Some(MenuKind::Output) => "Output device".into(),
            _ => "Profile and status".into(),
        }
    }

    /// The open menu's lines: Profile & Status (the statuses, then Do Not
    /// Disturb with its presets folded under it, then Edit profile…) or a
    /// chevron's System default and devices.
    fn account_lines(&self) -> Vec<Line> {
        let Some(m) = &self.account_menu else {
            return Vec::new();
        };
        match m.kind {
            MenuKind::DoNotDisturb => {
                let mut lines = vec![Line::Heading("Status".into())];
                for (i, status) in Status::ALL.into_iter().enumerate() {
                    let k = MENU_STATUS + i;
                    // Pausing notifications follows what others see.
                    if status == Status::DoNotDisturb {
                        lines.push(Line::Separator);
                    }
                    lines.push(match status {
                        Status::DoNotDisturb | Status::Invisible => Line::Detailed(k),
                        _ => Line::Item(k),
                    });
                    if status == Status::DoNotDisturb && m.pause_open {
                        lines.extend((0..PAUSE_PRESETS.len()).map(Line::Item));
                    }
                }
                lines.push(Line::Separator);
                lines.push(Line::Item(MENU_EDIT_PROFILE));
                lines
            }
            MenuKind::Input | MenuKind::Output => {
                let input = m.kind == MenuKind::Input;
                let n = self
                    .live
                    .as_ref()
                    .map_or(1, |l| l.voice.device_rows(input).len());
                std::iter::once(Line::Heading(
                    if input {
                        "Input device"
                    } else {
                        "Output device"
                    }
                    .into(),
                ))
                .chain((0..n).map(Line::Item))
                .collect()
            }
        }
    }

    /// The open menu's item `k`.
    pub fn account_item_label(&self, k: usize) -> String {
        let kind = self.account_menu.as_ref().map(|m| m.kind);
        let Some(v) = self.live.as_ref().map(|l| &l.voice) else {
            return String::new();
        };
        let input = match kind {
            Some(MenuKind::Input) => true,
            Some(MenuKind::Output) => false,
            _ => return menu_item(k).into(),
        };
        match v.device_rows(input).into_iter().nth(k) {
            Some((_, Some(name))) => name,
            Some((None, None)) => "System default".into(),
            _ => String::new(),
        }
    }

    /// Whether item `k` of a device menu follows the system default while
    /// named for its device, so it shows the Default tag.
    pub fn account_item_default(&self, k: usize) -> bool {
        let (Some(m), Some(live)) = (&self.account_menu, &self.live) else {
            return false;
        };
        k == 0
            && m.kind != MenuKind::DoNotDisturb
            && live.voice.device_rows(m.kind == MenuKind::Input)[0]
                .1
                .is_some()
    }

    /// Whether item `k` is your current status or the chosen device.
    pub fn account_item_checked(&self, k: usize) -> bool {
        let (Some(m), Some(live)) = (&self.account_menu, &self.live) else {
            return false;
        };
        match m.kind {
            MenuKind::DoNotDisturb => menu_status(k) == Some(live.status()),
            kind => live.voice.chosen_device_row(kind == MenuKind::Input) == Some(k),
        }
    }

    /// The status item `k` of the open Profile & Status menu sets.
    pub fn account_item_status(&self, k: usize) -> Option<Status> {
        self.account_menu
            .as_ref()
            .filter(|m| m.kind == MenuKind::DoNotDisturb)
            .and_then(|_| menu_status(k))
    }

    /// Item `k`'s second line: Do Not Disturb's end while it is your
    /// status, else what it does.
    pub fn account_item_detail(&self, k: usize) -> Option<String> {
        match self.account_item_status(k)? {
            Status::DoNotDisturb => Some(
                self.live
                    .as_ref()
                    .filter(|l| l.status() == Status::DoNotDisturb)
                    .and_then(crate::live::Live::paused)
                    .unwrap_or_else(|| "Pause notifications".into()),
            ),
            Status::Invisible => Some("Appear offline".into()),
            _ => None,
        }
    }

    /// The rail footer's tiles (`Notifications`, and team-only `Feedback`),
    /// while the account footer shows.
    pub fn inbox_rows(&self) -> Vec<crate::directs::Row> {
        if !self.foot_shown() {
            return Vec::new();
        }
        self.live
            .as_ref()
            .map_or_else(Vec::new, crate::live::Live::inbox_rows)
    }

    /// The band the whole bottom account card reserves at the sidebar's
    /// bottom: the account row plus any attached voice drawer.
    pub fn account_h(&self) -> f32 {
        FOOT_H + self.attached_call_h()
    }

    /// The bottom account card's left edge and width (client DIPs).
    pub fn foot_span(&self) -> (f32, f32) {
        if self.is_narrow() {
            (12.0, self.w - 24.0)
        } else {
            (RAIL_W + 12.0, self.sidebar_w() - 24.0)
        }
    }

    /// Rail footer tile `k` (client DIPs), pinned to the bottom of the 60 DIP
    /// Space Rail (or right above the full-width bottom card in narrow mode).
    pub fn inbox_rect(&self, k: usize) -> Rect {
        let n = self.inbox_rows().len();
        if n == 0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let total = n as f32 * RAIL_FOOT_ITEM + n.saturating_sub(1) as f32 * RAIL_FOOT_GAP;
        let bottom = if self.is_narrow() {
            self.h - self.account_h() - 10.0
        } else {
            self.h - FOOT_MARGIN - (FOOT_CARD_H - RAIL_FOOT_ITEM) / 2.0
        };
        (
            (RAIL_W - RAIL_FOOT_ITEM) / 2.0,
            bottom - total + k as f32 * RAIL_FOOT_PITCH,
            RAIL_FOOT_ITEM,
            RAIL_FOOT_ITEM,
        )
    }

    pub fn inbox_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.inbox_rows().len()).find(|&k| contains(self.inbox_rect(k), x, y))
    }

    /// Whether (`x`, `y`) is on the bottom account card's band (including any
    /// attached voice drawer), which covers the sidebar rows under it.
    pub fn on_account_panel(&self, x: f32, y: f32) -> bool {
        let (l, w) = self.foot_span();
        let h = self.account_h();
        self.foot_shown() && contains((l - 12.0, self.h - h, w + 24.0, h), x, y)
    }

    /// Opens rail footer tile `k`: the notification inbox, or the feedback page.
    pub fn open_inbox_row(&mut self, k: usize) {
        match self.inbox_rows().get(k).map(|r| r.kind) {
            Some(crate::directs::RowKind::Notifications) => self.open_inbox(),
            Some(crate::directs::RowKind::Feedback) => self.open_support(Page::Feedback),
            _ => {}
        }
    }

    /// The same, keeping keyboard focus on the rail tile.
    pub fn pick_inbox(&mut self, k: usize) {
        self.open_inbox_row(k);
        self.focus_side(crate::Side::Inbox(k));
    }

    pub fn track_inbox_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.inbox_at(x, y));
        if hover != self.hover_inbox {
            self.hover_inbox = hover;
            self.dirty.rail = true;
            self.dirty.narrow = true;
            self.need = true;
        }
    }

    /// The open menu (client DIPs), above the button that opened it, inside the sidebar.
    pub fn account_menu_rect(&self) -> Rect {
        let h = self.account_lines().iter().map(Line::height).sum::<f32>() + 12.0;
        let (_, my, _, _) = self.me_rect();
        let x = match self.account_menu.as_ref().map(|m| m.kind) {
            Some(MenuKind::Input) => self.foot_button_rect(FootButton::Mute).0,
            Some(MenuKind::Output) => self.foot_button_rect(FootButton::Deafen).0,
            _ => self.me_rect().0,
        };
        let (left, w) = self.foot_span();
        let x = x.min(left + w - MENU_W).max(left);
        (x, (my - 6.0 - h).max(8.0), MENU_W, h)
    }

    /// Item `k` of the open menu (client DIPs).
    pub fn account_item_rect(&self, k: usize) -> Rect {
        let (x, mut y, w, _) = self.account_menu_rect();
        y += 6.0;
        for line in self.account_lines() {
            if line.item() == Some(k) {
                return (x + 6.0, y, w - 12.0, line.height());
            }
            y += line.height();
        }
        (0.0, 0.0, 0.0, 0.0)
    }

    /// The open menu's items, top to bottom.
    pub fn account_items(&self) -> Vec<usize> {
        self.account_lines().iter().filter_map(Line::item).collect()
    }

    /// Opens menu `kind`, or closes the open one; another kind replaces it.
    pub fn toggle_account_menu(&mut self, kind: MenuKind) {
        self.account_menu = match &self.account_menu {
            Some(m) if m.kind == kind => None,
            _ => Some(AccountMenu {
                hover: None,
                kind,
                pause_open: false,
            }),
        };
        if kind != MenuKind::DoNotDisturb
            && self.account_menu.is_some()
            && let Some(live) = &mut self.live
            && live.voice.inputs.is_empty()
            && live.voice.outputs.is_empty()
        {
            live.voice.refresh_devices();
        }
        self.dirty.settings = true;
        self.dirty.sidebar = true;
        self.dirty.narrow = true;
        self.events |= EV_SCREEN | EV_FOCUS;
        self.need = true;
    }

    pub fn account_activate(&mut self, k: usize) {
        if let Some(m) = self.account_menu.as_mut().filter(|m| {
            m.kind == MenuKind::DoNotDisturb && menu_status(k) == Some(Status::DoNotDisturb)
        }) {
            m.pause_open = !m.pause_open;
            self.dirty.settings = true;
            self.dirty.sidebar = true;
            self.dirty.narrow = true;
            self.events |= EV_SCREEN | EV_FOCUS;
            self.need = true;
            return;
        }
        let kind = self
            .account_menu
            .take()
            .map_or(MenuKind::DoNotDisturb, |m| m.kind);
        self.dirty.settings = true;
        self.need = true;
        self.dirty.sidebar = true;
        self.dirty.narrow = true;
        self.events |= EV_SCREEN | EV_FOCUS;
        match kind {
            MenuKind::Input | MenuKind::Output => {
                self.pick_device(kind == MenuKind::Input, k);
                return;
            }
            MenuKind::DoNotDisturb if k == MENU_EDIT_PROFILE => {
                self.open_profile_editor();
                return;
            }
            MenuKind::DoNotDisturb => {}
        }
        if let Some(live) = &mut self.live {
            match menu_status(k) {
                Some(status) => live.set_status(status, None),
                // A preset under Do Not Disturb.
                None => live.set_status(Status::DoNotDisturb, Some(k)),
            }
        }
        // Your avatar's mark, the rail bell and the status under your name
        // follow at once; a failed save reverts them.
        self.mutes_changed();
        if self.settings.is_some() {
            self.settings_changed();
        }
    }

    /// Input while the account bar's menu is open.
    pub fn account_menu_input(
        &mut self,
        msg: u32,
        wp: WPARAM,
        x: f32,
        y: f32,
    ) -> Option<Option<LRESULT>> {
        let done = Some(Some(LRESULT(0)));
        let items = self.account_items();
        let hit = items
            .iter()
            .copied()
            .find(|&k| contains(self.account_item_rect(k), x, y));
        let inside = contains(self.account_menu_rect(), x, y);
        let kind = self.account_menu.as_ref()?.kind;
        // The control that opened the menu: its own click only closes it.
        let opener = match kind {
            MenuKind::DoNotDisturb => self.on_me(x, y),
            MenuKind::Input => self.foot_button_at(x, y) == Some(FootButton::InputOptions),
            MenuKind::Output => self.foot_button_at(x, y) == Some(FootButton::OutputOptions),
        };
        let m = self.account_menu.as_mut()?;
        match msg {
            WM_MOUSEMOVE => {
                if hit != m.hover {
                    m.hover = hit;
                    self.dirty.settings = true;
                    self.need = true;
                }
                if inside { done } else { None }
            }
            // The window takes double-clicks (CS_DBLCLKS), so a quick second
            // click in the menu arrives as WM_LBUTTONDBLCLK.
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(k) = hit {
                    self.account_activate(k);
                    return done;
                }
                if inside {
                    return done;
                }
                self.toggle_account_menu(kind);
                if opener { done } else { None }
            }
            WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_MBUTTONDBLCLK
                if inside =>
            {
                done
            }
            WM_KEYDOWN => {
                let n = items.len();
                let at = m.hover.and_then(|k| items.iter().position(|i| *i == k));
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_ESCAPE => self.toggle_account_menu(kind),
                    VK_DOWN => m.hover = Some(items[at.map_or(0, |k| (k + 1) % n)]),
                    VK_UP => m.hover = Some(items[at.map_or(n - 1, |k| (k + n - 1) % n)]),
                    VK_RETURN | VK_SPACE => {
                        if let Some(k) = m.hover {
                            self.account_activate(k);
                        }
                    }
                    _ => return done,
                }
                self.dirty.settings = true;
                self.events |= EV_FOCUS;
                self.need = true;
                done
            }
            WM_SETCURSOR if inside => {
                let cursor = if hit.is_some() { IDC_HAND } else { IDC_ARROW };
                unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
                Some(Some(LRESULT(1)))
            }
            _ => None,
        }
    }

    /// Signs out (egui's `logout`) and shows the sign-in form.
    pub fn logout(&mut self) {
        self.close_settings();
        self.close_dialog();
        self.close_menu();
        self.close_profile();
        self.profile = None;
        self.profile_drafts.clear();
        self.close_dm_menu();
        self.close_gifs(false);
        self.cancel_edit();
        self.cancel_reply();
        self.close_thread();
        // Edited drafts stay on the server for the next sign-in.
        self.flush_drafts();
        if let Some(live) = self.live.take() {
            self.live = Some(live.logout());
        }
        // Another account on this computer must never see these drafts.
        self.drafts.erase();
        self.composer.set_text(Vec::new());
        self.composer_changed();
        self.status = None;
        let mut s = crate::signin::SignIn::new();
        s.restoring = false;
        self.signin = Some(s);
        self.signin_screen_changed();
        self.set_signin_focus(true);
    }

    /// Draws the unified bottom account card (optional attached voice drawer
    /// on top + user row below) in sidebar-local or narrow-local DIPs.
    pub fn draw_foot(&self, g: &Gfx, dc: &ID2D1DeviceContext, h: f32) -> Result<()> {
        if !self.foot_shown() {
            return Ok(());
        }
        let Some(live) = &self.live else {
            return Ok(());
        };
        if !self.is_narrow() {
            self.draw_update_dock(g, dc)?;
        }
        let top = h - FOOT_H;
        let drawer_h = self.attached_call_h();
        let card_top = top - drawer_h;
        let width = if self.is_narrow() {
            self.w
        } else {
            self.sidebar_w()
        };
        let dx = if self.is_narrow() { 0.0 } else { RAIL_W };
        unsafe {
            dc.FillRectangle(
                &rect(0.0, card_top, width, h),
                &g.solid(crate::theme::surface_sidebar())?,
            );
        }
        let card = rect(12.0, card_top, width - 12.0, top + FOOT_CARD_H);
        // Web's card: its drop shadow (0 8px 24px) as stacked translucent
        // layers inside the panel's band, a fill between raised and the
        // sidebar, and a faint highlight along the inside of its top edge.
        let light = crate::theme::is_light();
        let shade = unsafe {
            dc.CreateSolidColorBrush(
                &gfx::color(0x000000, if light { 0.06 } else { 0.26 } / 8.0),
                None,
            )?
        };
        unsafe {
            dc.PushAxisAlignedClip(&rect(0.0, card_top, width, h), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        for k in (1..=8u8).rev() {
            let s = f32::from(k) * 2.0;
            let r = rect(
                card.left - s,
                card.top + 8.0 - s,
                card.right + s,
                card.bottom + 8.0 + s,
            );
            fill_round(dc, r, RADIUS_COMPOSER + s, &shade);
        }
        unsafe { dc.PopAxisAlignedClip() };
        let fill = mix(
            crate::theme::surface_sidebar(),
            crate::theme::surface_raised(),
            0.86,
        );
        fill_round(dc, card, RADIUS_COMPOSER, &g.solid(fill)?);
        let in_call = drawer_h > 0.0 && live.in_voice();
        if !light {
            let shine = unsafe { dc.CreateSolidColorBrush(&gfx::color(0xFFFFFF, 0.06), None)? };
            unsafe {
                dc.FillRectangle(
                    &rect(
                        card.left + RADIUS_COMPOSER,
                        card.top + 1.0,
                        card.right - RADIUS_COMPOSER,
                        card.top + 2.0,
                    ),
                    &shine,
                );
            }
        }
        if drawer_h > 0.0 {
            self.draw_call_drawer(g, dc, dx)?;
            unsafe {
                dc.FillRectangle(&rect(13.0, top - 1.0, width - 13.0, top), &g.brushes.border);
            }
        }
        // Your avatar and name open the anchored Profile & Status menu.
        let open = self.account_menu.as_ref().map(|m| m.kind);
        if self.me_hover || open == Some(MenuKind::DoNotDisturb) {
            let (mx, my, mw, mh) = self.me_rect();
            fill_round(
                dc,
                rect(mx - dx, my, mx - dx + mw, my + mh),
                RADIUS_COMPOSER - 4.0,
                &g.brushes.hover,
            );
        }
        let me = live.account_id.as_deref().unwrap_or_default();
        let p = crate::live::person(me, &live.account_name, live.account_avatar.clone());
        let (cx, cy) = (12.0 + 8.0 + 15.0, top + FOOT_CARD_H / 2.0);
        let bounds = rect(cx - 15.0, cy - 15.0, cx + 15.0, cy + 15.0);
        let picture = crate::avatars::draw(dc, &p.avatar, bounds, 30.0 * 0.3);
        if !picture {
            crate::avatars::circle(g, dc, &p.avatar, (cx, cy, 15.0), p.color, &p.initials)?;
        }
        let self_speaking = live.in_voice()
            && live.voice.speaking(
                &live.voice.self_id,
                live.voice.state.audio.muted,
                Instant::now(),
            );
        if self_speaking {
            let ring_r = rect(cx - 17.0, cy - 17.0, cx + 17.0, cy + 17.0);
            let radius = if picture { 30.0 * 0.3 + 2.0 } else { 17.0 };
            let ring_brush = g.solid(crate::theme::voice_green())?;
            unsafe {
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: ring_r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &ring_brush,
                    2.0,
                    None,
                );
            }
        }
        // The status you chose, shown at once rather than when the server
        // echoes it: invisible beats Do Not Disturb, which beats idle.
        let status = live.status();
        if status == Status::DoNotDisturb {
            // Do Not Disturb's moon on the avatar's corner.
            let badge = D2D1_ELLIPSE {
                point: windows_numerics::Vector2 {
                    X: cx + 11.0,
                    Y: cy + 11.0,
                },
                radiusX: 7.5,
                radiusY: 7.5,
            };
            unsafe { dc.FillEllipse(&badge, &g.brushes.raised) };
            icons::draw(
                dc,
                Icon::Moon,
                rect(cx + 6.0, cy + 6.0, cx + 16.0, cy + 16.0),
                crate::theme::text(),
                1.0,
            );
        } else if live.account_id.is_some() {
            // Own presence dot on the bottom-right corner of the avatar, matching the members list.
            let dot_ring = D2D1_ELLIPSE {
                point: windows_numerics::Vector2 {
                    X: cx + 12.0,
                    Y: cy + 12.0,
                },
                radiusX: 5.5,
                radiusY: 5.5,
            };
            unsafe { dc.FillEllipse(&dot_ring, &g.solid(fill)?) };
            let dot = D2D1_ELLIPSE {
                radiusX: 3.5,
                radiusY: 3.5,
                ..dot_ring
            };
            // Offline is a solid muted dot, never see-through.
            let dot_color = match status {
                Status::Invisible => crate::theme::text_muted(),
                Status::Idle => crate::theme::idle(),
                _ if live.own_online() => crate::theme::caper(),
                _ => crate::theme::text_muted(),
            };
            unsafe { dc.FillEllipse(&dot, &g.solid(dot_color)?) };
        }
        let (mx, _, mw, _) = self.me_rect();
        let name_w = mx - dx + mw - 6.0 - (cx + 21.0);
        if name_w >= 28.0 {
            let name = g.layout(
                &gfx::wide(&live.account_name),
                &g.formats.direct_unread,
                name_w.max(1.0),
            )?;
            unsafe { name.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
            crate::emoji::apply(&name, &live.account_name, 13.0, 1.0)?;
            let nm = gfx::metrics(&name);
            if status != Status::Online {
                let note = g.layout(
                    &gfx::wide(status.label()),
                    &g.formats.direct_note,
                    name_w.max(1.0),
                )?;
                unsafe { note.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                let h = nm.height + gfx::metrics(&note).height;
                text::draw(dc, &name, cx + 21.0, cy - h / 2.0, &g.brushes.text);
                text::draw(
                    dc,
                    &note,
                    cx + 21.0,
                    cy - h / 2.0 + nm.height,
                    &g.brushes.muted,
                );
            } else {
                text::draw(dc, &name, cx + 21.0, cy - nm.height / 2.0, &g.brushes.text);
            }
        }
        let buttons = self.visible_foot_buttons();
        if !buttons.is_empty() {
            let audio = &live.voice.state.audio;
            // Each device button and its chevron are one joined control, as
            // Discord's: flush, rounded only at the outer corners. The part
            // under the pointer takes the hover fill and its sibling half of
            // it, so both read as one; pressing deepens the pressed part.
            // A muted microphone or deafened output turns the pair red over
            // one wash, and hover deepens the red instead of greying it.
            let wash = unsafe {
                dc.CreateSolidColorBrush(&gfx::color(crate::theme::voice_off(), 0.16), None)?
            };
            if self.foot_buttons_shown() {
                for (button, chevron, off) in [
                    (FootButton::Mute, FootButton::InputOptions, audio.muted),
                    (
                        FootButton::Deafen,
                        FootButton::OutputOptions,
                        audio.deafened,
                    ),
                ] {
                    let (bx, by, _, bh) = self.foot_button_rect(button);
                    let (cx, _, cw, _) = self.foot_button_rect(chevron);
                    let pair = rect(bx - dx, by, cx - dx + cw, by + bh);
                    if off {
                        fill_round(dc, pair, RADIUS_ITEM, &wash);
                    }
                    let menu = if chevron == FootButton::InputOptions {
                        MenuKind::Input
                    } else {
                        MenuKind::Output
                    };
                    let lit = |b: FootButton| {
                        self.audio_hover == Some(b) || (b == chevron && open == Some(menu))
                    };
                    for (part, sibling) in [(button, chevron), (chevron, button)] {
                        let target = if self.audio_pressed == Some(part) && lit(part) {
                            1.5
                        } else if lit(part) {
                            1.0
                        } else if lit(sibling) {
                            0.5
                        } else {
                            0.0
                        };
                        let k = icon_motion::fade(
                            icon_motion::Surface::Sidebar,
                            part.index() as u32,
                            target,
                        );
                        if k <= 0.0 {
                            continue;
                        }
                        let (px, py, pw, ph) = self.foot_button_rect(part);
                        let color = if off {
                            crate::theme::voice_off()
                        } else {
                            crate::theme::text()
                        };
                        let fill = unsafe {
                            dc.CreateSolidColorBrush(&gfx::color(color, 0.08 * k), None)?
                        };
                        unsafe {
                            dc.PushAxisAlignedClip(
                                &rect(px - dx, py, px - dx + pw, py + ph),
                                D2D1_ANTIALIAS_MODE_ALIASED,
                            );
                            fill_round(dc, pair, RADIUS_ITEM, &fill);
                            dc.PopAxisAlignedClip();
                        }
                    }
                }
            }
            for &b in buttons {
                let (bx, by, bw, bh) = self.foot_button_rect(b);
                let r = rect(bx - dx, by, bx - dx + bw, by + bh);
                let menu = match b {
                    FootButton::InputOptions => Some(MenuKind::Input),
                    FootButton::OutputOptions => Some(MenuKind::Output),
                    _ => None,
                };
                let lit = self.audio_hover == Some(b) || (menu.is_some() && open == menu);
                let on = match b {
                    FootButton::Mute | FootButton::InputOptions => audio.muted,
                    FootButton::Deafen | FootButton::OutputOptions => audio.deafened,
                };
                let (icon, inset, kind) = match b {
                    FootButton::Mute if on => (Icon::MicOff, 5.0, icon_motion::Kind::Mic),
                    FootButton::Mute => (Icon::Mic, 5.0, icon_motion::Kind::Mic),
                    FootButton::Deafen if on => (Icon::VolumeX, 5.0, icon_motion::Kind::Headphones),
                    FootButton::Deafen => (Icon::Headphones, 5.0, icon_motion::Kind::Headphones),
                    _ => (Icon::ChevronDown, 2.0, icon_motion::Kind::Chevron),
                };
                let side = (bw - 2.0 * inset).min(18.0);
                let (ix, iy) = (r.left + (bw - side) / 2.0, r.top + (bh - side) / 2.0);
                // Mute and Deafen squash once as they toggle.
                let toggles = matches!(b, FootButton::Mute | FootButton::Deafen);
                let key = (icon_motion::Surface::Sidebar, kind, b.index() as u32);
                let pose = icon_motion::pose(key, lit, toggles && on);
                icons::draw_posed(
                    dc,
                    icon,
                    rect(ix, iy, ix + side, iy + side),
                    if on {
                        crate::theme::voice_off()
                    } else if lit {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                    pose,
                    kind.pivot_y(),
                );
            }
        }
        let (gx, gy, gw, gh) = self.gear_rect();
        let gx = gx - dx;
        let lit = self.gear_hover;
        if lit {
            fill_round(
                dc,
                rect(gx, gy, gx + gw, gy + gh),
                RADIUS_COMPOSER - 8.0,
                &g.brushes.hover,
            );
        }
        icon_motion::draw(
            dc,
            Icon::Settings,
            rect(gx + 5.0, gy + 5.0, gx + gw - 5.0, gy + gh - 5.0),
            if lit {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            1.0,
            (icon_motion::Surface::Sidebar, icon_motion::Kind::Gear, 0),
            lit,
        );
        if in_call {
            let edge = unsafe {
                dc.CreateSolidColorBrush(
                    &gfx::color(crate::theme::voice_green(), if light { 0.35 } else { 0.24 }),
                    None,
                )?
            };
            stroke_round(dc, card, RADIUS_COMPOSER, &edge);
        } else {
            stroke_round(dc, card, RADIUS_COMPOSER, &g.brushes.border);
        }
        Ok(())
    }

    /// Redraws Settings or the account bar's popover menu when they changed.
    pub fn draw_settings(&mut self, modal_open_before: bool) -> Result<()> {
        if !std::mem::take(&mut self.dirty.settings) {
            return Ok(());
        }
        let s = self.scale;
        let px = |v: f32| (v * s).ceil().max(1.0) as u32;
        let g = &self.g;
        if let Some(st) = &self.settings {
            let was_shown = std::mem::replace(&mut self.settings_shown, true);
            if !was_shown && modal_open_before {
                self.settings_p.ensure(g, px(self.w), px(self.h))?;
                self.settings_p.offset_settled(0.0, 0.0)?;
            } else {
                // Settings takes over the gear menu's panel: hiding it first makes
                // the move to the full window an entrance instead of cancelling it.
                if !was_shown {
                    self.settings_p.offset(-100_000.0, 0.0)?;
                }
                self.settings_p.ensure(g, px(self.w), px(self.h))?;
                self.settings_p.offset(0.0, 0.0)?;
            }
            self.settings_p.draw(s, |dc| st.draw(g, dc))?;
            unsafe {
                if st.slides.moving() {
                    SetTimer(Some(self.hwnd), TIMER_SWITCH, 16, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SWITCH);
                }
            }
            if st.page == Page::WhatsNew
                && let Some(live) = &mut self.live
                && !live.highlights.loading
                && live.highlights.error.is_none()
            {
                live.whats_new.displayed();
            }
            return Ok(());
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_SWITCH);
        }
        self.settings_shown = false;
        let Some(m) = &self.account_menu else {
            return self.settings_p.hide();
        };
        let (mx, my, mw, mh) = self.account_menu_rect();
        self.settings_p.ensure(g, px(mw), px(mh))?;
        self.settings_p.offset((mx * s).round(), (my * s).round())?;
        type Drawn = (Line, String, Option<String>, bool, bool);
        let lines: Vec<Drawn> = self
            .account_lines()
            .into_iter()
            .map(|line| {
                let (label, detail, checked, default) = match line.item() {
                    Some(k) => (
                        self.account_item_label(k),
                        self.account_item_detail(k),
                        self.account_item_checked(k),
                        self.account_item_default(k),
                    ),
                    None => (String::new(), None, false, false),
                };
                (line, label, detail, checked, default)
            })
            .collect();
        // Until notification settings load, Do Not Disturb's choices can't save.
        let can_pause = self.live.as_ref().is_some_and(crate::live::Live::can_pause);
        self.settings_p.draw(s, |dc| {
            unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
            let r = rect(0.5, 0.5, mw - 0.5, mh - 0.5);
            fill_round(dc, r, RADIUS_POPOVER, &g.brushes.surface);
            stroke_round(dc, r, RADIUS_POPOVER, &g.brushes.border);
            let mut y = 6.0;
            for (line, label, detail, checked, default) in &lines {
                let h = line.height();
                match line {
                    Line::Heading(heading) => {
                        let l = g.layout(&gfx::wide(heading), &g.formats.direct_note, mw - 32.0)?;
                        unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                        let lm = gfx::metrics(&l);
                        text::draw(dc, &l, 16.0, y + (h - lm.height) / 2.0, &g.brushes.muted);
                    }
                    Line::Separator => unsafe {
                        dc.FillRectangle(
                            &rect(12.0, y + 4.0, mw - 12.0, y + 5.0),
                            &g.brushes.border,
                        );
                    },
                    Line::Item(k) | Line::Detailed(k) => {
                        let (x, w) = (6.0, mw - 12.0);
                        if m.hover == Some(*k) {
                            fill_round(dc, rect(x, y, x + w, y + h), RADIUS_ITEM, &g.brushes.hover);
                        }
                        let disabled = m.kind == MenuKind::DoNotDisturb
                            && *k != MENU_EDIT_PROFILE
                            && !can_pause;
                        let brush = if disabled {
                            &g.brushes.muted
                        } else {
                            &g.brushes.text
                        };
                        let status = (m.kind == MenuKind::DoNotDisturb)
                            .then(|| menu_status(*k))
                            .flatten();
                        let dnd = status == Some(Status::DoNotDisturb);
                        let icon = match m.kind {
                            MenuKind::DoNotDisturb if *k == MENU_EDIT_PROFILE => Some(Icon::User),
                            MenuKind::DoNotDisturb if dnd => Some(Icon::Moon),
                            // Other statuses draw their dot; presets line
                            // up with Do Not Disturb's label.
                            MenuKind::DoNotDisturb => None,
                            MenuKind::Input => Some(Icon::Mic),
                            MenuKind::Output => Some(Icon::Volume),
                        };
                        let tint = if disabled {
                            crate::theme::text_muted()
                        } else {
                            crate::theme::text()
                        };
                        if let Some(icon) = icon {
                            icons::draw(
                                dc,
                                icon,
                                rect(x + 8.0, y + h / 2.0 - 8.0, x + 24.0, y + h / 2.0 + 8.0),
                                tint,
                                1.0,
                            );
                        }
                        // The dot others see on your avatar, solid.
                        let dot = match status {
                            Some(Status::Online) => Some(crate::theme::caper()),
                            Some(Status::Idle) => Some(crate::theme::idle()),
                            Some(Status::Invisible) => Some(crate::theme::text_muted()),
                            _ => None,
                        };
                        if let Some(dot) = dot {
                            let e = D2D1_ELLIPSE {
                                point: windows_numerics::Vector2 {
                                    X: x + 16.0,
                                    Y: y + h / 2.0,
                                },
                                radiusX: 4.5,
                                radiusY: 4.5,
                            };
                            unsafe { dc.FillEllipse(&e, &g.solid(dot)?) };
                        }
                        if dnd {
                            icons::draw(
                                dc,
                                if m.pause_open {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                rect(
                                    x + w - 24.0,
                                    y + h / 2.0 - 7.0,
                                    x + w - 10.0,
                                    y + h / 2.0 + 7.0,
                                ),
                                crate::theme::text_muted(),
                                1.0,
                            );
                        }
                        // The system default's device keeps its tag; its name gives way.
                        let tag = if *default {
                            let t = g.layout(&gfx::wide("Default"), &g.formats.direct_note, w)?;
                            unsafe { t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                            let tm = gfx::metrics(&t);
                            text::draw(
                                dc,
                                &t,
                                x + w - 32.0 - tm.width,
                                y + (h - tm.height) / 2.0,
                                &g.brushes.muted,
                            );
                            tm.width + 8.0
                        } else {
                            0.0
                        };
                        // Do Not Disturb's check sits left of its chevron.
                        let check_shift = if dnd { 18.0 } else { 0.0 };
                        let text_w = w - 62.0 - tag - check_shift;
                        let l = g.layout(&gfx::wide(label), &g.formats.dialog_note, text_w)?;
                        // A long device name ends in an ellipsis before the check.
                        unsafe {
                            l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                            let sign = DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                delimiter: 0,
                                delimiterCount: 0,
                            };
                            let ellipsis = g
                                .dwrite
                                .CreateEllipsisTrimmingSign(&g.formats.dialog_note)?;
                            l.SetTrimming(&sign, &ellipsis)?;
                        }
                        let lm = gfx::metrics(&l);
                        match detail {
                            Some(detail) => {
                                let d =
                                    g.layout(&gfx::wide(detail), &g.formats.direct_note, text_w)?;
                                unsafe { d.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
                                let dm = gfx::metrics(&d);
                                let top = y + (h - lm.height - dm.height) / 2.0;
                                text::draw(dc, &l, x + 32.0, top, brush);
                                text::draw(dc, &d, x + 32.0, top + lm.height, &g.brushes.muted);
                            }
                            None => {
                                text::draw(dc, &l, x + 32.0, y + (h - lm.height) / 2.0, brush);
                            }
                        }
                        if *checked {
                            icons::draw(
                                dc,
                                Icon::Check,
                                rect(
                                    x + w - 26.0 - check_shift,
                                    y + h / 2.0 - 8.0,
                                    x + w - 10.0 - check_shift,
                                    y + h / 2.0 + 8.0,
                                ),
                                crate::theme::text(),
                                1.0,
                            );
                        }
                    }
                }
                y += h;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn switches_rest_when_first_drawn_slide_on_change_and_turn_back_midway() {
        let slides = Slides::default();
        let t0 = Instant::now();
        let at = |ms: u64, on: bool, motion: bool| {
            slides.at_time(1, on, t0 + Duration::from_millis(ms), motion)
        };
        assert_eq!(at(0, true, true), 1.0, "opening never animates");
        assert!(!slides.moving());
        assert_eq!(
            at(10, false, true),
            1.0,
            "a change starts where the knob is"
        );
        let mid = at(40, false, true);
        assert!(mid > 0.0 && mid < 1.0 && slides.moving(), "{mid}");
        // Turned back on halfway: it returns from `mid`, not from 0.
        assert_eq!(at(40, true, true), mid);
        assert!(at(60, true, true) > mid);
        assert_eq!(at(40 + 140, true, true), 1.0);
        assert!(!slides.moving());
        assert_eq!(at(200, false, false), 0.0, "animations off: no slide");
        assert!(!slides.moving());
    }

    #[test]
    fn settings_and_tabbed_pages_keep_a_stable_height_across_content_changes() {
        // Switching from a short tab (Account) to a tall tab (Voice & audio)
        // must never resize the Settings card.
        let short = card_height(Page::Settings, 240.0, 960.0);
        let tall = card_height(Page::Settings, 720.0, 960.0);
        assert_eq!(short, SETTINGS_CARD_H);
        assert_eq!(short, tall);

        // Smaller windows clamp cleanly without differing across tabs.
        let clamped_short = card_height(Page::Settings, 240.0, 560.0);
        let clamped_tall = card_height(Page::Settings, 720.0, 560.0);
        assert_eq!(clamped_short, 560.0 - 48.0);
        assert_eq!(clamped_short, clamped_tall);

        // Notifications inbox keeps a fixed height while loading and filtering.
        assert_eq!(
            card_height(Page::Inbox, 120.0, 960.0),
            card_height(Page::Inbox, 900.0, 960.0)
        );
        assert_eq!(card_height(Page::Inbox, 120.0, 960.0), FIXED_PAGE_H);

        // Short read-only Connection details still fits its content.
        assert!(card_height(Page::Connection, 180.0, 960.0) < FIXED_PAGE_H);
    }
}
