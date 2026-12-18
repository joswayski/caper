//! Textures for the client: the web's Lucide icons, Caper's avatar mascots
//! (`caper_client::avatar_images`) and uploaded profile pictures.
//!
//! Every texture is made once and shared by every widget that shows it.
//! Uploaded pictures are cached by asset id, never by URL (signed URLs
//! re-sign daily), fetched and decoded off the main loop, and reported back
//! through the host channel; until one is ready, or if it fails, callers show
//! the person's mascot or initial. A picture is kept at the size the largest
//! avatar showing it draws (`Pictures::wanted`), not the size it decodes at.

use crate::host::Signal;
use caper_client::Rgba;
use caper_client::api::Api;
use caper_client::custom_emoji::CustomEmoji;
use caper_client::model::DirectGroup;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

/// Avatar textures are drawn at this size and scaled down by GTK.
const AVATAR_EDGE: u32 = 72;
/// Icons are drawn at twice their display size, for HiDPI.
const ICON_EDGE: u32 = 40;
const MAX_FETCHES: usize = 4;
/// The sizes uploaded pictures are kept at (`Pictures::wanted`), below
/// `caper_client::pictures::DISPLAY_EDGE`.
const PICTURE_EDGES: [u32; 2] = [48, 96];
/// Twemoji sheets are 2048px squares of 128px cells.
const SHEET_EDGE: usize = caper_client::emoji::SHEET_EDGE as usize;
const EMOJI_EDGE: usize = caper_client::emoji::CELL_EDGE as usize;
/// Emoji cells kept before the ones nothing shows are dropped.
const EMOJI_KEPT: usize = 128;
/// Release the decoded 16 MiB Twemoji sheet after this much idle time.
const EMOJI_SHEET_IDLE: Duration = Duration::from_secs(8);
/// Cap rendered mascot SVG textures in RAM.
const MAX_MASCOTS: usize = 128;

/// The Lucide icons the client draws (`desktop/resources/icons`, white
/// strokes recoloured per use).
macro_rules! icons {
    ($($name:ident => $file:literal,)* ; $($inline:ident => $svg:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        #[allow(dead_code)]
        pub enum Icon {
            $($name,)*
            $($inline,)*
        }

        fn icon_source(icon: Icon) -> &'static str {
            match icon {
                $(Icon::$name => include_str!(concat!("../../desktop/resources/icons/", $file, ".svg")),)*
                $(Icon::$inline => $svg,)*
            }
        }
    };
}

icons! {
    Send => "send",
    Users => "users",
    SmilePlus => "smile-plus",
    Smile => "smile",
    Gif => "gif",
    Reply => "reply",
    Thread => "thread",
    More => "ellipsis",
    Hash => "hash",
    Lock => "lock",
    Close => "x",
    ScreenShare => "screen-share",
    ScreenShareOff => "screen-share-off",
    LogOut => "log-out",
    FileText => "file-text",
    FileUp => "file-up",
    Play => "play",
    Pause => "pause",
    Plus => "plus",
    MessageCircle => "message-circle",
    Paperclip => "paperclip",
    Download => "download",
    ExternalLink => "external-link",
    Eye => "eye",
    EyeOff => "eye-off",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    Copy => "copy",
    Pin => "pin",
    PinOff => "pin-off",
    Search => "search",
    Settings => "settings",
    Bell => "bell",
    BellOff => "bell-off",
    Forward => "forward",
    Mic => "mic",
    MicOff => "mic-off",
    Headphones => "headphones",
    HeadphoneOff => "headphone-off",
    PhoneOff => "phone-off",
    Volume => "volume-2",
    VolumeOff => "volume-x",
    Pencil => "pencil",
    Trash => "trash-2",
    Link => "link",
    Inbox => "inbox",
    ArrowLeft => "arrow-left",
    ArrowRight => "arrow-right",
    Images => "images",
    Check => "check",
    RotateCcw => "rotate-ccw",
    Retry => "rotate-ccw",
    Message => "message-circle",
    Ban => "ban",
    AudioLines => "audio-lines",
    Speech => "speech",
    Crop => "crop",
    Menu => "menu",
    Archive => "archive",
    Restore => "archive-restore",
    Brush => "brush",
    Type => "type",
    Undo => "undo-2",
    Redo => "redo-2",
    Eraser => "eraser",
    History => "history",
    BellRing => "bell-ring",
    Flag => "flag",
    Lightbulb => "lightbulb",
    PawPrint => "paw-print",
    Plane => "plane",
    Trophy => "trophy",
    Utensils => "utensils",
    ;
    // Lucide's phone, for calls in DMs.
    Phone => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"/></svg>"##,
    Maximize => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" x2="14" y1="3" y2="10"/><line x1="3" x2="10" y1="21" y2="14"/></svg>"##,
    // Lucide's clock, for Schedule message.
    Clock => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/></svg>"##,
    // Lucide's moon, for Do Not Disturb.
    Moon => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"##,
    MoonFill => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#ffffff" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"##,
    // Lucide's life-buoy, for the Feedback utility button in the rail footer.
    LifeBuoy => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m4.93 4.93 4.24 4.24"/><path d="m14.83 9.17 4.24-4.24"/><path d="m14.83 14.83 4.24 4.24"/><path d="m9.17 14.83-4.24 4.24"/><circle cx="12" cy="12" r="4"/></svg>"##,
    // Slightly thicker corner-up-left reply arrow for the composer reply card.
    ReplyBold => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 14 4 9 9 4"/><path d="M20 20v-7a4 4 0 0 0-4-4H4"/></svg>"##,
    // Lucide's folder-plus, for Create category (as web).
    FolderPlus => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 10v6"/><path d="M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"##,
    // Lucide's badge-check, marking the official Caper space.
    BadgeCheck => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.85 8.62a4 4 0 0 1 4.78-4.77 4 4 0 0 1 6.74 0 4 4 0 0 1 4.78 4.78 4 4 0 0 1 0 6.74 4 4 0 0 1-4.77 4.78 4 4 0 0 1-6.75 0 4 4 0 0 1-4.78-4.77 4 4 0 0 1 0-6.76Z"/><path d="m9 12 2 2 4-4"/></svg>"##,
    // Lucide's user-plus, beside "joined the space." lines.
    UserPlus => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="19" x2="19" y1="8" y2="14"/><line x1="22" x2="16" y1="11" y2="11"/></svg>"##,
    // Lucide's user, for "Edit profile…" in the profile & status menu.
    User => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>"##,
    // Lucide's arrow-up for inline dictation / voice-note send button.
    ArrowUp => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 7-7 7 7"/><path d="M12 19V5"/></svg>"##,
    // Filled stop square for inline dictation and voice-note stop buttons.
    Square => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#ffffff" stroke="none"><rect width="12" height="12" x="6" y="6" rx="2.5"/></svg>"##,
    // Filled play triangle for audio check playback controls.
    PlayFilled => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#ffffff" stroke="none"><polygon points="6 4 20 12 6 20 6 4"/></svg>"##,
}

/// Menu items' icons stroke in the sidebar's muted grey, as menu buttons'.
pub const MENU_ICON_COLOR: &str = "#b9bcbe";

thread_local! {
    static MENU_ICONS: RefCell<HashMap<Icon, gdk::Texture>> = RefCell::default();
    static LUCIDE_ICONS: RefCell<HashMap<(String, String), gdk::Texture>> = RefCell::default();
}

/// Gives a `gio::MenuItem` `icon` (in `MENU_ICON_COLOR`), which
/// `ui::menu_icons` shows before its label.
pub fn set_menu_icon(item: &gtk::gio::MenuItem, icon: Icon) {
    let texture = MENU_ICONS.with_borrow_mut(|icons| {
        if let Some(texture) = icons.get(&icon) {
            return Some(texture.clone());
        }
        let svg = icon_source(icon).replace("#ffffff", MENU_ICON_COLOR);
        let texture = render_svg(svg.as_bytes(), ICON_EDGE)?;
        icons.insert(icon, texture.clone());
        Some(texture)
    });
    if let Some(texture) = texture {
        item.set_icon(&texture);
    }
}

/// What an avatar shows: an uploaded picture, a Caper mascot, or the
/// person's initial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Avatar {
    pub name: String,
    pub mascot: Option<u16>,
    /// The uploaded picture's asset id and signed URL.
    pub picture: Option<(String, String)>,
}

impl Avatar {
    pub fn new(
        name: &str,
        avatar_id: Option<i32>,
        asset: &Option<String>,
        url: &Option<String>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            mascot: caper_client::caper_avatar_index(avatar_id),
            picture: caper_client::pictures::Source::new(asset, url).map(|_| {
                (
                    asset.clone().unwrap_or_default(),
                    url.clone().unwrap_or_default(),
                )
            }),
        }
    }

    pub fn initial(&self) -> String {
        self.name
            .chars()
            .next()
            .unwrap_or('C')
            .to_uppercase()
            .collect()
    }
}

const MAX_PICTURES: usize = 512;
const MAX_ANIMATED_PICTURES: usize = 64;
const MAX_ANIMATED_BYTES: usize = 32 * 1024 * 1024;

fn animation_bytes(frames: &AnimationFrames) -> usize {
    frames
        .iter()
        .map(|(texture, _)| texture.width() as usize * texture.height() as usize * 4)
        .sum()
}

#[derive(Default)]
struct Pictures {
    /// Each loaded picture (an animation's first frame), and the edge it
    /// was fetched for (`Pictures::wanted`).
    ready: HashMap<String, (gdk::Texture, u32)>,
    /// Animated pictures' frames, beside their first frame in `ready`.
    animations: HashMap<String, Rc<AnimationFrames>>,
    /// Least-recently-used clock for bounding `ready` and `animations`.
    used: HashMap<String, u64>,
    clock: u64,
    /// The largest avatar that has asked for each picture, in device pixels.
    shown: HashMap<String, u32>,
    /// Asset ids being fetched, and the URL each last failed with (a
    /// re-signed URL tries again).
    loading: HashSet<String>,
    failed: HashMap<String, String>,
    /// Pictures (asset id and URL) asked for while the fetches were busy,
    /// the latest last: one starts as each fetch finishes.
    waiting: Vec<(String, String)>,
    /// Each loaded space icon's two glow colours (`caper_client::space_glow`),
    /// `None` for one without a clear colour.
    glows: HashMap<String, Option<[caper_client::space_glow::Rgb; 2]>>,
    /// Space icon assets whose glow colours should be computed off the UI thread.
    want_glow: HashSet<String>,
    /// Custom emoji: decoded whole and letterboxed, never cropped.
    whole: HashSet<String>,
    /// Bumped on sign-out so in-flight loads from the previous account drop.
    generation: u64,
}

impl Pictures {
    fn touch(&mut self, asset: &str) {
        self.clock = self.clock.wrapping_add(1);
        if let Some(slot) = self.used.get_mut(asset) {
            *slot = self.clock;
        } else {
            self.used.insert(asset.to_owned(), self.clock);
        }
    }

    fn trim(&mut self) {
        let mut animated_bytes: usize = self
            .animations
            .values()
            .map(|frames| animation_bytes(frames))
            .sum();
        while self.animations.len() > MAX_ANIMATED_PICTURES || animated_bytes > MAX_ANIMATED_BYTES {
            let Some((oldest, bytes)) = self
                .animations
                .iter()
                .min_by_key(|(k, _)| self.used.get(*k).copied().unwrap_or(0))
                .map(|(k, frames)| (k.clone(), animation_bytes(frames)))
            else {
                break;
            };
            self.animations.remove(&oldest);
            animated_bytes = animated_bytes.saturating_sub(bytes);
        }
        while self.ready.len() > MAX_PICTURES {
            let Some(oldest) = self
                .ready
                .keys()
                .min_by_key(|k| self.used.get(*k).copied().unwrap_or(0))
                .cloned()
            else {
                break;
            };
            self.ready.remove(&oldest);
            self.animations.remove(&oldest);
            self.used.remove(&oldest);
            self.shown.remove(&oldest);
            self.glows.remove(&oldest);
            self.want_glow.remove(&oldest);
            self.whole.remove(&oldest);
        }
    }
}

type DecodedSheet = (usize, Vec<u8>);

pub struct Images {
    /// Message media: attachments, link previews and GIFs.
    pub media: Rc<crate::media::Media>,
    /// Loopback media routes for FFmpeg, shared by voice and video.
    pub streams: std::rc::Rc<crate::playback::Streams>,
    /// The one voice message playing, app-wide (`crate::playback`).
    pub voice: std::rc::Rc<crate::playback::Voice>,
    api: Api,
    signals: async_channel::Sender<Signal>,
    icons: RefCell<HashMap<(Icon, String), gdk::Texture>>,
    mascots: RefCell<HashMap<u16, gdk::Texture>>,
    mascot_order: RefCell<VecDeque<u16>>,
    pictures: RefCell<Pictures>,
    /// Recently decoded Twemoji sheets (`caper_client::emoji::sheet`), LRU-ordered
    /// (up to 3 sheets kept warm so interleaved emoji don't re-decode 16 MiB PNGs),
    /// evicted after [`EMOJI_SHEET_IDLE`] without emoji lookups.
    emoji_sheet: Rc<RefCell<Vec<DecodedSheet>>>,
    emoji_sheet_timer: Rc<RefCell<Option<glib::SourceId>>>,
    /// Each emoji's 128px cell by catalog id, and the count past which cells
    /// nothing shows are dropped (`EMOJI_KEPT` at first).
    emoji: RefCell<HashMap<String, gdk::Texture>>,
    emoji_trim: Cell<usize>,
}

impl Drop for Images {
    fn drop(&mut self) {
        if let Some(timer) = self.emoji_sheet_timer.borrow_mut().take() {
            timer.remove();
        }
    }
}

impl Images {
    pub fn new(api: Api, signals: async_channel::Sender<Signal>) -> Self {
        let streams = std::rc::Rc::new(crate::playback::Streams::default());
        Self {
            media: Rc::new(crate::media::Media::new(api.clone(), signals.clone())),
            streams: streams.clone(),
            voice: std::rc::Rc::new(crate::playback::Voice::new(streams)),
            api,
            signals,
            icons: RefCell::default(),
            mascots: RefCell::default(),
            mascot_order: RefCell::default(),
            pictures: RefCell::default(),
            emoji_sheet: Rc::default(),
            emoji_sheet_timer: Rc::default(),
            emoji: RefCell::default(),
            emoji_trim: Cell::new(EMOJI_KEPT),
        }
    }

    fn arm_emoji_sheet_eviction(&self) {
        if let Some(timer) = self.emoji_sheet_timer.borrow_mut().take() {
            timer.remove();
        }
        let sheet = Rc::downgrade(&self.emoji_sheet);
        let timer_slot = Rc::downgrade(&self.emoji_sheet_timer);
        let id = glib::timeout_add_local_once(EMOJI_SHEET_IDLE, move || {
            if let Some(timer_slot) = timer_slot.upgrade() {
                *timer_slot.borrow_mut() = None;
            }
            if let Some(sheet) = sheet.upgrade() {
                sheet.borrow_mut().clear();
            }
        });
        *self.emoji_sheet_timer.borrow_mut() = Some(id);
    }

    /// `icon` stroked in `color` (`#rrggbb`).
    pub fn icon(&self, icon: Icon, color: &str) -> Option<gdk::Texture> {
        if let Some(texture) = self.icons.borrow().get(&(icon, color.to_owned())) {
            return Some(texture.clone());
        }
        let svg = icon_source(icon).replace("#ffffff", color);
        let texture = render_svg(svg.as_bytes(), ICON_EDGE)?;
        self.icons
            .borrow_mut()
            .insert((icon, color.to_owned()), texture.clone());
        Some(texture)
    }

    /// Do Not Disturb's moon, for an avatar's overlay: it covers the
    /// presence dot and lets the pointer through to its tooltip.
    pub fn moon_badge(&self) -> gtk::Box {
        let moon = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        moon.add_css_class("dnd-badge");
        moon.append(&self.icon_image(Icon::Moon, "#b9bcbe", 9));
        moon.set_halign(gtk::Align::End);
        moon.set_valign(gtk::Align::End);
        moon.set_can_target(false);
        moon.set_visible(false);
        moon
    }

    pub fn icon_image(&self, icon: Icon, color: &str, size: i32) -> gtk::Image {
        // Icons decorate a named control or sit beside their text; screen
        // readers skip them.
        let image = gtk::Image::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        if let Some(texture) = self.icon(icon, color) {
            image.set_paintable(Some(&texture));
        }
        image.set_pixel_size(size);
        if let Some(kind) = icon_motion(icon) {
            image.add_css_class(kind);
        }
        image
    }

    /// `entry`'s Twemoji, the same art every client draws.
    pub fn emoji(&self, entry: &caper_client::emoji::Entry) -> Option<gdk::Texture> {
        if let Some(texture) = self.emoji.borrow().get(&entry.id) {
            return Some(texture.clone());
        }
        let (x, y) = (entry.x as usize, entry.y as usize);
        if x + EMOJI_EDGE > SHEET_EDGE || y + EMOJI_EDGE > SHEET_EDGE {
            return None;
        }
        const MAX_DECODED_SHEETS: usize = 3;
        let mut decoded = self.emoji_sheet.borrow_mut();
        let sheet_idx =
            if let Some(pos) = decoded.iter().position(|(index, _)| *index == entry.sheet) {
                if pos + 1 < decoded.len() {
                    let hit = decoded.remove(pos);
                    decoded.push(hit);
                }
                decoded.len() - 1
            } else {
                if decoded.len() >= MAX_DECODED_SHEETS {
                    decoded.remove(0);
                }
                // Straight RGBA, the format GTK's own PNG loader produced for
                // the sheets, so `download` premultiplies exactly as before.
                let sheet = gdk::MemoryTexture::new(
                    SHEET_EDGE as i32,
                    SHEET_EDGE as i32,
                    gdk::MemoryFormat::R8g8b8a8,
                    &glib::Bytes::from_owned(caper_client::emoji::sheet_rgba(entry.sheet)?),
                    SHEET_EDGE * 4,
                );
                let mut pixels = vec![0; SHEET_EDGE * SHEET_EDGE * 4];
                sheet.download(&mut pixels, SHEET_EDGE * 4);
                decoded.push((entry.sheet, pixels));
                decoded.len() - 1
            };
        let (_, sheet) = &decoded[sheet_idx];
        let mut cell = Vec::with_capacity(EMOJI_EDGE * EMOJI_EDGE * 4);
        for row in y..y + EMOJI_EDGE {
            let start = (row * SHEET_EDGE + x) * 4;
            cell.extend_from_slice(&sheet[start..start + EMOJI_EDGE * 4]);
        }
        drop(decoded);
        self.arm_emoji_sheet_eviction();
        // `download` writes GDK's default format, premultiplied BGRA.
        let texture = texture_from(EMOJI_EDGE, EMOJI_EDGE, cell, true, true);
        let mut cells = self.emoji.borrow_mut();
        cells.insert(entry.id.clone(), texture.clone());
        // A browsed picker leaves thousands of cells behind (64 KiB each).
        // Past the mark, keep only those a widget still shows; when most
        // are showing, the mark moves up rather than trimming every time.
        if cells.len() > self.emoji_trim.get() {
            cells.retain(|_, cell| cell.ref_count() > 1);
            self.emoji_trim.set(EMOJI_KEPT.max(cells.len() * 2));
        }
        Some(texture)
    }

    /// Drops cached emoji textures that no widget currently displays and
    /// resets the trim watermark (e.g. after closing the Emoji Picker).
    pub fn trim_emoji(&self) {
        let mut cells = self.emoji.borrow_mut();
        cells.retain(|_, cell| cell.ref_count() > 1);
        self.emoji_trim.set(EMOJI_KEPT.max(cells.len() * 2));
    }

    /// Releases unreferenced decoded textures, emoji cells, and cached media
    /// when the window is minimized to background.
    pub fn release_hidden(&self) {
        self.trim_emoji();
        self.emoji_sheet.borrow_mut().clear();
        self.media.trim_idle();
        let mut guard = self.pictures.borrow_mut();
        let pictures = &mut *guard;
        pictures
            .animations
            .retain(|_, frames| Rc::strong_count(frames) > 1);
        pictures.ready.retain(|key, (texture, _)| {
            texture.ref_count() > 1 || pictures.animations.contains_key(key)
        });
        pictures
            .used
            .retain(|key, _| pictures.ready.contains_key(key));
    }

    /// Cuts the cells `entries` will show, a sheet at a time. Only one
    /// decoded sheet is kept, and lists such as ranked suggestions or the
    /// picker's tabs mix sheets, so cutting them in list order could decode
    /// the same 16 MiB sheet again for every switch. Hold the cells it
    /// returns until widgets show them, or a trim may release them first.
    #[must_use]
    pub fn warm_emoji<'a>(
        &self,
        entries: impl IntoIterator<Item = &'a caper_client::emoji::Entry>,
    ) -> Vec<gdk::Texture> {
        let mut cold: Vec<&caper_client::emoji::Entry> = {
            let cells = self.emoji.borrow();
            entries
                .into_iter()
                .filter(|entry| !cells.contains_key(&entry.id))
                .collect()
        };
        cold.sort_by_key(|entry| entry.sheet);
        cold.into_iter()
            .filter_map(|entry| self.emoji(entry))
            .collect()
    }

    /// `entry` as an image `size` pixels square.
    pub fn emoji_image(&self, entry: &caper_client::emoji::Entry, size: i32) -> gtk::Image {
        let image = gtk::Image::new();
        if let Some(texture) = self.emoji(entry) {
            image.set_paintable(Some(&texture));
        }
        image.set_pixel_size(size);
        image
    }

    /// The texture `avatar` shows now, `edge` device pixels square: its
    /// picture once loaded (starting the load otherwise), else its mascot.
    /// `None` draws the initial.
    pub fn avatar(&self, avatar: &Avatar, edge: u32) -> Option<gdk::Texture> {
        if let Some((asset, url)) = &avatar.picture
            && let Some(texture) = self.picture(asset, url, edge)
        {
            return Some(texture);
        }
        avatar.mascot.and_then(|index| self.mascot(index))
    }

    /// Like [`Self::avatar`], for a space icon whose glow colours should be
    /// computed on the background fetch thread.
    pub fn space_icon(&self, avatar: &Avatar, edge: u32) -> Option<gdk::Texture> {
        if let Some((asset, _)) = &avatar.picture {
            self.pictures.borrow_mut().want_glow.insert(asset.clone());
        }
        self.avatar(avatar, edge)
    }

    /// Whether `avatar`'s uploaded picture has loaded, so rows can tell
    /// when theirs changed.
    pub fn picture_ready(&self, avatar: &Avatar) -> bool {
        self.picture_ready_asset(avatar.picture.as_ref().map(|(asset, _)| asset.as_str()))
    }

    /// Zero-allocation version of [`Self::picture_ready`] for row diff keys.
    pub fn picture_ready_asset(&self, asset: Option<&str>) -> bool {
        asset.is_some_and(|asset| self.pictures.borrow().ready.contains_key(asset))
    }

    fn mascot(&self, index: u16) -> Option<gdk::Texture> {
        if let Some(texture) = self.mascots.borrow().get(&index) {
            return Some(texture.clone());
        }
        let texture = render_svg(
            caper_client::avatar_images::svg(usize::from(index))?.as_bytes(),
            AVATAR_EDGE,
        )?;
        let mut mascots = self.mascots.borrow_mut();
        let mut order = self.mascot_order.borrow_mut();
        while mascots.len() >= MAX_MASCOTS {
            let Some(oldest) = order.pop_front() else {
                break;
            };
            mascots.remove(&oldest);
        }
        mascots.insert(index, texture.clone());
        order.push_back(index);
        Some(texture)
    }

    /// The picture for an avatar `edge` device pixels square. One kept for
    /// smaller avatars shows meanwhile, and is fetched again at this size.
    fn picture(&self, asset: &str, url: &str, edge: u32) -> Option<gdk::Texture> {
        let mut pictures = self.pictures.borrow_mut();
        match pictures.shown.get_mut(asset) {
            Some(shown) => *shown = edge.max(*shown),
            None => {
                pictures.shown.insert(asset.to_owned(), edge);
            }
        }
        let ready = pictures.ready.get(asset).cloned();
        if ready.is_some() {
            pictures.touch(asset);
        }
        if pictures.outgrown(asset) {
            self.fetch(&mut pictures, asset, url);
        }
        ready.map(|(texture, _)| texture)
    }

    /// Starts fetching `asset`, unless it is on its way or failed at this
    /// URL; while the fetches are busy it waits its turn.
    fn fetch(&self, pictures: &mut Pictures, asset: &str, url: &str) {
        if pictures.loading.contains(asset)
            || pictures
                .failed
                .get(asset)
                .is_some_and(|failed| failed == url)
        {
            return;
        }
        if pictures.loading.len() >= MAX_FETCHES {
            // What was asked for last (the rows in view) goes first.
            pictures.waiting.retain(|(waiting, _)| waiting != asset);
            pictures.waiting.push((asset.to_owned(), url.to_owned()));
            return;
        }
        pictures.loading.insert(asset.to_owned());
        let edge = pictures.wanted(asset);
        let generation = pictures.generation;
        let animate = motion();
        let whole = pictures.whole.contains(asset);
        let want_glow = !whole && pictures.want_glow.contains(asset);
        let cairo_format = gtk::check_version(4, 14, 0).is_none();
        let (api, signals) = (self.api.clone(), self.signals.clone());
        let (asset, url) = (asset.to_owned(), url.to_owned());
        std::thread::spawn(move || {
            let mut image = api
                .fetch_media(&url)
                .ok()
                .and_then(|bytes| {
                    if whole {
                        caper_client::pictures::decode_whole(&bytes, animate)
                    } else {
                        caper_client::pictures::decode(&bytes, animate)
                    }
                })
                .filter(|frames| !frames.is_empty())
                .map(|frames| fit(frames, edge));
            let glow_colors = want_glow.then(|| {
                image
                    .as_ref()
                    .and_then(|frames| frames.first())
                    .and_then(|(first, _)| glow_for(first))
            });
            if cairo_format && let Some(frames) = &mut image {
                for (frame, _) in frames {
                    for pixel in frame.pixels.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                        let alpha = u16::from(pixel[3]);
                        if alpha < 255 {
                            for channel in &mut pixel[..3] {
                                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                            }
                        }
                    }
                }
            }
            let _ = signals.try_send(Signal::Picture {
                generation,
                asset,
                url,
                premultiplied_bgra: cairo_format,
                image,
                glow: glow_colors,
                edge,
            });
        });
    }

    /// The current image cache generation, for local inserts that bypass a fetch.
    pub fn generation(&self) -> u64 {
        self.pictures.borrow().generation
    }

    /// A fetch finished: keep the picture, or remember the URL that failed.
    /// `edge` is the size the fetch kept it at (`DISPLAY_EDGE` for a picture
    /// this client just prepared, which is whole).
    /// `precomputed_glow` is `Some(colors)` for space icons computed off-thread,
    /// or `None` for non-space-icon avatars/emoji.
    pub fn loaded(
        &self,
        generation: u64,
        asset: String,
        url: String,
        frames: Option<caper_client::pictures::Frames>,
        precomputed_glow: Option<Option<[caper_client::space_glow::Rgb; 2]>>,
        edge: u32,
    ) {
        self.loaded_with_format(
            generation,
            asset,
            url,
            false,
            frames,
            precomputed_glow,
            edge,
        );
    }

    /// Like [`Self::loaded`], accepting frames already converted to
    /// premultiplied BGRA on the background fetch thread.
    #[allow(clippy::too_many_arguments)]
    pub fn loaded_with_format(
        &self,
        generation: u64,
        asset: String,
        url: String,
        premultiplied_bgra: bool,
        frames: Option<caper_client::pictures::Frames>,
        precomputed_glow: Option<Option<[caper_client::space_glow::Rgb; 2]>>,
        edge: u32,
    ) {
        let mut pictures = self.pictures.borrow_mut();
        if generation != pictures.generation {
            return;
        }
        pictures.loading.remove(&asset);
        if let Some(glow_colors) = precomputed_glow {
            pictures.glows.insert(asset.clone(), glow_colors);
        }
        let frames: Option<AnimationFrames> = frames.and_then(|frames| {
            frames
                .into_iter()
                .map(|(image, delay)| {
                    crate::media::texture_owned(image, premultiplied_bgra)
                        .map(|texture| (texture, delay))
                })
                .collect()
        });
        match frames.filter(|frames| !frames.is_empty()) {
            Some(frames) => {
                pictures.failed.remove(&asset);
                pictures
                    .ready
                    .insert(asset.clone(), (frames[0].0.clone(), edge));
                if frames.len() > 1 {
                    pictures.animations.insert(asset.clone(), Rc::new(frames));
                } else {
                    pictures.animations.remove(&asset);
                }
                pictures.touch(&asset);
                pictures.trim();
            }
            None => {
                if pictures.failed.len() >= 512 {
                    pictures.failed.clear();
                }
                pictures.failed.insert(asset, url);
            }
        }
        // The fetch that finished makes room for one that waited.
        while pictures.loading.len() < MAX_FETCHES
            && let Some((asset, url)) = pictures.waiting.pop()
        {
            if pictures.outgrown(&asset) {
                self.fetch(&mut pictures, &asset, &url);
            }
        }
    }

    /// A custom emoji's picture (whole, on a transparent square) for
    /// `edge` device pixels, starting its load; `None` until it loads, and
    /// when it fails, so callers show its `:name:`.
    pub fn custom_emoji(&self, emoji: &CustomEmoji, edge: u32) -> Option<gdk::Texture> {
        let source = emoji.source()?;
        {
            let mut pictures = self.pictures.borrow_mut();
            if !pictures.whole.contains(source.asset) {
                pictures.whole.insert(source.asset.to_owned());
            }
        }
        self.picture(source.asset, source.url.unwrap_or_default(), edge)
    }

    /// Whether a custom emoji's picture has loaded, so rows can tell when
    /// theirs changed.
    pub fn custom_emoji_ready(&self, emoji: Option<&CustomEmoji>) -> bool {
        emoji.is_some_and(|emoji| {
            self.pictures
                .borrow()
                .ready
                .contains_key(&emoji.emoji_asset)
        })
    }

    /// A reaction's emoji `size` px square: a custom emoji's picture
    /// (playing like profile pictures, its first frame with reduced
    /// motion), else its `:name:` until it loads or when it fails; a
    /// standard emoji as text. Named `:name:` for screen readers.
    pub fn reaction_emoji(
        &self,
        emoji: &str,
        custom: Option<&CustomEmoji>,
        size: i32,
        markup_size: &str,
    ) -> gtk::Widget {
        let label = caper_client::custom_emoji::label(emoji, custom);
        let edge = u32::try_from(size * 2).unwrap_or(64);
        if caper_client::custom_emoji::is_custom(emoji)
            && let Some(custom) = custom
            && let Some(texture) = self.custom_emoji(custom, edge)
        {
            let image: gtk::Image = crate::app::named("GtkImage", &label);
            image.set_pixel_size(size);
            image.add_css_class("custom-emoji");
            let frames = self
                .pictures
                .borrow()
                .animations
                .get(&custom.emoji_asset)
                .cloned()
                .filter(|_| motion());
            let texture = match frames {
                Some(frames) => crate::animate::play(&image, &frames, 0, |image, frame| {
                    if let Some(image) = image.downcast_ref::<gtk::Image>() {
                        image.set_paintable(Some(frame));
                    }
                }),
                None => texture,
            };
            image.set_paintable(Some(&texture));
            return image.upcast();
        }
        let text = gtk::Label::new(None);
        if caper_client::custom_emoji::is_custom(emoji) {
            text.set_label(&label);
            text.add_css_class("custom-emoji-name");
        } else {
            text.set_markup(&format!(
                "<span font_size=\"{markup_size}\">{}</span>",
                glib::markup_escape_text(emoji)
            ));
        }
        text.upcast()
    }

    /// An animated picture's frames, once loaded.
    fn animation(&self, avatar: &Avatar) -> Option<Rc<AnimationFrames>> {
        let (asset, _) = avatar.picture.as_ref()?;
        self.pictures.borrow().animations.get(asset).cloned()
    }

    /// `avatar`'s glow colours: its loaded picture's, else (an initial, a
    /// picture still loading or without a clear colour) Caper green.
    pub fn glow_colors(&self, avatar: &Avatar) -> [caper_client::space_glow::Rgb; 2] {
        let pictures = self.pictures.borrow();
        avatar
            .picture
            .as_ref()
            .filter(|(asset, _)| pictures.ready.contains_key(asset))
            .and_then(|(asset, _)| *pictures.glows.get(asset)?)
            .unwrap_or(caper_client::space_glow::DEFAULT_COLORS)
    }

    pub fn clear_pictures(&self) {
        self.media.clear();
        if let Some(timer) = self.emoji_sheet_timer.borrow_mut().take() {
            timer.remove();
        }
        self.emoji_sheet.borrow_mut().clear();
        let mut pictures = self.pictures.borrow_mut();
        pictures.generation = pictures.generation.wrapping_add(1);
        pictures.loading.clear();
        pictures.ready.clear();
        pictures.animations.clear();
        pictures.used.clear();
        pictures.shown.clear();
        pictures.waiting.clear();
        pictures.failed.clear();
        pictures.glows.clear();
        pictures.want_glow.clear();
        pictures.whole.clear();
    }
}

/// A Lucide icon the shared set lacks, from its SVG elements (`elements`),
/// stroked in `color` (`#rrggbb`). Screen readers skip it, as `icon_image`.
pub fn lucide_image(elements: &str, color: &str, size: i32) -> gtk::Image {
    let texture = LUCIDE_ICONS.with_borrow_mut(|icons| {
        let key = (elements.to_owned(), color.to_owned());
        if let Some(texture) = icons.get(&key) {
            return Some(texture.clone());
        }
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" \
             fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" stroke-linecap=\"round\" \
             stroke-linejoin=\"round\">{elements}</svg>"
        );
        let texture = render_svg(svg.as_bytes(), ICON_EDGE)?;
        if icons.len() >= 256 {
            icons.clear();
        }
        icons.insert(key, texture.clone());
        Some(texture)
    });
    let image = gtk::Image::builder()
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    if let Some(texture) = texture {
        image.set_paintable(Some(&texture));
    }
    image.set_pixel_size(size);
    image
}

fn render_svg(svg: &[u8], edge: u32) -> Option<gdk::Texture> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(edge, edge)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            edge as f32 / tree.size().width(),
            edge as f32 / tree.size().height(),
        ),
        &mut pixmap.as_mut(),
    );
    Some(texture_from(
        edge as usize,
        edge as usize,
        pixmap.take(),
        false,
        true,
    ))
}

/// A texture from `pixels`: BGRA (`bgra`) or RGBA, premultiplied or
/// straight alpha. The cairo renderer converts a texture to cairo's format,
/// premultiplied BGRA, on every frame that draws it. GTK 4.14 and later copy
/// that format as is (other formats go through a threaded per-pixel
/// conversion); GTK 4.8 converts only straight alpha without floats. So
/// textures are stored in whichever this GTK draws cheapest.
pub fn texture_from(
    width: usize,
    height: usize,
    mut pixels: Vec<u8>,
    bgra: bool,
    premultiplied: bool,
) -> gdk::Texture {
    thread_local! {
        static CAIRO_FORMAT: bool = gtk::check_version(4, 14, 0).is_none();
    }
    let format = if CAIRO_FORMAT.with(|cairo| *cairo) {
        if !bgra || !premultiplied {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                if !bgra {
                    pixel.swap(0, 2);
                }
                let alpha = u16::from(pixel[3]);
                if !premultiplied && alpha < 255 {
                    for channel in &mut pixel[..3] {
                        *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                    }
                }
            }
        }
        gdk::MemoryFormat::B8g8r8a8Premultiplied
    } else {
        if premultiplied {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                let alpha = u16::from(pixel[3]);
                if alpha > 0 && alpha < 255 {
                    for channel in &mut pixel[..3] {
                        *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                    }
                }
            }
        }
        if bgra {
            gdk::MemoryFormat::B8g8r8a8
        } else {
            gdk::MemoryFormat::R8g8b8a8
        }
    };
    gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        format,
        &glib::Bytes::from_owned(pixels),
        width * 4,
    )
    .into()
}

/// The Caper wordmark at `width`×`height` pixels.
pub fn wordmark(width: u32, height: u32) -> Option<gdk::Texture> {
    svg_texture(
        include_bytes!("../../../web/public/caper-wordmark.svg"),
        width,
        height,
    )
}

/// The Caper face that heads What's new and the update review.
pub fn caper_face(size: u32) -> Option<gdk::Texture> {
    svg_texture(
        include_bytes!("../../../web/public/caper-face.svg"),
        size,
        size,
    )
}

fn svg_texture(svg: &[u8], width: u32, height: u32) -> Option<gdk::Texture> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            width as f32 / tree.size().width(),
            height as f32 / tree.size().height(),
        ),
        &mut pixmap.as_mut(),
    );
    Some(texture_from(
        width as usize,
        height as usize,
        pixmap.take(),
        false,
        true,
    ))
}

/// An animated picture's frames and how long each shows.
type AnimationFrames = crate::animate::Frames;

/// How `icon` moves while the pointer rests on its button, as Discord's
/// icons: style.css's `motion-*` rule of that name (a gear's turn, a bell's
/// wiggle), only while animations are on.
fn icon_motion(icon: Icon) -> Option<&'static str> {
    Some(match icon {
        Icon::Settings => "motion-gear",
        Icon::Bell | Icon::BellOff | Icon::BellRing | Icon::Phone | Icon::PhoneOff => "motion-bell",
        Icon::Mic | Icon::MicOff | Icon::Thread | Icon::Copy | Icon::Link | Icon::ExternalLink => {
            "motion-lift"
        }
        Icon::Headphones | Icon::HeadphoneOff => "motion-rock",
        Icon::ChevronDown | Icon::Download => "motion-nudge",
        Icon::Smile | Icon::SmilePlus => "motion-emoji",
        Icon::Plus => "motion-plus",
        Icon::Gif => "motion-gif",
        Icon::Reply => "motion-back",
        Icon::Forward => "motion-forward",
        Icon::Pin | Icon::PinOff => "motion-pin",
        Icon::Users => "motion-grow",
        Icon::Search => "motion-search",
        Icon::Moon => "motion-moon",
        Icon::Send => "motion-send",
        Icon::Close => "motion-close",
        Icon::Trash => "motion-shake",
        Icon::More => "motion-more",
        Icon::Pencil => "motion-pencil",
        _ => return None,
    })
}

/// Whether pictures may move: GTK's animation setting, which follows the
/// desktop's reduced-motion choice.
pub fn motion() -> bool {
    gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations())
}

impl Pictures {
    /// The edge `asset` is kept at: the first of `PICTURE_EDGES` that covers
    /// the largest avatar showing it. A picture stays decoded, an animation
    /// in every frame, so one only rows show is not kept at the size a
    /// profile editor draws it.
    fn wanted(&self, asset: &str) -> u32 {
        let shown = self.shown.get(asset).copied().unwrap_or(0);
        PICTURE_EDGES
            .into_iter()
            .find(|edge| shown <= *edge)
            .unwrap_or(caper_client::pictures::DISPLAY_EDGE)
    }

    /// Whether `asset` is missing, or kept smaller than an avatar now wants.
    fn outgrown(&self, asset: &str) -> bool {
        self.ready
            .get(asset)
            .is_none_or(|(_, kept)| *kept < self.wanted(asset))
    }
}

/// A picture's frames at most `edge` pixels square.
fn fit(frames: caper_client::pictures::Frames, edge: u32) -> caper_client::pictures::Frames {
    frames
        .into_iter()
        .map(|(frame, delay)| {
            let [width, height] = frame.size;
            if width.max(height) <= edge as usize || frame.pixels.len() != width * height * 4 {
                return (frame, delay);
            }
            let image = image::RgbaImage::from_raw(width as u32, height as u32, frame.pixels)
                .expect("the frame holds its size in pixels");
            let fitted = image::imageops::thumbnail(&image, edge, edge);
            (Rgba::from_image(fitted), delay)
        })
        .collect()
}

/// A picture's glow colours, sampled at most 32 px square.
pub fn glow_for(image: &Rgba) -> Option<[caper_client::space_glow::Rgb; 2]> {
    let [width, height] = image.size;
    if width.max(height) <= 32 {
        return caper_client::space_glow::icon_colors(&image.pixels);
    }
    let full = image::RgbaImage::from_raw(width as u32, height as u32, image.pixels.clone())?;
    caper_client::space_glow::icon_colors(&image::imageops::thumbnail(&full, 32, 32))
}

/// A group DM's picture, as web's GroupAvatar: two of its other members
/// overlapping in a `size` square (the front one lower right), or one at
/// full size when only one is left.
#[derive(Clone)]
pub struct GroupAvatarView {
    pub root: gtk::Overlay,
    single: AvatarView,
    back: AvatarView,
    front: AvatarView,
}

impl GroupAvatarView {
    pub fn new(size: i32) -> Self {
        let face = size * 2 / 3;
        let single = AvatarView::new(size, false);
        let back = AvatarView::new(face, false);
        let front = AvatarView::new(face, false);
        front.root.add_css_class("group-avatar-front");
        front.root.set_halign(gtk::Align::End);
        front.root.set_valign(gtk::Align::End);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.set_size_request(size, size);
        let root = gtk::Overlay::new();
        root.set_child(Some(&frame));
        root.add_overlay(&single.root);
        root.add_overlay(&back.root);
        root.add_overlay(&front.root);
        root.set_valign(gtk::Align::Start);
        root.set_halign(gtk::Align::Start);
        root.set_can_target(false);
        Self {
            root,
            single,
            back,
            front,
        }
    }

    pub fn set(&self, images: &Images, group: &DirectGroup, me: Option<&str>) {
        let faces: Vec<Avatar> = group
            .faces(me)
            .into_iter()
            .map(|peer| {
                Avatar::new(
                    &peer.display_name,
                    peer.avatar_id,
                    &peer.avatar_asset,
                    &peer.avatar_url,
                )
            })
            .collect();
        let pair = faces.len() > 1;
        self.single.root.set_visible(!pair);
        self.back.root.set_visible(pair);
        self.front.root.set_visible(pair);
        match faces.as_slice() {
            [front, back, ..] => {
                self.front.set(images, front);
                self.back.set(images, back);
            }
            [only] => self.single.set(images, only),
            [] => {}
        }
    }
}

/// An avatar widget: the picture or mascot, else the initial on a raised
/// circle, with an optional presence dot.
#[derive(Clone)]
pub struct AvatarView {
    pub root: gtk::Overlay,
    picture: gtk::Image,
    size: i32,
    initial: gtk::Label,
    dot: Option<gtk::Box>,
}

impl AvatarView {
    pub fn new(size: i32, presence: bool) -> Self {
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.add_css_class("avatar");
        frame.set_size_request(size, size);
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.set_valign(gtk::Align::Start);
        frame.set_halign(gtk::Align::Start);
        // Avatars are square: an image at a fixed pixel size has exactly
        // that natural size, where a picture would ask for its texture's.
        // Beside the person's name wherever it shows, so screen readers
        // skip it.
        let picture = gtk::Image::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        picture.set_pixel_size(size);
        let initial = gtk::Label::new(None);
        initial.add_css_class("initial");
        initial.set_size_request(size, size);
        frame.append(&picture);
        frame.append(&initial);
        let root = gtk::Overlay::new();
        root.set_child(Some(&frame));
        root.set_valign(gtk::Align::Start);
        root.set_halign(gtk::Align::Start);
        let dot = presence.then(|| {
            let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            dot.add_css_class("presence");
            dot.set_halign(gtk::Align::End);
            dot.set_valign(gtk::Align::End);
            root.add_overlay(&dot);
            dot
        });
        Self {
            root,
            picture,
            size,
            initial,
            dot,
        }
    }

    pub fn clear(&self) {
        crate::animate::stop(&self.picture);
        self.picture.set_paintable(None::<&gdk::Paintable>);
    }

    pub fn set(&self, images: &Images, avatar: &Avatar) {
        let edge = (self.size * self.root.scale_factor()).max(0) as u32;
        let texture = images.avatar(avatar, edge);
        let animation = images.animation(avatar).filter(|_| motion());
        match texture {
            Some(texture) => {
                // Every avatar plays on one timeline: a row filled again
                // keeps its animation's place instead of blinking back to
                // the first frame.
                let texture = match &animation {
                    Some(frames) => {
                        crate::animate::play(&self.picture, frames, 0, |image, frame| {
                            if let Some(image) = image.downcast_ref::<gtk::Image>() {
                                image.set_paintable(Some(frame));
                            }
                        })
                    }
                    None => {
                        crate::animate::stop(&self.picture);
                        texture
                    }
                };
                self.picture.set_paintable(Some(&texture));
                self.picture.set_visible(true);
                self.initial.set_visible(false);
            }
            None => {
                crate::animate::stop(&self.picture);
                self.picture.clear();
                self.picture.set_visible(false);
                self.initial.set_label(&avatar.initial());
                self.initial.set_visible(true);
            }
        }
    }

    /// Drops the presence dot's tooltip, for an avatar inside a control
    /// whose own tooltip (and so its description) says more.
    pub fn quiet_presence(&self) {
        if let Some(dot) = &self.dot {
            dot.set_tooltip_text(None);
        }
    }

    /// `online`, `idle`, `dnd` (under a `moon_badge`), or anything else for offline.
    pub fn set_presence(&self, status: &str) {
        if let Some(dot) = &self.dot {
            dot.set_css_classes(&[
                "presence",
                match status {
                    "online" => "online",
                    "idle" => "idle",
                    "dnd" => "dnd",
                    _ => "offline",
                },
            ]);
            dot.set_tooltip_text(Some(match status {
                "online" => "Online",
                "idle" => "Idle",
                "dnd" => "Do Not Disturb",
                _ => "Offline",
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn textures_draw_the_same_pixels_whatever_they_are_stored_as() {
        // Downloads come out premultiplied BGRA, cairo's own format.
        let drawn = |texture: gdk::Texture| {
            let mut pixels = [0; 8];
            texture.download(&mut pixels, 8);
            pixels
        };
        let expected = [25, 50, 100, 128, 0, 0, 255, 255];
        // Decoded pictures: straight RGBA.
        let straight = vec![200, 100, 50, 128, 255, 0, 0, 255];
        assert_eq!(drawn(texture_from(2, 1, straight, false, false)), expected);
        // Rendered SVGs: premultiplied RGBA.
        let premultiplied = vec![100, 50, 25, 128, 255, 0, 0, 255];
        assert_eq!(
            drawn(texture_from(2, 1, premultiplied, false, true)),
            expected
        );
        // Emoji cells: premultiplied BGRA.
        let cell = vec![25, 50, 100, 128, 0, 0, 255, 255];
        assert_eq!(drawn(texture_from(2, 1, cell, true, true)), expected);
    }

    fn frames(edge: usize, count: usize) -> caper_client::pictures::Frames {
        let frame = || Rgba {
            size: [edge, edge],
            pixels: vec![255; edge * edge * 4],
        };
        (0..count)
            .map(|_| (frame(), Duration::from_millis(100)))
            .collect()
    }

    #[test]
    fn pictures_are_kept_at_the_size_the_largest_avatar_draws() {
        let mut pictures = Pictures::default();
        assert_eq!(pictures.wanted("a"), 48, "nothing has asked yet");
        pictures.shown.insert("a".into(), 34);
        assert_eq!(pictures.wanted("a"), 48);
        // A 34px row avatar on a 2x display, then a 96px editor on one.
        pictures.shown.insert("a".into(), 68);
        assert_eq!(pictures.wanted("a"), 96);
        pictures.shown.insert("a".into(), 192);
        assert_eq!(pictures.wanted("a"), caper_client::pictures::DISPLAY_EDGE);
        assert!(pictures.outgrown("a"), "not loaded yet");

        let fitted = fit(frames(128, 3), 48);
        assert_eq!(fitted.len(), 3);
        for (frame, delay) in &fitted {
            assert_eq!(frame.size, [48, 48]);
            assert_eq!(frame.pixels.len(), 48 * 48 * 4);
            assert_eq!(*delay, Duration::from_millis(100));
        }
        let small = fit(frames(40, 2), 48);
        assert!(
            small.iter().all(|(frame, _)| frame.size == [40, 40]),
            "never enlarged"
        );
    }
}
