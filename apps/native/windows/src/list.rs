//! Message rows of the virtual list: one DirectWrite layout per message at
//! the current body width, positions measured on demand from the newest row
//! upward (a row is laid out only once it nears the viewport), and drawing
//! of one row.
use crate::emoji;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::model::{Conversation, SpanKind};
use crate::theme::{RADIUS, RADIUS_CARD, RADIUS_ITEM, RADIUS_PILL, RADIUS_SMALL};
use caper_client::rope::{Anchors, Dangle, Point};
use std::collections::HashMap;
use std::ops::Range;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;

pub const AVATAR: f32 = 34.0;
pub const PAD_X: f32 = 18.0;
pub const GAP: f32 = 10.0;
pub const BODY_X: f32 = PAD_X + AVATAR + GAP;
const NAME_H: f32 = 20.0;
const REACTION_H: f32 = 24.0;
const INLINE_EMOJI_SCALE: f32 = 1.2;
/// The Add reaction button after the chips.
const ADD: f32 = 28.0;

/// A thread root's "N replies", optional "Unread" badge, and "View thread".
pub struct ThreadSummary {
    pub count: IDWriteTextLayout,
    pub count_w: f32,
    pub view: IDWriteTextLayout,
    pub unread: Option<(IDWriteTextLayout, f32)>,
}

pub struct Row {
    pub height: f32,
    /// Body width the text layout is currently wrapped at.
    pub width: f32,
    pub text: IDWriteTextLayout,
    /// What selection copies and screen readers read.
    pub plain: String,
    pub plain16: Vec<u16>,
    pub mentions: Vec<(u32, u32, Option<u32>)>,
    /// A forwarded original's mentions: a quiet wash that opens nothing.
    pub quiet_mentions: Vec<(u32, u32, Option<u32>)>,
    /// Links: UTF-16 start, length and address. Those inside a hidden
    /// spoiler are left out, as are its mentions, until it is revealed.
    pub links: Vec<(u32, u32, String)>,
    /// Spoilers (neighbouring spoiler runs joined): UTF-16 start, length
    /// and whether it is still hidden (`spoiler_key` not in `revealed`).
    pub spoilers: Vec<(u32, u32, bool)>,
    /// Quote blocks (consecutive quoted lines joined): UTF-16 start and
    /// length, indented by `gfx::indent_quotes`.
    pub quotes: Vec<(u32, u32)>,
    /// Inline code pills (`code`): UTF-16 start and length.
    pub codes: Vec<(u32, u32)>,
    /// Fenced code blocks (contiguous lines joined): UTF-16 start and length.
    pub code_blocks: Vec<(u32, u32)>,
    pub header: Option<Header>,
    pub text_y: f32,
    pub picture_y: f32,
    /// The message's attachments, below its text.
    pub files: crate::files::Files,
    pub files_y: f32,
    /// Its link preview cards, below the files.
    pub embeds: crate::embeds::Embeds,
    pub embeds_y: f32,
    pub forward: Option<Box<ForwardCard>>,
    pub forward_y: f32,
    /// Cards for the message links in its text (`model::LinkCard`), below
    /// the forward, each placed at its own `y`.
    pub link_cards: Vec<ForwardCard>,
    /// Each reaction chip's label, its width and whether it is yours.
    pub reactions: Vec<(IDWriteTextLayout, f32, bool)>,
    pub reactions_y: f32,
    /// "Add reaction" after the chips, on a live message.
    pub add: bool,
    /// A grouped row's "(edited)" marker, its width and its position
    /// from the text's origin.
    pub edited: Option<(IDWriteTextLayout, f32, f32, f32)>,
    /// The quoted message's panel above a reply.
    pub quote: Option<Quote>,
    /// Space above the header for the quote panel.
    pub header_y: f32,
    /// "Replied to a thread · View thread" above a thread broadcast's text.
    pub context: Option<IDWriteTextLayout>,
    pub context_y: f32,
    /// A thread root's "N replies", optional "Unread" badge, and "View thread".
    pub thread: Option<ThreadSummary>,
    pub thread_y: f32,
    /// "@feedback" confirmation notice ("Caper team has been notified 🫡").
    pub team_notice: Option<IDWriteTextLayout>,
    pub team_notice_y: f32,
    /// A failed reaction's error (and its width), then Retry and Dismiss.
    pub error: Option<(IDWriteTextLayout, f32, [(IDWriteTextLayout, f32); 2])>,
    pub error_y: f32,
    /// The date divider above the row (its label and width) and the space
    /// it takes; everything else in the row sits below it.
    pub date: Option<(IDWriteTextLayout, f32)>,
    /// The "New messages" divider below the date divider (its label and
    /// width), as in egui.
    pub unread: Option<(IDWriteTextLayout, f32)>,
    pub lead: f32,
    /// "Pinned by …" above the message's header.
    pub pin: Option<IDWriteTextLayout>,
    pub pin_y: f32,
    /// A join run's line (`model::Join::Line`).
    pub join: Option<JoinRow>,
}

/// A join run's line: each name's UTF-16 range in the text (in the run's
/// order), the time after the text (its width and position from the
/// text's origin), and the newcomer's picture in the avatar column: each
/// face's member (`Conversation::members`) and initials.
pub struct JoinRow {
    pub names: Vec<(u32, u32)>,
    pub time: IDWriteTextLayout,
    pub time_w: f32,
    pub time_x: f32,
    pub time_y: f32,
    pub faces: Vec<(usize, IDWriteTextLayout)>,
    /// The text's offset from `BODY_X`: the user-plus and the 8 DIPs after it.
    pub lead: f32,
}

/// A join line's text size (web's 0.86rem) and the room above and below it.
const JOIN_SIZE: f32 = 13.5;
const JOIN_PAD: f32 = 5.0;
const JOIN_ICON: f32 = 16.0;

impl Row {
    /// The text screen readers read in the row's name: `plain`, with each
    /// hidden spoiler as "Spoiler" (its own button reveals it).
    pub fn spoken(&self) -> String {
        let mut out = Vec::with_capacity(self.plain16.len());
        let mut at = 0;
        for &(s, l, hidden) in &self.spoilers {
            if hidden {
                out.extend_from_slice(&self.plain16[at..s as usize]);
                out.extend("Spoiler".encode_utf16());
                at = (s + l) as usize;
            }
        }
        out.extend_from_slice(&self.plain16[at..]);
        String::from_utf16_lossy(&out)
    }

    /// Where the text starts, from the row's left: `BODY_X`, or after a
    /// join line's user-plus.
    pub fn text_x(&self) -> f32 {
        BODY_X + self.join.as_ref().map_or(0.0, |j| j.lead)
    }
}

/// A failed reaction's retry button, worded as web's.
pub const RETRY_REACTION: &str = "Retry reaction";

/// What a click on a row's controls does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Toggle your reaction on this chip.
    Chip(usize),
    /// Open the reaction picker (after the chips).
    Add,
    Retry,
    Dismiss,
}

/// What `Rows::hover_at` found: a clickable part of a row's content that
/// lights under the pointer, as web.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hover {
    /// The `k`th of `Row::links`.
    Link(usize),
    /// A mention pill's range in the row's plain text (UTF-16), as `Who`.
    Mention(usize, usize),
    /// The `k`th of `Row::spoilers`, still hidden.
    Spoiler(usize),
    /// The `k`th fenced code block's Copy pill.
    Copy(usize),
    /// The "(edited)" marker, after the text or in the header's time.
    Edited,
    /// Attachment `k`: a file card, or a spoiler's cover.
    File(usize),
    /// Attachment `k`'s Hide spoiler.
    Hide(usize),
    /// Voice message `k`'s play button.
    Play(usize),
    /// Link preview part `k` of `embeds::targets`.
    Embed(usize),
    /// The forward's View conversation, or a link card's Jump to message.
    Forward(ForwardPart),
}

/// What `Rows::who_at` found: a person to open a profile card for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    Author,
    Quote,
    /// A mention pill's range in the row's plain text (UTF-16).
    Mention(usize, usize),
    /// The `k`th person named on a join line.
    Join(usize),
}

/// The egui client's reply panel: the quoted author's avatar and name,
pub enum QuoteShelfKind {
    Visual(caper_client::model::Attachment),
    Gif(caper_client::klipy::Gif),
    Chip {
        spoiler: bool,
        voice: bool,
        label: IDWriteTextLayout,
    },
    Embed {
        thumb_url: Option<String>,
        site: IDWriteTextLayout,
        title: IDWriteTextLayout,
    },
}

pub struct QuoteShelfItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: QuoteShelfKind,
}

/// "View original", and at most three lines of the quoted text, plus all
/// attachments, GIFs and link embeds laid out below.
pub struct Quote {
    pub initials: IDWriteTextLayout,
    pub color: u32,
    pub avatar: crate::avatars::Avatar,
    pub name: IDWriteTextLayout,
    pub view: IDWriteTextLayout,
    pub view_w: f32,
    pub text: IDWriteTextLayout,
    /// Its resolved mentions (UTF-16), highlighted quietly.
    pub mentions: Vec<(u32, u32)>,
    pub shelf_y: f32,
    pub shelf: Vec<QuoteShelfItem>,
    pub height: f32,
}

/// The panel's offset from the row's top, matching the space under its message.
const QUOTE_TOP: f32 = 9.0;
const QUOTE_PAD_X: f32 = 10.0;
const QUOTE_PAD_Y: f32 = 6.0;
const QUOTE_HEADING: f32 = 18.0;
const QUOTE_AVATAR: f32 = 16.0;
const QUOTE_LINES: usize = 3;
const THREAD_H: f32 = 22.0;
const ERROR_H: f32 = 24.0;
const DATE_H: f32 = 30.0;
const NEW_H: f32 = 20.0;
const PIN_H: f32 = 20.0;

pub struct Header {
    pub name: IDWriteTextLayout,
    pub time: IDWriteTextLayout,
    pub name_w: f32,
    pub initials: IDWriteTextLayout,
    /// The ADMIN badge's label and pill width, after the name.
    pub admin: Option<(IDWriteTextLayout, f32)>,
}

/// Room between the name and the ADMIN badge, and the badge and the time.
const BADGE_GAP: f32 = 6.0;
const BADGE_H: f32 = 15.0;

impl Header {
    /// The badge's width with its gap, or nothing without one.
    fn badge_w(&self) -> f32 {
        self.admin.as_ref().map_or(0.0, |(_, w)| w + BADGE_GAP)
    }

    /// Where the time starts, after the name and any badge.
    fn time_x(&self) -> f32 {
        BODY_X + self.name_w + 8.0 + self.badge_w()
    }
}

/// A forward reuses ordinary text/media layouts, but never exposes actions
/// that would mutate its original through the destination channel.
pub struct ForwardCard {
    label: IDWriteTextLayout,
    original: Option<(Conversation, Box<Row>)>,
    summary: IDWriteTextLayout,
    summary_text: String,
    view: IDWriteTextLayout,
    /// "View conversation", or "Jump to message" on a message link's card.
    view_text: &'static str,
    height: f32,
    /// A link card's top, from the row's content top.
    y: f32,
}

const FORWARD_PAD: f32 = 12.0;
const FORWARD_HEAD: f32 = 20.0;
const FORWARD_X: f32 = BODY_X + FORWARD_PAD - PAD_X;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwardPart {
    Body,
    Conversation,
    Spoiler(usize),
    Link(usize),
    File(usize),
    Hide(usize),
    Transcript(usize),
    /// Jump to message on the row's `k`th message link card.
    Jump(usize),
}

impl ForwardPart {
    pub fn identity(self) -> (usize, usize) {
        match self {
            Self::Body => (0, 0),
            Self::Spoiler(k) => (1, k),
            Self::Link(k) => (2, k),
            Self::File(k) => (3, k),
            Self::Hide(k) => (4, k),
            Self::Transcript(k) => (5, k),
            Self::Conversation => (6, 0),
            Self::Jump(k) => (7, k),
        }
    }
}

impl ForwardCard {
    fn new(g: &Gfx, m: &crate::model::Message, width: f32) -> Result<Option<Box<Self>>> {
        let Some(forward) = &m.forward else {
            return Ok(None);
        };
        Self::card(
            g,
            forward.message.as_ref(),
            &m.forward_revealed,
            false,
            &forward.label(),
            "View conversation",
            "Original conversation unavailable.",
            width,
        )
        .and_then(|mut card| {
            // The original's mentions read quietly, in its text's own weight,
            // and open nothing.
            if let Some((c, row)) = &mut card.original {
                let (_, spans, _) = c.plain(0);
                unsafe {
                    for &(s, l, _) in &row.mentions {
                        row.text.SetFontWeight(
                            DWRITE_FONT_WEIGHT_NORMAL,
                            text_range(s as usize, l as usize),
                        )?;
                    }
                    for &(s, l, k) in &spans {
                        if k == SpanKind::Bold {
                            row.text
                                .SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, text_range(s, l))?;
                        }
                    }
                }
                row.quiet_mentions = std::mem::take(&mut row.mentions);
            }
            Ok(Some(Box::new(card)))
        })
    }

    /// A message link's card: the original with its previews and Jump to
    /// message, or "Message you can't view".
    fn link(g: &Gfx, card: &crate::model::LinkCard, width: f32) -> Result<Self> {
        let source = match card {
            crate::model::LinkCard::Original(source) => Some(&**source),
            crate::model::LinkCard::Locked => None,
        };
        Self::card(
            g,
            source,
            &Default::default(),
            true,
            "Linked message",
            "Jump to message",
            "\u{1f512} Message you can\u{2019}t view",
            width,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn card(
        g: &Gfx,
        source: Option<&caper_client::model::Message>,
        revealed: &std::collections::HashSet<String>,
        embeds: bool,
        label: &str,
        view: &'static str,
        unavailable: &str,
        width: f32,
    ) -> Result<Self> {
        let inner = (width - 2.0 * FORWARD_PAD).max(1.0);
        let original = source
            .map(|source| -> Result<_> {
                let author = crate::live::person(
                    &source.author.id,
                    &source.author.name,
                    crate::avatars::Avatar::new(
                        source.author.avatar_id,
                        &source.author.avatar_asset,
                        &source.author.avatar_url,
                    ),
                );
                let mut shown = crate::live::message(source, 0, false, None);
                shown.time = if source.edited_at.is_some() && !source.is_deleted() {
                    "(edited)".into()
                } else {
                    String::new()
                };
                shown.reply = None;
                shown.pinned_by = None;
                shown.thread_replies = None;
                shown.thread_context = false;
                shown.forward = None;
                shown.links.clear();
                shown.reactions.clear();
                if !embeds {
                    shown.embeds.clear();
                }
                shown.revealed.clone_from(revealed);
                let c = Conversation::live(Vec::new(), 0, Vec::new(), 0, vec![author], vec![shown]);
                let row = build(g, &c, 0, (inner - BODY_X + PAD_X).max(1.0))?;
                if let Some(h) = &row.header {
                    unsafe {
                        h.name.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                        h.name.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &g.dwrite.CreateEllipsisTrimmingSign(&g.formats.name)?,
                        )?;
                    }
                }
                Ok((c, Box::new(row)))
            })
            .transpose()?;
        let summary = match source {
            None => unavailable.into(),
            Some(source) if source.is_deleted() => String::new(),
            Some(source) => source
                .reactions
                .iter()
                .filter(|r| !r.author_ids.is_empty())
                .map(|r| {
                    let custom = caper_client::custom_emoji::of(r);
                    format!(
                        "{} {}",
                        emoji::reaction_text(&r.emoji, custom.as_ref()),
                        r.author_ids.len()
                    )
                })
                .collect::<Vec<_>>()
                .join("  "),
        };
        let customs: Vec<_> = source
            .iter()
            .flat_map(|source| &source.reactions)
            .filter(|r| !r.author_ids.is_empty())
            .filter_map(caper_client::custom_emoji::of)
            .filter(crate::avatars::emoji_ready)
            .collect();
        let summary_layout = g.layout(&gfx::wide(&summary), &g.formats.quote_meta, inner)?;
        emoji::apply_reactions(&summary_layout, &summary, &customs, 12.0, 1.0, 1.0)?;
        Ok(Self {
            label: g.layout(&gfx::wide(label), &g.formats.quote_meta, inner)?,
            original,
            summary: summary_layout,
            summary_text: summary,
            view: g.layout(&gfx::wide(view), &g.formats.button, inner)?,
            view_text: view,
            height: 0.0,
            y: 0.0,
        })
    }

    fn place(&mut self, width: f32) {
        let inner = (width - 2.0 * FORWARD_PAD).max(1.0);
        unsafe {
            let _ = self.summary.SetMaxWidth(inner);
        }
        let mut h = FORWARD_HEAD;
        if let Some((c, row)) = &mut self.original {
            row.width = (inner - BODY_X + PAD_X).max(1.0);
            unsafe {
                let _ = row.text.SetMaxWidth(row.width);
                if let Some(header) = &mut row.header {
                    let width = (row.width - 65.0 - header.badge_w()).max(1.0);
                    let _ = header.name.SetMaxWidth(width);
                    header.name_w = gfx::metrics(&header.name)
                        .widthIncludingTrailingWhitespace
                        .min(width);
                }
            }
            if !row.quotes.is_empty() {
                let _ = gfx::indent_quotes(&row.text, &row.plain16, &row.quotes);
            }
            place(row, &c.messages[0]);
            h += row.height;
        }
        self.height = 2.0 * FORWARD_PAD
            + h
            + gfx::metrics(&self.summary).height
            + if self.original.is_some() { 36.0 } else { 0.0 };
    }
}

impl Row {
    /// Card controls in row coordinates. Wrapped links/spoilers retain their
    /// individual line rectangles for hit testing, rather than a bounding box.
    pub fn forward_parts(&self, grouped: bool) -> Vec<(ForwardPart, Common::D2D_RECT_F, String)> {
        let mut out = self.forward_card_parts(grouped);
        // Each link card's Jump to message (its original stays read-only
        // here; the jump opens it where it lives).
        for (k, card) in self.link_cards.iter().enumerate() {
            let top = content_top(grouped) + card.y;
            let Some((c, _)) = &card.original else {
                out.push((
                    ForwardPart::Jump(k),
                    rect(BODY_X, top, BODY_X + self.width, top + card.height),
                    "Message you can\u{2019}t view".into(),
                ));
                continue;
            };
            out.push((
                ForwardPart::Jump(k),
                rect(
                    BODY_X + FORWARD_PAD,
                    top + card.height - FORWARD_PAD - 32.0,
                    BODY_X + self.width - FORWARD_PAD,
                    top + card.height - FORWARD_PAD,
                ),
                format!("Jump to message from {}", c.members[0].name),
            ));
        }
        out
    }

    fn forward_card_parts(&self, grouped: bool) -> Vec<(ForwardPart, Common::D2D_RECT_F, String)> {
        let Some(card) = &self.forward else {
            return Vec::new();
        };
        let top = content_top(grouped) + self.forward_y;
        let mut out = Vec::new();
        let body = rect(BODY_X, top, BODY_X + self.width, top + card.height);
        let Some((c, row)) = &card.original else {
            return vec![(
                ForwardPart::Body,
                body,
                "Forwarded. Original conversation unavailable.".into(),
            )];
        };
        let m = &c.messages[0];
        out.push((
            ForwardPart::Conversation,
            rect(
                BODY_X + FORWARD_PAD,
                top + card.height - FORWARD_PAD - 32.0,
                BODY_X + self.width - FORWARD_PAD,
                top + card.height - FORWARD_PAD,
            ),
            card.view_text.into(),
        ));
        let (x, y) = (
            FORWARD_X + BODY_X,
            top + FORWARD_PAD + FORWARD_HEAD + content_top(false),
        );
        for (k, &(s, l, hidden)) in row.spoilers.iter().enumerate() {
            if hidden {
                for r in gfx::range_rects(&row.text, s, l) {
                    out.push((
                        ForwardPart::Spoiler(k),
                        rect(
                            x + r.left,
                            y + row.text_y + r.top,
                            x + r.left + r.width,
                            y + row.text_y + r.top + r.height,
                        ),
                        "Reveal forwarded spoiler".into(),
                    ));
                }
            }
        }
        for (k, (s, l, href)) in row.links.iter().enumerate() {
            for r in gfx::range_rects(&row.text, *s, *l) {
                out.push((
                    ForwardPart::Link(k),
                    rect(
                        x + r.left,
                        y + row.text_y + r.top,
                        x + r.left + r.width,
                        y + row.text_y + r.top + r.height,
                    ),
                    href.clone(),
                ));
            }
        }
        for f in &row.files.list {
            let a = &m.attachments[f.index];
            let r = rect(
                x + f.rect.left,
                y + row.files_y + f.rect.top,
                x + f.rect.right,
                y + row.files_y + f.rect.bottom,
            );
            let hidden = crate::files::hidden(a, &m.revealed);
            if a.spoiler && !hidden {
                out.push((
                    ForwardPart::Hide(f.index),
                    crate::files::hide_rect(r).0,
                    "Hide spoiler".into(),
                ));
            }
            if f.voice && f.transcript.as_ref().is_some_and(|t| t.long) {
                let expanded = m.revealed.contains(&crate::playback::expanded_key(&a.id));
                out.push((
                    ForwardPart::Transcript(f.index),
                    rect(r.left, r.bottom - 22.0, r.right, r.bottom),
                    if expanded {
                        "Hide transcript"
                    } else {
                        "View transcript"
                    }
                    .into(),
                ));
            }
            if hidden || crate::files::clickable(a) {
                out.push((
                    ForwardPart::File(f.index),
                    r,
                    crate::files::label(a, &m.revealed),
                ));
            }
        }
        out.push((
            ForwardPart::Body,
            body,
            // An image-only original has no text or time; skip empty parts
            // rather than reading out stray periods.
            [
                format!("Forwarded from {}", c.members[0].name),
                row.spoken(),
                m.time.clone(),
                card.summary_text.clone(),
            ]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(". "),
        ));
        out
    }
}

/// Row positions are DIPs relative to an anchor: the bottom of the newest
/// row present at startup is 0, older rows are negative, appended rows
/// positive.
pub struct Rows {
    pub width: f32,
    pub rows: Vec<Option<Row>>,
    pub top: Vec<f64>,
    /// Heights of measured rows, kept when a row far from the viewport
    /// drops its layouts (`trim`) so positions stay known.
    heights: Vec<f32>,
    /// Lowest index with a known position; [lo, len) is contiguous.
    pub lo: usize,
    pub anchor_bottom: f64,
    pictures: HashMap<usize, ID2D1Bitmap1>,
    pub arrivals: crate::motion::Arrivals,
    /// The row whose quote panel is under the pointer: drawn lifted.
    pub quote_hover: Option<usize>,
    /// The row whose Add reaction or reaction chip is under the pointer:
    /// drawn lit, as web.
    pub control_hover: Option<(usize, Action)>,
    /// The row whose thread link is under the pointer: drawn lit, as web.
    pub thread_hover: Option<usize>,
    /// The row whose author name is under the pointer: underlined, as web.
    pub name_hover: Option<usize>,
    /// The row whose link, file, button or pill is under the pointer, and
    /// which: drawn lit, as web.
    pub part_hover: Option<(usize, Hover)>,
    /// Each drawn reply's hanging string, by message id, and when it last
    /// stepped.
    dangles: HashMap<String, (Dangle, std::time::Instant)>,
}

thread_local! {
    /// Row indices whose drawn reply strings are still swinging: the frame loop
    /// queues those rows for redraw instead of spinning empty frames.
    static DANGLING: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Row indices whose reply strings moved in the frame just drawn (and clears them).
pub fn take_dangling() -> Vec<usize> {
    DANGLING.with_borrow_mut(std::mem::take)
}

impl Rows {
    pub fn new(n: usize) -> Self {
        Self {
            width: 0.0,
            rows: (0..n).map(|_| None).collect(),
            top: vec![0.0; n],
            heights: vec![0.0; n],
            lo: n,
            anchor_bottom: 0.0,
            pictures: HashMap::new(),
            arrivals: Default::default(),
            quote_hover: None,
            control_hover: None,
            thread_hover: None,
            name_hover: None,
            part_hover: None,
            dangles: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, i: usize) -> Option<&Row> {
        self.rows.get(i).and_then(Option::as_ref)
    }

    pub fn height(&self, i: usize) -> f32 {
        self.heights.get(i).copied().unwrap_or(0.0)
    }

    pub fn body_width(list_width: f32) -> f32 {
        (list_width - BODY_X - PAD_X).max(40.0)
    }

    /// Bottom of the newest row.
    pub fn bottom(&self) -> f64 {
        let n = self.rows.len();
        if self.lo < n {
            self.top[n - 1] + self.height(n - 1) as f64
        } else {
            self.anchor_bottom
        }
    }

    /// A new body width: positions restart from the bottom. Existing layouts
    /// are kept and only re-wrapped (SetMaxWidth keeps DirectWrite's shaping)
    /// when a row is next measured.
    pub fn set_width(&mut self, width: f32) {
        if (width - self.width).abs() < 0.01 {
            return;
        }
        self.anchor_bottom = self.bottom();
        self.width = width;
        self.lo = self.rows.len();
    }

    /// Moves unchanged built rows from `old` into `self` when the wrap width
    /// and reaction permissions match, so a single reply/reaction/edit in a
    /// thread does not destroy and rebuild every DirectWrite layout.
    pub fn reuse_from(
        &mut self,
        mut old: Self,
        old_c: &Conversation,
        old_ids: &HashMap<String, usize>,
        new_c: &Conversation,
    ) {
        if (old.width - self.width).abs() > 0.01
            || old_c.can_add_reactions != new_c.can_add_reactions
        {
            return;
        }
        for (j, new_m) in new_c.messages.iter().enumerate() {
            let Some(&old_i) = old_ids.get(&new_m.id) else {
                continue;
            };
            let Some(old_m) = old_c.messages.get(old_i) else {
                continue;
            };
            if old_m.author != new_m.author
                || new_m.join.is_some()
                || old_m != new_m
                || old_c.members.get(old_m.author) != new_c.members.get(new_m.author)
                || new_m
                    .spans
                    .iter()
                    .any(|s| matches!(s, crate::model::Span::Mention(_)))
            {
                continue;
            }
            if let Some(row) = old.rows.get_mut(old_i).and_then(Option::take) {
                self.heights[j] = old.heights[old_i];
                self.rows[j] = Some(row);
            }
        }
    }

    pub fn ensure(&mut self, g: &Gfx, c: &Conversation, i: usize) -> Result<()> {
        match &mut self.rows[i] {
            None => self.rows[i] = Some(build(g, c, i, self.width)?),
            Some(r) if (r.width - self.width).abs() > 0.01 => {
                unsafe { r.text.SetMaxWidth(self.width)? };
                if !r.quotes.is_empty() {
                    gfx::indent_quotes(&r.text, &r.plain16, &r.quotes)?;
                }
                r.width = self.width;
                place(r, &c.messages[i]);
            }
            _ => {}
        }
        self.heights[i] = self.rows[i].as_ref().map_or(0.0, |r| r.height);
        Ok(())
    }

    /// Drops the layouts of rows outside `keep`; their heights and positions
    /// stay, and `ensure` builds them again when they are next drawn.
    pub fn trim(&mut self, keep: Range<usize>) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            if !keep.contains(&i) {
                *row = None;
            }
        }
        self.pictures.retain(|i, _| keep.contains(i));
    }

    /// Measures rows upward until the content above `y` is known or the
    /// first message is reached.
    pub fn measure_up_to(&mut self, g: &Gfx, c: &Conversation, y: f64) -> Result<()> {
        let n = self.rows.len();
        if self.lo == n && n > 0 {
            self.ensure(g, c, n - 1)?;
            self.top[n - 1] = self.anchor_bottom - self.height(n - 1) as f64;
            self.lo = n - 1;
        }
        while self.lo > 0 && self.top[self.lo] > y {
            let i = self.lo - 1;
            self.ensure(g, c, i)?;
            self.top[i] = self.top[i + 1] - self.height(i) as f64;
            self.lo = i;
        }
        Ok(())
    }

    /// Message `i` changed: an already built row is rebuilt at once and
    /// the measured rows below it move by its change in height. Returns
    /// whether the change has to be redrawn beyond the row itself.
    pub fn replace(&mut self, g: &Gfx, c: &Conversation, i: usize) -> Result<bool> {
        self.pictures.remove(&i);
        // Unmeasured rows wait; a trimmed one still has a position, so it is
        // rebuilt and the rows below move with it.
        if self.rows[i].is_none() && i < self.lo {
            return Ok(false);
        }
        let old = self.heights[i];
        let row = build(g, c, i, self.width)?;
        let delta = (row.height - old) as f64;
        self.heights[i] = row.height;
        self.rows[i] = Some(row);
        if delta == 0.0 {
            return Ok(false);
        }
        if i >= self.lo {
            for top in &mut self.top[i + 1..] {
                *top += delta;
            }
        }
        Ok(true)
    }

    /// `k` older messages were put before the shown ones: they start
    /// unmeasured above them, and the old first row (whose grouping and date
    /// divider can change) is measured again. Positions below it stay.
    pub fn prepend(&mut self, k: usize) {
        let mut rows: Vec<Option<Row>> = (0..k).map(|_| None).collect();
        rows.append(&mut self.rows);
        self.rows = rows;
        let mut top = vec![0.0; k];
        top.append(&mut self.top);
        self.top = top;
        let mut heights = vec![0.0; k];
        heights.append(&mut self.heights);
        self.heights = heights;
        self.pictures = std::mem::take(&mut self.pictures)
            .into_iter()
            .map(|(i, b)| (i + k, b))
            .collect();
        let n = self.rows.len();
        self.lo += k;
        if self.lo == k && k + 1 < n {
            self.rows[k] = None;
            self.lo = k + 1;
        } else if self.lo == k {
            self.rows[k] = None;
            self.lo = n;
        }
    }

    /// A sent message's id replaces its pending row's client message ID:
    /// its entrance and reply string carry on.
    pub fn rename(&mut self, from: &str, to: &str) {
        self.arrivals.rename(from, to);
        if let Some(dangle) = self.dangles.remove(from) {
            self.dangles.insert(to.to_owned(), dangle);
        }
    }

    /// A message was appended to the conversation.
    pub fn append(&mut self, g: &Gfx, c: &Conversation) -> Result<()> {
        let bottom = self.bottom();
        let i = self.rows.len();
        self.rows.push(None);
        self.top.push(bottom);
        self.heights.push(0.0);
        if self.lo == i {
            self.anchor_bottom = bottom;
            self.lo = i + 1;
            return Ok(());
        }
        self.ensure(g, c, i)
    }

    /// Measured rows intersecting [y0, y1).
    pub fn range(&self, y0: f64, y1: f64) -> Range<usize> {
        let n = self.rows.len();
        if self.lo >= n {
            return n..n;
        }
        let (mut a, mut b) = (self.lo, n);
        while a < b {
            let m = (a + b) / 2;
            if self.top[m] + self.height(m) as f64 <= y0 {
                a = m + 1
            } else {
                b = m
            }
        }
        let mut end = a;
        while end < n && self.top[end] < y1 {
            end += 1;
        }
        a..end
    }

    pub fn row_at(&self, y: f64) -> Option<usize> {
        let r = self.range(y, y + 0.001);
        (r.start < r.end).then_some(r.start)
    }

    fn picture(&mut self, g: &Gfx, c: &Conversation, i: usize) -> Option<ID2D1Bitmap1> {
        let p = c.messages[i].picture.as_ref()?;
        if let Some(b) = self.pictures.get(&i) {
            return Some(b.clone());
        }
        let bmp = g
            .bitmap(
                p.width,
                p.height,
                &crate::model::demo_pixels(p.width, p.height, p.seed),
            )
            .ok()?;
        // Decoded pictures stay on the GPU; keep only those near the viewport.
        if self.pictures.len() > 96 {
            self.pictures.clear();
        }
        self.pictures.insert(i, bmp.clone());
        Some(bmp)
    }
}

fn text_range(start: usize, len: usize) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE {
        startPosition: start as u32,
        length: len as u32,
    }
}

/// The key in a message's `revealed` set of its text spoiler starting at
/// UTF-16 offset `start`.
pub fn spoiler_key(start: u32) -> String {
    format!("spoiler:{start}")
}

fn syntax_color(token: u8) -> u32 {
    use caper_client::formatting::code::TokenKind;
    let kind = match token {
        1 => TokenKind::Keyword,
        2 => TokenKind::String,
        3 => TokenKind::Comment,
        4 => TokenKind::Number,
        5 => TokenKind::Type,
        6 => TokenKind::Function,
        7 => TokenKind::Attribute,
        8 => TokenKind::Addition,
        9 => TokenKind::Deletion,
        _ => TokenKind::Plain,
    };
    caper_client::themes::syntax_color(kind, crate::theme::is_light())
        .and_then(caper_client::themes::parse_hex)
        .unwrap_or_else(crate::theme::text)
}

fn build(g: &Gfx, c: &Conversation, i: usize, width: f32) -> Result<Row> {
    let m = &c.messages[i];
    let (plain, spans, hrefs) = c.plain(i);
    let plain16 = gfx::wide(&plain);
    let text = g.layout(&plain16, &g.formats.message, width)?;
    let mut mentions = Vec::new();
    let mut spoiled = Vec::new();
    let mut quotes = Vec::new();
    let mut codes = Vec::new();
    let mut code_blocks = Vec::new();
    unsafe {
        for &(s, l, k) in &spans {
            let r = text_range(s, l);
            match k {
                SpanKind::Bold => text.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r)?,
                SpanKind::Italic => text.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r)?,
                SpanKind::Underline => text.SetUnderline(true, r)?,
                SpanKind::Strikethrough => text.SetStrikethrough(true, r)?,
                SpanKind::Code => {
                    text.SetFontCollection(&g.fonts, r)?;
                    text.SetFontFamilyName(w!("Paper Mono"), r)?;
                    text.SetFontSize(13.0, r)?;
                    gfx::join_range(&mut codes, s, l);
                }
                SpanKind::CodeBlock => {
                    text.SetFontCollection(&g.fonts, r)?;
                    text.SetFontFamilyName(w!("Paper Mono"), r)?;
                    text.SetFontSize(13.0, r)?;
                    gfx::join_range(&mut code_blocks, s, l);
                }
                SpanKind::CodeHeader => {
                    text.SetFontSize(11.0, r)?;
                    text.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, r)?;
                    text.SetDrawingEffect(&g.brushes.muted, r)?;
                }
                SpanKind::CodeToken(tok) => {
                    let brush = g.solid(syntax_color(tok))?;
                    text.SetDrawingEffect(&brush, r)?;
                }
                SpanKind::Spoiler => gfx::join_range(&mut spoiled, s, l),
                SpanKind::Quote => gfx::join_range(&mut quotes, s, l),
                SpanKind::Link => text.SetDrawingEffect(&g.brushes.link, r)?,
                SpanKind::Mention(color) => {
                    text.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r)?;
                    if let Some(rgb) = color {
                        let brush = g.solid(rgb)?;
                        text.SetDrawingEffect(&brush, r)?;
                    }
                    mentions.push((s as u32, l as u32, color));
                }
            }
        }
    }
    let spoilers: Vec<(u32, u32, bool)> = spoiled
        .into_iter()
        .map(|(s, l)| (s, l, !m.revealed.contains(&spoiler_key(s))))
        .collect();
    // A hidden spoiler's text, links and mentions can't be seen or used.
    let hidden = |p: u32, n: u32| {
        spoilers
            .iter()
            .any(|&(s, l, hidden)| hidden && p < s + l && s < p + n)
    };
    mentions.retain(|&(s, l, _)| !hidden(s, l));
    let links = hrefs
        .into_iter()
        .map(|(s, l, href)| (s as u32, l as u32, href))
        .filter(|&(s, l, _)| !hidden(s, l))
        .collect();
    for &(s, l, hidden) in &spoilers {
        if hidden {
            unsafe {
                text.SetDrawingEffect(&g.brushes.hidden, text_range(s as usize, l as usize))?
            };
        }
    }
    // A sending message reads muted, as web's.
    if m.deleted || m.pending {
        unsafe { text.SetDrawingEffect(&g.brushes.muted, text_range(0, plain16.len()))? };
    }
    // A join line is quiet: smaller muted text, the newcomer's name (the bold
    // run) in the text colour, then the time.
    let join = match &m.join {
        Some(j) => {
            let names: Vec<(u32, u32)> = spans
                .iter()
                .filter(|(_, _, k)| matches!(k, SpanKind::Bold))
                .map(|&(s, l, _)| (s as u32, l as u32))
                .collect();
            unsafe {
                let all = text_range(0, plain16.len());
                text.SetFontSize(JOIN_SIZE, all)?;
                text.SetDrawingEffect(&g.brushes.muted, all)?;
                for &(s, l) in &names {
                    text.SetDrawingEffect(&g.brushes.text, text_range(s as usize, l as usize))?;
                }
            }
            let time = g.layout(&gfx::wide(&m.time), &g.formats.time, 10_000.0)?;
            let initials = c.members.get(j.member).map_or("", |p| p.initials.as_str());
            let l = g.layout(&gfx::wide(initials), &g.formats.initials, AVATAR)?;
            emoji::apply(&l, initials, 13.0, 1.0)?;
            unsafe { l.SetMaxHeight(AVATAR)? };
            Some(JoinRow {
                names,
                time_w: gfx::metrics(&time).widthIncludingTrailingWhitespace,
                time,
                time_x: 0.0,
                time_y: 0.0,
                faces: vec![(j.member, l)],
                lead: JOIN_ICON + 8.0,
            })
        }
        None => None,
    };
    // A call record: a muted sentence with the caller's name in the name
    // colour, then its time in the header's small time size.
    if let Some(call) = &m.call {
        let before = call.before.encode_utf16().count();
        let name = call.name.encode_utf16().count();
        let sentence = before + name + call.after.encode_utf16().count();
        unsafe {
            text.SetDrawingEffect(&g.brushes.muted, text_range(0, plain16.len()))?;
            text.SetDrawingEffect(&g.brushes.text, text_range(before, name))?;
            text.SetFontSize(
                10.0,
                text_range(sentence, plain16.len().saturating_sub(sentence)),
            )?;
        }
    }
    emoji::apply(&text, &plain, 15.0, INLINE_EMOJI_SCALE)?;
    if !quotes.is_empty() {
        gfx::indent_quotes(&text, &plain16, &quotes)?;
    }
    let edited = if m.edited_inline {
        let l = g.layout(&gfx::wide("(edited)"), &g.formats.edited, 10_000.0)?;
        let w = gfx::metrics(&l).widthIncludingTrailingWhitespace;
        Some((l, w, 0.0, 0.0))
    } else {
        None
    };
    let header = if m.grouped || m.call.is_some() {
        None
    } else {
        let author = &c.members[m.author];
        let name = g.layout(&gfx::wide(&author.name), &g.formats.name, 10_000.0)?;
        emoji::apply(&name, &author.name, 15.0, 1.0)?;
        // A long name trims to an ellipsis so the time stays beside it
        // (`place` sets the room it has).
        unsafe {
            name.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            name.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &g.dwrite.CreateEllipsisTrimmingSign(&g.formats.name)?,
            )?;
        }
        let time = g.layout(&gfx::wide(&m.time), &g.formats.time, 10_000.0)?;
        let initials = g.layout(&gfx::wide(&author.initials), &g.formats.initials, AVATAR)?;
        emoji::apply(&initials, &author.initials, 13.0, 1.0)?;
        unsafe { initials.SetMaxHeight(AVATAR)? };
        // Web's pill: 9px bold gold caps, letter-spaced, 5px side padding.
        let admin = if m.admin {
            let l = g.layout(&gfx::wide("ADMIN"), &g.formats.admin_badge, 10_000.0)?;
            let spaced: IDWriteTextLayout1 = l.cast()?;
            unsafe { spaced.SetCharacterSpacing(0.0, 0.36, 0.0, text_range(0, 5))? };
            let w = gfx::metrics(&l).widthIncludingTrailingWhitespace + 9.25;
            Some((l, w))
        } else {
            None
        };
        Some(Header {
            name_w: gfx::metrics(&name).widthIncludingTrailingWhitespace,
            name,
            time,
            initials,
            admin,
        })
    };
    let mut reactions = Vec::new();
    for r in &m.reactions {
        let label = format!(
            "{} {}",
            emoji::reaction_text(&r.emoji, r.custom.as_ref()),
            r.count
        );
        let l = g.layout(&gfx::wide(&label), &g.formats.reaction, 10_000.0)?;
        // A custom emoji draws at web's `CHIP_SIZE` to a standard one's 18.
        let custom = caper_client::custom_emoji::CHIP_SIZE as f32 / 18.0;
        emoji::apply_reactions(&l, &label, r.custom.as_slice(), 12.0, 1.35, custom)?;
        reactions.push((
            l.clone(),
            gfx::metrics(&l).widthIncludingTrailingWhitespace,
            r.mine,
        ));
    }
    let quote = match &m.reply {
        Some(r) => {
            let (body, format) = if r.deleted {
                ("Original message was deleted.", &g.formats.quote_deleted)
            } else if r.author.name == "Blocked message" && r.text.is_empty() {
                ("Blocked message", &g.formats.quote_deleted)
            } else {
                (r.text.as_str(), &g.formats.quote)
            };
            let text = g.layout(&gfx::wide(body), format, width)?;
            emoji::apply(&text, body, 12.0, 1.0)?;
            let name = g.layout(&gfx::wide(&r.author.name), &g.formats.quote_name, 10_000.0)?;
            emoji::apply(&name, &r.author.name, 12.0, 1.0)?;
            let initials = g.layout(
                &gfx::wide(&r.author.initials),
                &g.formats.quote_initials,
                QUOTE_AVATAR,
            )?;
            emoji::apply(&initials, &r.author.initials, 7.0, 1.0)?;
            unsafe { initials.SetMaxHeight(QUOTE_AVATAR)? };
            // A deleted original cannot be opened.
            let view = g.layout(
                &gfx::wide(if r.deleted { "" } else { "View original" }),
                &g.formats.quote_meta,
                10_000.0,
            )?;
            let mut shelf = Vec::new();
            if !r.deleted {
                for a in &r.attachments {
                    if matches!(
                        a.kind,
                        caper_client::model::AttachmentKind::Image
                            | caper_client::model::AttachmentKind::Video
                    ) {
                        shelf.push(QuoteShelfItem {
                            x: 0.0,
                            y: 0.0,
                            w: 44.0,
                            h: 44.0,
                            kind: QuoteShelfKind::Visual(a.clone()),
                        });
                    }
                }
                if let Some(gif) = &r.gif {
                    shelf.push(QuoteShelfItem {
                        x: 0.0,
                        y: 0.0,
                        w: 44.0,
                        h: 44.0,
                        kind: QuoteShelfKind::Gif(gif.clone()),
                    });
                }
                for a in &r.attachments {
                    if !matches!(
                        a.kind,
                        caper_client::model::AttachmentKind::Image
                            | caper_client::model::AttachmentKind::Video
                    ) {
                        let voice = crate::playback::is_voice(a);
                        let label_text = if a.spoiler {
                            if voice {
                                "Spoiler voice message".to_owned()
                            } else {
                                "Spoiler attachment".to_owned()
                            }
                        } else if voice {
                            if let Some(ms) = a.duration_ms {
                                let s = (ms + 500) / 1000;
                                format!("Voice message · {}:{:02}", s / 60, s % 60)
                            } else {
                                "Voice message".to_owned()
                            }
                        } else if a.size > 0 {
                            format!(
                                "{} · {}",
                                a.name,
                                caper_client::uploads::format_bytes(a.size)
                            )
                        } else {
                            a.name.clone()
                        };
                        let label = g.layout(&gfx::wide(&label_text), &g.formats.quote, 220.0)?;
                        let w = (gfx::metrics(&label).widthIncludingTrailingWhitespace + 26.0)
                            .min(240.0);
                        shelf.push(QuoteShelfItem {
                            x: 0.0,
                            y: 0.0,
                            w,
                            h: 24.0,
                            kind: QuoteShelfKind::Chip {
                                spoiler: a.spoiler,
                                voice,
                                label,
                            },
                        });
                    }
                }
                for embed in &r.embeds {
                    let thumb_url = crate::preview::image(embed).map(str::to_owned);
                    let site_text = if embed.site.name == embed.site.domain {
                        embed.site.name.clone()
                    } else {
                        format!("{} · {}", embed.site.name, embed.site.domain)
                    };
                    let site = g.layout(&gfx::wide(&site_text), &g.formats.quote_meta, 300.0)?;
                    let title = g.layout(
                        &gfx::wide(caper_client::embeds::heading(embed)),
                        &g.formats.quote_name,
                        300.0,
                    )?;
                    shelf.push(QuoteShelfItem {
                        x: 0.0,
                        y: 0.0,
                        w: 320.0,
                        h: 40.0,
                        kind: QuoteShelfKind::Embed {
                            thumb_url,
                            site,
                            title,
                        },
                    });
                }
            }
            Some(Quote {
                initials,
                color: r.author.color,
                avatar: r.author.avatar.clone(),
                name,
                view_w: gfx::metrics(&view).widthIncludingTrailingWhitespace,
                view,
                text,
                mentions: if r.deleted {
                    Vec::new()
                } else {
                    gfx::mention_ranges(body, &r.mentions)
                },
                shelf_y: 0.0,
                shelf,
                height: 0.0,
            })
        }
        None => None,
    };
    let context = if m.thread_context {
        Some(g.layout(
            &gfx::wide("Replied to a thread \u{b7} View thread"),
            &g.formats.quote_meta,
            10_000.0,
        )?)
    } else {
        None
    };
    let thread = match m.thread_replies {
        Some(n) => {
            let count = g.layout(
                &gfx::wide(&format!("{n} {}", if n == 1 { "reply" } else { "replies" })),
                &g.formats.thread_count,
                10_000.0,
            )?;
            let view = g.layout(&gfx::wide("View thread"), &g.formats.thread_view, 10_000.0)?;
            let unread = if m.thread_unread {
                let l = g.layout(&gfx::wide("Unread"), &g.formats.thread_count, 10_000.0)?;
                let uw = gfx::metrics(&l).widthIncludingTrailingWhitespace;
                Some((l, uw))
            } else {
                None
            };
            Some(ThreadSummary {
                count_w: gfx::metrics(&count).widthIncludingTrailingWhitespace,
                count,
                view,
                unread,
            })
        }
        None => None,
    };
    let team_notice = if m.team_notice {
        let l = g.layout(
            &gfx::wide(caper_client::mentions::FEEDBACK_NOTICE),
            &g.formats.quote_meta,
            width,
        )?;
        emoji::apply(&l, caper_client::mentions::FEEDBACK_NOTICE, 12.0, 1.0)?;
        Some(l)
    } else {
        None
    };
    let error = match &m.reaction_error {
        Some(e) => {
            let l = g.layout(&gfx::wide(e), &g.formats.error, 10_000.0)?;
            let button = |s: &str| -> Result<(IDWriteTextLayout, f32)> {
                let l = g.layout(&gfx::wide(s), &g.formats.reaction, 10_000.0)?;
                let w = gfx::metrics(&l).widthIncludingTrailingWhitespace;
                Ok((l, w))
            };
            Some((
                l.clone(),
                gfx::metrics(&l).widthIncludingTrailingWhitespace,
                [button(RETRY_REACTION)?, button("Dismiss")?],
            ))
        }
        None => None,
    };
    let mut row = Row {
        height: 0.0,
        width,
        text,
        plain,
        plain16,
        mentions,
        quiet_mentions: Vec::new(),
        links,
        spoilers,
        quotes,
        codes,
        code_blocks,
        header,
        text_y: 0.0,
        picture_y: 0.0,
        files: crate::files::build(g, &m.attachments)?,
        files_y: 0.0,
        embeds: crate::embeds::build(g, &m.embeds)?,
        embeds_y: 0.0,
        forward: ForwardCard::new(g, m, width)?,
        forward_y: 0.0,
        link_cards: m
            .links
            .iter()
            .map(|card| ForwardCard::link(g, card, width))
            .collect::<Result<_>>()?,
        add: c.is_live() && c.can_add_reactions && !m.deleted && !reactions.is_empty(),
        reactions,
        reactions_y: 0.0,
        edited,
        quote,
        header_y: 0.0,
        context,
        context_y: 0.0,
        thread,
        thread_y: 0.0,
        team_notice,
        team_notice_y: 0.0,
        error,
        error_y: 0.0,
        date: match &m.date {
            Some(label) => {
                let l = g.layout(&gfx::wide(label), &g.formats.quote_meta, 10_000.0)?;
                let w = gfx::metrics(&l).widthIncludingTrailingWhitespace;
                Some((l, w))
            }
            None => None,
        },
        unread: if m.unread {
            let l = g.layout(&gfx::wide(NEW), &g.formats.quote_meta, 10_000.0)?;
            let w = gfx::metrics(&l).widthIncludingTrailingWhitespace;
            Some((l, w))
        } else {
            None
        },
        lead: 0.0,
        pin: match &m.pinned_by {
            Some(who) => Some(g.layout(
                &gfx::wide(&format!("Pinned by {who}")),
                &g.formats.quote_meta,
                10_000.0,
            )?),
            None => None,
        },
        pin_y: 0.0,
        join,
    };
    place(&mut row, m);
    Ok(row)
}

/// Vertical layout of a row from its wrapped text height.
fn place(row: &mut Row, m: &crate::model::Message) {
    if let Some(h) = &mut row.header {
        let time_w = gfx::metrics(&h.time).widthIncludingTrailingWhitespace;
        let room = (row.width - time_w - 8.0 - h.badge_w()).max(24.0);
        unsafe {
            let _ = h.name.SetMaxWidth(room);
        }
        h.name_w = gfx::metrics(&h.name)
            .widthIncludingTrailingWhitespace
            .min(room);
    }
    // A join line's text wraps after its user-plus.
    if let Some(j) = &row.join {
        unsafe {
            let _ = row.text.SetMaxWidth((row.width - j.lead).max(1.0));
        }
    }
    // A message that is only files starts them right under the author, as on
    // web, rather than under an empty line (an edit marker still needs it).
    let mut text_h = if row.plain16.is_empty() && row.edited.is_none() {
        0.0
    } else {
        gfx::metrics(&row.text).height
    };
    if let Some((_, w, x, y)) = &mut row.edited {
        // After the text's last character, as egui places it; on its own
        // line when the last line is full.
        let (mut px, mut py) = (0.0, 0.0);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = row.text.HitTestTextPosition(
                row.plain16.len() as u32,
                false,
                &mut px,
                &mut py,
                &mut hit,
            );
        }
        let line = hit.height.max(15.0 * 1.35);
        (*x, *y) = (px + 4.0, hit.top + (line - 13.0) / 2.0);
        if *x + *w > row.width {
            (*x, *y) = (0.0, text_h + 2.0);
            text_h += 15.0;
        }
    }
    if let Some(j) = &mut row.join {
        // The time follows the line's last word, as the edited marker does,
        // on its own line when the last one is full.
        let (mut px, mut py) = (0.0, 0.0);
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = row.text.HitTestTextPosition(
                row.plain16.len() as u32,
                false,
                &mut px,
                &mut py,
                &mut hit,
            );
        }
        let line = hit.height.max(JOIN_SIZE * 1.35);
        let time_h = gfx::metrics(&j.time).height;
        (j.time_x, j.time_y) = (px + 8.0, hit.top + (line - time_h) / 2.0);
        if j.time_x + j.time_w > row.width - j.lead {
            (j.time_x, j.time_y) = (0.0, text_h + 2.0);
            text_h += time_h + 2.0;
        }
    }
    // A join line's first line of text drops to the picture's centre, so
    // the row fits it.
    let join_drop = row
        .join
        .as_ref()
        .map_or(0.0, |_| ((AVATAR - join_line_h(row)) / 2.0).max(0.0));
    // The quote panel sits 4 DIPs below the row's top and 8 above the
    // message's own header, as in the egui client; positions below are from
    // the content top (`content_top`), so the panel starts above it.
    let top = content_top(m.grouped);
    row.lead = if row.date.is_some() { DATE_H } else { 0.0 }
        + if row.unread.is_some() { NEW_H } else { 0.0 };
    let mut y = row.lead;
    if let Some(q) = &mut row.quote {
        let w = (row.width - 2.0 * QUOTE_PAD_X).max(20.0);
        let mut lines = [DWRITE_LINE_METRICS::default(); QUOTE_LINES + 1];
        let mut count = 0;
        let shown = unsafe {
            let _ = q.text.SetMaxWidth(w);
            let _ = q.text.SetMaxHeight(f32::MAX);
            let _ = q.text.GetLineMetrics(Some(&mut lines), &mut count);
            let shown: f32 = lines[..(count as usize).min(QUOTE_LINES)]
                .iter()
                .map(|l| l.height)
                .sum();
            // Longer quotes stop after three lines with an ellipsis.
            if count as usize > QUOTE_LINES {
                let _ = q.text.SetMaxHeight(shown);
            }
            shown
        };
        let mut qh = QUOTE_PAD_Y + QUOTE_HEADING + 1.0 + shown;
        q.shelf_y = qh + 6.0;
        if !q.shelf.is_empty() {
            let mut sx = 0.0f32;
            let mut sy = 0.0f32;
            let mut row_h = 0.0f32;
            let mut last_group = 0u8;
            for item in &mut q.shelf {
                let group = match item.kind {
                    QuoteShelfKind::Visual(_) | QuoteShelfKind::Gif(_) => 1,
                    QuoteShelfKind::Chip { .. } => 2,
                    QuoteShelfKind::Embed { .. } => 3,
                };
                if group == 3 {
                    item.w = w.min(360.0);
                } else {
                    item.w = item.w.min(w);
                }
                if last_group != 0
                    && (group != last_group || group == 3 || (sx > 0.0 && sx + item.w > w + 0.5))
                {
                    sy += row_h + 6.0;
                    sx = 0.0;
                    row_h = 0.0;
                }
                item.x = sx;
                item.y = sy;
                sx += item.w + 6.0;
                row_h = row_h.max(item.h);
                last_group = group;
            }
            qh = q.shelf_y + sy + row_h;
        }
        q.height = qh + QUOTE_PAD_Y;
        y = row.lead + QUOTE_TOP - top + q.height + 2.0;
    }
    if row.pin.is_some() {
        row.pin_y = y;
        y += PIN_H;
    }
    row.header_y = y;
    if row.header.is_some() {
        y += NAME_H + 2.0;
    }
    if let Some(l) = &row.context {
        row.context_y = y;
        y += gfx::metrics(l).height + 2.0;
    }
    if row.join.is_some() {
        y += JOIN_PAD + join_drop;
    }
    row.text_y = y;
    y += text_h + join_drop;
    row.picture_y = y + 6.0;
    if let Some(p) = &m.picture {
        y += 6.0 + p.height as f32;
    }
    row.files_y = y + 6.0;
    if !row.files.list.is_empty() {
        let width = row.width;
        y += 6.0 + crate::files::place(&mut row.files, &m.attachments, &m.revealed, width);
    }
    row.embeds_y = y + 6.0;
    if !row.embeds.cards.is_empty() {
        let width = row.width;
        y += 6.0 + crate::embeds::place(&mut row.embeds, &m.embeds, width);
    }
    row.forward_y = y + 6.0;
    if let Some(forward) = &mut row.forward {
        forward.place(row.width);
        y += 6.0 + forward.height;
    }
    let width = row.width;
    for card in &mut row.link_cards {
        card.place(width);
        card.y = y + 6.0;
        y += 6.0 + card.height;
    }
    row.team_notice_y = y + 4.0;
    if let Some(notice) = &row.team_notice {
        let _ = unsafe { notice.SetMaxWidth(row.width) };
        y += 4.0 + gfx::metrics(notice).height;
    }
    row.reactions_y = y + 6.0;
    let (_, reactions_h) = reaction_layout(row);
    if reactions_h > 0.0 {
        y += 6.0 + reactions_h;
    }
    row.thread_y = y + 4.0;
    if row.thread.is_some() {
        y += 4.0 + THREAD_H;
    }
    row.error_y = y + 4.0;
    if row.error.is_some() {
        y += 4.0 + ERROR_H;
    }
    let compact = m.grouped || m.call.is_some();
    let body = y.max(row.header_y + if compact { 18.0 } else { AVATAR });
    let bottom = if m.grouped { 3.0 } else { 4.0 };
    let pad = if row.join.is_some() { JOIN_PAD } else { 0.0 };
    let raw = top + body + bottom + pad;
    row.height = raw.ceil();
    // A follow-up's highlight is its text plus equal room above and below:
    // the rounding up splits evenly rather than all landing underneath.
    if m.grouped {
        let nudge = (row.height - raw) / 2.0;
        // Only set when shown, so not shifted otherwise (a re-wrap would
        // keep adding to them).
        if row.pin.is_some() {
            row.pin_y += nudge;
        }
        if row.context.is_some() {
            row.context_y += nudge;
        }
        for y in [
            &mut row.header_y,
            &mut row.text_y,
            &mut row.picture_y,
            &mut row.files_y,
            &mut row.embeds_y,
            &mut row.forward_y,
            &mut row.team_notice_y,
            &mut row.reactions_y,
            &mut row.thread_y,
            &mut row.error_y,
        ] {
            *y += nudge;
        }
        for card in &mut row.link_cards {
            card.y += nudge;
        }
    }
}

/// Wraps reaction chips and the optional Add reaction button to `row.width`,
/// returning rectangles relative to `(0, row.reactions_y)` and the total height.
fn reaction_layout(row: &Row) -> (Vec<(Action, Common::D2D_RECT_F)>, f32) {
    let mut out = Vec::new();
    if row.reactions.is_empty() {
        return (out, 0.0);
    }
    let max_x = BODY_X + row.width.max(80.0);
    let mut x = BODY_X;
    let mut dy = 0.0f32;
    let pitch = REACTION_H + 6.0;
    for (k, (_, w, _)) in row.reactions.iter().enumerate() {
        let chip_w = w + 16.0;
        if x > BODY_X && x + chip_w > max_x {
            x = BODY_X;
            dy += pitch;
        }
        out.push((Action::Chip(k), rect(x, dy, x + chip_w, dy + REACTION_H)));
        x += chip_w + 6.0;
    }
    if row.add {
        if x > BODY_X && x + ADD > max_x {
            x = BODY_X;
            dy += pitch;
        }
        out.push((Action::Add, rect(x, dy - 2.0, x + ADD, dy - 2.0 + ADD)));
    }
    (out, dy + REACTION_H)
}

/// The row's reaction chips, then its Retry and Dismiss buttons, with the
/// content top at `top` (list coordinates).
fn controls(row: &Row, top: f32) -> Vec<(Action, Common::D2D_RECT_F)> {
    let (mut out, _) = reaction_layout(row);
    let base_y = top + row.reactions_y;
    for (_, r) in &mut out {
        r.top += base_y;
        r.bottom += base_y;
    }
    if let Some((_, w, buttons)) = &row.error {
        let y = top + row.error_y;
        let mut x = BODY_X + w + 10.0;
        for (action, (_, bw)) in [Action::Retry, Action::Dismiss].into_iter().zip(buttons) {
            out.push((action, rect(x, y, x + bw + 12.0, y + ERROR_H - 2.0)));
            x += bw + 12.0 + 6.0;
        }
    }
    out
}

/// Each fenced code block's index in `Row::code_blocks`, its card and its
/// Copy pill (when the card is wide enough), with `ty` the text's top.
fn code_cards(row: &Row, ty: f32) -> Vec<(usize, Common::D2D_RECT_F, Option<Common::D2D_RECT_F>)> {
    row.code_blocks
        .iter()
        .enumerate()
        .filter_map(|(k, &(s, l))| {
            let (t, b) = gfx::range_extent(&row.text, s, l)?;
            let card = rect(BODY_X - 4.0, ty + t - 3.0, BODY_X + row.width, ty + b + 3.0);
            let btn = (card.right - card.left > 72.0).then(|| {
                rect(
                    card.right - 52.0,
                    card.top + 3.0,
                    card.right - 4.0,
                    card.top + 21.0,
                )
            });
            Some((k, card, btn))
        })
        .collect()
}

/// The code block whose Copy pill is under (x, y), with `ty` the text's top.
fn copy_at(row: &Row, ty: f32, x: f32, y: f32) -> Option<usize> {
    code_cards(row, ty).into_iter().find_map(|(k, _, btn)| {
        btn.filter(|b| x >= b.left && x < b.right && y >= b.top && y < b.bottom)
            .map(|_| k)
    })
}

impl Rows {
    /// Row `i`'s controls and their rectangles in list coordinates from the
    /// row's top.
    pub fn controls(&self, i: usize, grouped: bool) -> Vec<(Action, Common::D2D_RECT_F)> {
        self.row(i)
            .map(|row| controls(row, content_top(grouped)))
            .unwrap_or_default()
    }

    /// Row `i`'s failed-reaction text in list coordinates from the row's
    /// top, beside its Retry reaction and Dismiss.
    pub fn error_rect(&self, i: usize, grouped: bool) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let (_, w, _) = row.error.as_ref()?;
        let y = content_top(grouped) + row.error_y;
        Some(rect(BODY_X, y, BODY_X + w, y + ERROR_H - 2.0))
    }

    /// Row `i`'s link into a thread, from the row's top: a root's "N replies
    /// · View thread" or a broadcast reply's "Replied to a thread · View
    /// thread".
    pub fn thread_link(&self, i: usize, grouped: bool) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let top = content_top(grouped);
        if let Some(t) = &row.thread {
            let vw = gfx::metrics(&t.view).widthIncludingTrailingWhitespace;
            let uw = t.unread.as_ref().map_or(0.0, |(_, uw)| 18.0 + uw);
            let y = top + row.thread_y;
            return Some(rect(
                BODY_X,
                y,
                BODY_X + 6.0 + t.count_w + uw + 8.0 + vw + 6.0,
                y + THREAD_H,
            ));
        }
        let m = gfx::metrics(row.context.as_ref()?);
        let y = top + row.context_y;
        Some(rect(
            BODY_X,
            y,
            BODY_X + m.widthIncludingTrailingWhitespace,
            y + m.height,
        ))
    }
}

impl Rows {
    /// Row `i`'s attachment under (x, y) relative to the row's top-left:
    /// its index, and whether the point is on a revealed spoiler's "Hide
    /// spoiler" button.
    pub fn file_at(&self, i: usize, grouped: bool, x: f32, y: f32) -> Option<(usize, bool)> {
        let row = self.row(i)?;
        let (x, y) = (x - BODY_X, y - content_top(grouped) - row.files_y);
        let inside =
            |r: &Common::D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let f = row.files.list.iter().find(|f| inside(&f.rect))?;
        Some((f.index, inside(&crate::files::hide_rect(f.rect).0)))
    }

    /// Row `i`'s link preview parts (rectangle relative to the row's
    /// top-left, what each opens, its name), in reading order.
    pub fn embed_targets(
        &self,
        i: usize,
        grouped: bool,
    ) -> Vec<(Common::D2D_RECT_F, String, String)> {
        let Some(row) = self.row(i) else {
            return Vec::new();
        };
        let (dx, dy) = (BODY_X, content_top(grouped) + row.embeds_y);
        crate::embeds::targets(&row.embeds)
            .into_iter()
            .map(|(r, t, n)| {
                (
                    rect(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy),
                    t,
                    n,
                )
            })
            .collect()
    }

    /// Row `i`'s link preview picture `p` of card `c`, relative to the
    /// row's top-left.
    pub fn embed_picture(
        &self,
        i: usize,
        grouped: bool,
        c: usize,
        p: usize,
    ) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let r = crate::embeds::picture_rect(&row.embeds, c, p)?;
        let (dx, dy) = (BODY_X, content_top(grouped) + row.embeds_y);
        Some(rect(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy))
    }

    /// Row `i`'s attachment `k` relative to the row's top-left.
    pub fn file_rect(&self, i: usize, grouped: bool, k: usize) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let f = row.files.list.iter().find(|f| f.index == k)?;
        let (dx, dy) = (BODY_X, content_top(grouped) + row.files_y);
        Some(rect(
            f.rect.left + dx,
            f.rect.top + dy,
            f.rect.right + dx,
            f.rect.bottom + dy,
        ))
    }

    /// Row `i`'s "(edited)" marker after its text, or with `in_time` its
    /// header's time, which carries the marker on an ungrouped row,
    /// relative to the row's top-left.
    pub fn edited_marker(&self, i: usize, in_time: bool) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        if let Some((l, w, x, y)) = &row.edited {
            let (x, y) = (BODY_X + x, row.text_y + y);
            return Some(rect(x, y, x + w, y + gfx::metrics(l).height));
        }
        let h = row.header.as_ref().filter(|_| in_time)?;
        let m = gfx::metrics(&h.time);
        let (x, y) = (h.time_x(), row.header_y + 4.0);
        Some(rect(
            x,
            y,
            x + m.widthIncludingTrailingWhitespace,
            y + m.height,
        ))
    }

    /// Row `i`'s time, in row-local DIPs (left, top, width, height): its
    /// header's, or a grouped row's clock in the avatar column, as drawn.
    pub fn time_rect(&self, i: usize, grouped: bool) -> Option<(f32, f32, f32, f32)> {
        let row = self.row(i)?;
        if let Some(h) = &row.header {
            let m = gfx::metrics(&h.time);
            let top = content_top(grouped) + row.header_y + 4.0;
            return Some((
                h.time_x(),
                top,
                m.widthIncludingTrailingWhitespace,
                m.height,
            ));
        }
        if !grouped || row.join.is_some() {
            return None;
        }
        let line = gfx::range_rects(&row.text, 0, 1)
            .first()
            .map_or(20.0, |r| r.height);
        Some((PAD_X, content_top(true) + row.text_y, AVATAR, line))
    }

    /// Whether a point on row `i`, in row-local DIPs, is on its author's
    /// avatar.
    pub fn on_avatar(&self, i: usize, grouped: bool, x: f32, y: f32) -> bool {
        let Some(row) = self.row(i) else { return false };
        let hy = content_top(grouped) + row.header_y;
        row.header.is_some()
            && (PAD_X..PAD_X + AVATAR).contains(&x)
            && (hy..hy + AVATAR).contains(&y)
    }

    /// Whether `(x, y)` (row coordinates) is on row `i`'s author name.
    pub fn on_name(&self, i: usize, grouped: bool, x: f32, y: f32) -> bool {
        let Some(row) = self.row(i) else {
            return false;
        };
        let Some(h) = &row.header else {
            return false;
        };
        let hy = content_top(grouped) + row.header_y;
        let name_h = gfx::metrics(&h.name).height;
        x >= BODY_X && x < BODY_X + h.name_w && y >= hy && y < hy + name_h
    }

    /// Row `i`'s "View original" in its quote, relative to the row's
    /// top-left.
    /// Who a point on row `i` names, in row-local DIPs (from the row's left
    /// edge and top): its author's avatar or name, its quoted author's, or
    /// a mention pill (its text range, joined across style runs).
    pub fn who_at(&self, i: usize, grouped: bool, x: f32, y: f32) -> Option<Who> {
        let row = self.row(i)?;
        let inside = |l: f32, t: f32, w: f32, h: f32| x >= l && x < l + w && y >= t && y < t + h;
        let top = content_top(grouped);
        // A join line's picture and names open their cards, like an
        // author's.
        if let Some(j) = &row.join {
            let cy = top + row.text_y + join_line_h(row) / 2.0;
            if inside(PAD_X, cy - AVATAR / 2.0, AVATAR, AVATAR) {
                return Some(Who::Join(0));
            }
            let (tx, ty) = (x - row.text_x(), y - (top + row.text_y));
            let p = gfx::hit_text_point(&row.text, tx, ty)?;
            return j
                .names
                .iter()
                .position(|&(s, l)| p >= s && p < s + l)
                .map(Who::Join);
        }
        if let Some(h) = &row.header {
            let hy = top + row.header_y;
            let name_h = gfx::metrics(&h.name).height;
            if inside(PAD_X, hy, AVATAR, AVATAR) || inside(BODY_X, hy, h.name_w, name_h) {
                return Some(Who::Author);
            }
        }
        if let Some(q) = &row.quote {
            let hy = row.lead + QUOTE_TOP + QUOTE_PAD_Y;
            let ax = BODY_X + QUOTE_PAD_X;
            let ay = hy + (QUOTE_HEADING - QUOTE_AVATAR) / 2.0;
            let name = gfx::metrics(&q.name);
            if inside(ax, ay, QUOTE_AVATAR, QUOTE_AVATAR)
                || inside(
                    ax + QUOTE_AVATAR + 6.0,
                    hy + 1.0,
                    name.widthIncludingTrailingWhitespace,
                    name.height,
                )
            {
                return Some(Who::Quote);
            }
        }
        let (tx, ty) = (x - BODY_X, y - (top + row.text_y));
        if row.mentions.is_empty() {
            return None;
        }
        let p = gfx::hit_text_point(&row.text, tx, ty)?;
        let k = row
            .mentions
            .iter()
            .position(|&(s, l, _)| p >= s && p < s + l)?;
        let (mut start, mut end) = (row.mentions[k].0, row.mentions[k].0 + row.mentions[k].1);
        for &(s, l, _) in row.mentions[..k].iter().rev() {
            if s + l != start {
                break;
            }
            start = s;
        }
        for &(s, l, _) in &row.mentions[k + 1..] {
            if s != end {
                break;
            }
            end = s + l;
        }
        Some(Who::Mention(start as usize, end as usize))
    }

    /// Row `i`'s fenced code block Copy pill under (x, y), returning the code
    /// body (without its language header line) to copy to the clipboard.
    pub fn code_copy_at(&self, i: usize, grouped: bool, x: f32, y: f32) -> Option<String> {
        let row = self.row(i)?;
        let k = copy_at(row, content_top(grouped) + row.text_y, x, y)?;
        let (s, l) = row.code_blocks[k];
        let slice = row.plain16.get(s as usize..(s + l) as usize)?;
        let full = String::from_utf16_lossy(slice);
        let body = full
            .split_once('\n')
            .map_or(full.as_str(), |(_, rest)| rest);
        Some(body.to_owned())
    }

    /// The part of row `i` (message `m`) under (x, y), in row-local DIPs as
    /// `who_at`, that lights under the pointer.
    pub fn hover_at(&self, i: usize, m: &crate::model::Message, x: f32, y: f32) -> Option<Hover> {
        let row = self.row(i)?;
        let grouped = m.grouped;
        let inside =
            |r: &Common::D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let ty = content_top(grouped) + row.text_y;
        if let Some(k) = self.spoiler_at(i, grouped, x, y) {
            return Some(Hover::Spoiler(k));
        }
        if let Some(k) = copy_at(row, ty, x, y) {
            return Some(Hover::Copy(k));
        }
        if let Some(Who::Mention(s, e)) = self.who_at(i, grouped, x, y) {
            return Some(Hover::Mention(s, e));
        }
        let tx = x - row.text_x();
        if !row.links.is_empty()
            && let Some(p) = gfx::hit_text_point(&row.text, tx, y - ty)
            && let Some(k) = row.links.iter().position(|(s, l, _)| p >= *s && p < s + l)
        {
            return Some(Hover::Link(k));
        }
        if self
            .edited_marker(i, m.time.ends_with("(edited)"))
            .is_some_and(|r| inside(&r))
        {
            return Some(Hover::Edited);
        }
        if let Some((k, hide)) = self.file_at(i, grouped, x, y) {
            let a = m.attachments.get(k)?;
            let hidden = crate::files::hidden(a, &m.revealed);
            if hide && a.spoiler && !hidden {
                return Some(Hover::Hide(k));
            }
            if !hidden && crate::playback::is_voice(a) {
                let f = row.files.list.iter().find(|f| f.index == k)?;
                let r = self.file_rect(i, grouped, k)?;
                return matches!(
                    crate::playback::part_at(f, r, x, y),
                    Some(crate::playback::Part::Play)
                )
                .then_some(Hover::Play(k));
            }
            return Some(Hover::File(k));
        }
        if let Some(k) = self
            .embed_targets(i, grouped)
            .iter()
            .position(|(r, _, _)| inside(r))
        {
            return Some(Hover::Embed(k));
        }
        // The forward's buttons, and inside its original the links, hidden
        // spoilers, files and Hide spoiler (a voice card only by its play
        // button), as in the row itself.
        let (p, r, _) = row
            .forward_parts(grouped)
            .into_iter()
            .find(|(p, r, _)| *p != ForwardPart::Body && inside(r))?;
        match p {
            ForwardPart::Transcript(_) | ForwardPart::Body => None,
            ForwardPart::Jump(k) if row.link_cards.get(k).is_none_or(|c| c.original.is_none()) => {
                None
            }
            ForwardPart::File(k) => {
                let voice = row
                    .forward
                    .as_ref()
                    .and_then(|card| card.original.as_ref())
                    .and_then(|(c, nested)| {
                        let a = c.messages.first()?.attachments.get(k)?;
                        if crate::files::hidden(a, &c.messages[0].revealed) {
                            return None;
                        }
                        nested.files.list.iter().find(|f| f.index == k && f.voice)
                    });
                match voice {
                    Some(f) => matches!(
                        crate::playback::part_at(f, r, x, y),
                        Some(crate::playback::Part::Play)
                    )
                    .then_some(Hover::Forward(p)),
                    None => Some(Hover::Forward(p)),
                }
            }
            _ => Some(Hover::Forward(p)),
        }
    }

    /// Row `i`'s hidden spoiler under (x, y), in row-local DIPs as
    /// `who_at`: its index in `Row::spoilers`.
    pub fn spoiler_at(&self, i: usize, grouped: bool, x: f32, y: f32) -> Option<usize> {
        let row = self.row(i)?;
        let (tx, ty) = (x - BODY_X, y - (content_top(grouped) + row.text_y));
        row.spoilers.iter().position(|&(s, l, hidden)| {
            hidden
                && gfx::range_rects(&row.text, s, l).iter().any(|m| {
                    tx >= m.left && tx < m.left + m.width && ty >= m.top && ty < m.top + m.height
                })
        })
    }

    /// The bounds of row `i`'s spoiler `k` relative to the row's top-left.
    pub fn spoiler_rect(&self, i: usize, grouped: bool, k: usize) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let &(s, l, _) = row.spoilers.get(k)?;
        let (dx, dy) = (BODY_X, content_top(grouped) + row.text_y);
        gfx::range_rects(&row.text, s, l)
            .iter()
            .map(|m| {
                rect(
                    dx + m.left,
                    dy + m.top,
                    dx + m.left + m.width,
                    dy + m.top + m.height,
                )
            })
            .reduce(|a, b| {
                rect(
                    a.left.min(b.left),
                    a.top.min(b.top),
                    a.right.max(b.right),
                    a.bottom.max(b.bottom),
                )
            })
    }

    /// Row `i`'s hidden spoilers, by index in `Row::spoilers`.
    pub fn hidden_spoilers(&self, i: usize) -> Vec<usize> {
        self.row(i).map_or_else(Vec::new, |row| {
            (0..row.spoilers.len())
                .filter(|&k| row.spoilers[k].2)
                .collect()
        })
    }

    /// Row `i`'s quote panel, when it opens an original (a deleted one cannot).
    pub fn quote_panel(&self, i: usize) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let q = row.quote.as_ref().filter(|q| q.view_w > 0.0)?;
        let y = row.lead + QUOTE_TOP;
        Some(rect(BODY_X, y, BODY_X + row.width, y + q.height))
    }

    pub fn quote_link(&self, i: usize) -> Option<Common::D2D_RECT_F> {
        let row = self.row(i)?;
        let q = row.quote.as_ref()?;
        let x = BODY_X + row.width - QUOTE_PAD_X - q.view_w;
        let y = row.lead + QUOTE_TOP + QUOTE_PAD_Y + 2.0;
        let h = gfx::metrics(&q.view).height;
        Some(rect(x, y, x + q.view_w, y + h))
    }
}

/// The row above the first message: "Load older messages", "Loading…",
/// the error and Retry, or "Beginning of conversation", as in egui.
pub const HEAD_H: f32 = 44.0;

/// The head's label and whether it is a button.
pub fn head_label(state: crate::live::Older) -> (&'static str, bool) {
    use crate::live::Older;
    match state {
        Older::More => ("Load older messages", true),
        Older::Loading => ("Loading\u{2026}", true),
        Older::Failed => ("Retry", true),
        Older::Start => ("Beginning of conversation", false),
    }
}

/// What a history head shows: a centred label or quiet bordered button,
/// optionally after a muted note (the error before Retry).
pub struct Head<'a> {
    pub label: &'a str,
    pub button: bool,
    pub enabled: bool,
    pub note: Option<&'a str>,
}

impl crate::live::Older {
    pub fn head(self) -> Head<'static> {
        let (label, button) = head_label(self);
        Head {
            label,
            button,
            enabled: self != crate::live::Older::Loading,
            note: (self == crate::live::Older::Failed).then_some(HEAD_ERROR),
        }
    }
}

/// The head's button (or label) rectangle relative to the head's top-left,
/// for a list `full` DIPs wide.
pub fn head_rect(g: &Gfx, state: crate::live::Older, full: f32) -> Result<Common::D2D_RECT_F> {
    head_button_rect(g, &state.head(), full)
}

pub fn head_button_rect(g: &Gfx, head: &Head, full: f32) -> Result<Common::D2D_RECT_F> {
    let format = if head.button {
        &g.formats.head_button
    } else {
        &g.formats.head
    };
    let w = gfx::metrics(&g.layout(&gfx::wide(head.label), format, 1e6)?)
        .widthIncludingTrailingWhitespace;
    let bw = if head.button { w + 20.0 } else { w };
    let mut x = (full - bw) / 2.0;
    if let Some(note) = head.note {
        // The note, then the button, centred together.
        let note = g.layout(&gfx::wide(note), &g.formats.head, 1e6)?;
        let nw = gfx::metrics(&note).widthIncludingTrailingWhitespace;
        x = (full - (nw + 8.0 + bw)) / 2.0 + nw + 8.0;
    }
    let h = if head.button { 27.0 } else { 16.0 };
    Ok(rect(x, (HEAD_H - h) / 2.0, x + bw, (HEAD_H + h) / 2.0))
}

const NEW: &str = "New messages";

const HEAD_ERROR: &str = "Couldn\u{2019}t load older messages.";

/// The height of a join line's first line of text, which its picture and
/// user-plus centre on.
fn join_line_h(row: &Row) -> f32 {
    gfx::range_rects(&row.text, 0, 1)
        .first()
        .map_or(JOIN_SIZE * 1.35, |r| r.height)
}

/// Draws the head with its top-left at (0, y).
pub fn draw_head(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    state: crate::live::Older,
    full: f32,
    y: f32,
    hover: bool,
) -> Result<()> {
    draw_head_row(g, dc, &state.head(), full, y, hover)
}

pub fn draw_head_row(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    head: &Head,
    full: f32,
    y: f32,
    hover: bool,
) -> Result<()> {
    let r = head_button_rect(g, head, full)?;
    let r = rect(r.left, r.top + y, r.right, r.bottom + y);
    if let Some(note) = head.note {
        let note = g.layout(&gfx::wide(note), &g.formats.head, 1e6)?;
        let nw = gfx::metrics(&note).widthIncludingTrailingWhitespace;
        let nh = gfx::metrics(&note).height;
        crate::text::draw(
            dc,
            &note,
            r.left - 8.0 - nw,
            y + (HEAD_H - nh) / 2.0,
            &g.brushes.muted,
        );
    }
    if !head.button {
        let l = g.layout(&gfx::wide(head.label), &g.formats.head, 1e6)?;
        crate::text::draw(dc, &l, r.left, r.top, &g.brushes.muted);
        return Ok(());
    }
    // Web's quiet bordered history button.
    let lit = head.enabled && hover;
    if lit {
        fill_round(dc, r, RADIUS, &g.brushes.border);
    }
    stroke_round(
        dc,
        r,
        RADIUS,
        if lit {
            &g.brushes.muted
        } else {
            &g.brushes.border
        },
    );
    let l = g.layout(&gfx::wide(head.label), &g.formats.head_button, 1e6)?;
    let lh = gfx::metrics(&l).height;
    let brush = if lit {
        &g.brushes.text
    } else {
        &g.brushes.muted
    };
    crate::text::draw(dc, &l, r.left + 10.0, r.top + (27.0 - lh) / 2.0, brush);
    Ok(())
}

/// Top padding of a row's content.
pub fn content_top(grouped: bool) -> f32 {
    if grouped { 3.0 } else { 14.0 }
}

/// Top of a row's hover/focus highlight in row-local DIPs: starts below any
/// date/unread divider and below the 10-DIP inter-group gap so non-grouped
/// rows get symmetric 4-DIP top and bottom highlight padding.
pub fn highlight_top(row: &Row, grouped: bool) -> f32 {
    highlight_top_for(row.lead, row.quote.is_some(), grouped)
}

fn highlight_top_for(lead: f32, has_quote: bool, grouped: bool) -> f32 {
    if grouped || has_quote {
        lead
    } else {
        lead + 10.0
    }
}

/// Top of a row's hover toolbar in row-local DIPs: pinned to the top-right
/// corner of the row's hover highlight (as on web), so it never crosses into
/// the preceding row or a date divider, and the 26-DIP bar stays inside a
/// one-line follow-up's highlight.
pub fn bar_top(row: &Row, grouped: bool) -> f32 {
    bar_top_for(row.lead, row.quote.is_some(), grouped)
}

pub(crate) fn bar_top_for(lead: f32, has_quote: bool, grouped: bool) -> f32 {
    highlight_top_for(lead, has_quote, grouped)
}

/// A grouped row's time ("9:42") in the avatar's column, drawn while the
/// row is hovered or focused, as web and the egui desktop.
pub fn draw_grouped_time(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    c: &Conversation,
    rows: &Rows,
    i: usize,
    y: f32,
) -> Result<()> {
    let m = &c.messages[i];
    // A join line has its icon in that column instead.
    let Some(row) = rows.row(i).filter(|_| m.grouped && m.join.is_none()) else {
        return Ok(());
    };
    // "Yesterday at 9:42 AM" → "9:42": the clock ends the header time.
    let short = m.time.split_whitespace().rev().nth(1).unwrap_or_default();
    if short.is_empty() {
        return Ok(());
    }
    let l = g.layout(&gfx::wide(short), &g.formats.time, AVATAR)?;
    let size = gfx::metrics(&l);
    // Centred on the text's first line.
    let line = gfx::range_rects(&row.text, 0, 1)
        .first()
        .map_or(20.0, |r| r.height);
    let x = PAD_X + AVATAR - size.widthIncludingTrailingWhitespace;
    let ty = y + content_top(true) + row.text_y + (line - size.height) / 2.0;
    crate::text::draw(dc, &l, x, ty, &g.brushes.muted);
    Ok(())
}

/// Draws row `i` with its top at `y` (DIPs, list coordinates); `sel` is the
/// selected UTF-16 range of its text.
pub fn draw_row(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    c: &Conversation,
    rows: &mut Rows,
    i: usize,
    y: f32,
    sel: Option<(u32, u32)>,
    files: Option<&mut crate::files::Ctx>,
) -> Result<()> {
    draw_row_with_screen_y(g, dc, c, rows, i, y, f64::from(y), sel, files)
}

/// Like [`draw_row`], with an explicit viewport-relative `screen_y` for reply-string
/// physics (`Dangle::tick`) so partial strip repaints do not look like scroll jumps.
#[allow(clippy::too_many_arguments)]
pub fn draw_row_with_screen_y(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    c: &Conversation,
    rows: &mut Rows,
    i: usize,
    y: f32,
    screen_y: f64,
    sel: Option<(u32, u32)>,
    files: Option<&mut crate::files::Ctx>,
) -> Result<()> {
    let m = &c.messages[i];
    let bitmap = if m.picture.is_some() {
        rows.picture(g, c, i)
    } else {
        None
    };
    // Fields, not `row()`, so the row and its reply string borrow apart.
    let Some(row) = rows.rows.get(i).and_then(Option::as_ref) else {
        return Ok(());
    };
    let progress = rows.arrivals.progress(&m.id);
    let quote_lit = rows.quote_hover == Some(i);
    let lit = rows
        .control_hover
        .and_then(|(row, action)| (row == i).then_some(action));
    let thread_lit = rows.thread_hover == Some(i);
    let name_lit = rows.name_hover == Some(i);
    let part = rows
        .part_hover
        .and_then(|(row, part)| (row == i).then_some(part));
    let dangles = &mut rows.dangles;
    crate::motion::row(
        dc,
        rect(0.0, y, BODY_X + row.width + PAD_X, y + row.height),
        progress,
        |rise| {
            draw_content(
                g,
                dc,
                c,
                row,
                i,
                i,
                y + rise,
                screen_y + f64::from(rise),
                sel,
                bitmap,
                files,
                quote_lit,
                lit,
                thread_lit,
                name_lit,
                part,
                Some(dangles),
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_content(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    c: &Conversation,
    row: &Row,
    i: usize,
    media_row: usize,
    y: f32,
    screen_y: f64,
    sel: Option<(u32, u32)>,
    bitmap: Option<ID2D1Bitmap1>,
    mut files: Option<&mut crate::files::Ctx>,
    quote_lit: bool,
    // The Add reaction or chip under the pointer.
    lit: Option<Action>,
    thread_lit: bool,
    name_lit: bool,
    // The link, file, button or pill under the pointer.
    part: Option<Hover>,
    // The reply strings by message id; none for a forwarded original, which has no quote.
    dangles: Option<&mut HashMap<String, (Dangle, std::time::Instant)>>,
) -> Result<()> {
    let m = &c.messages[i];
    let top = y + content_top(m.grouped);
    unsafe {
        // egui's date divider: the muted label between two border rules.
        if let Some((l, w)) = &row.date {
            let full = BODY_X + row.width + PAD_X;
            let cy = y + row.lead / 2.0 + 4.0;
            let lx = (full - w) / 2.0;
            let rule = |x0: f32, x1: f32| {
                if x1 > x0 {
                    dc.FillRectangle(&rect(x0, cy, x1, cy + 1.0), &g.brushes.border);
                }
            };
            rule(PAD_X, lx - 10.0);
            rule(lx + w + 10.0, full - PAD_X);
            crate::text::draw(dc, l, lx, cy - 7.0, &g.brushes.muted);
        }
        // egui's "New messages": a terracotta rule, then its label.
        if let Some((l, w)) = &row.unread {
            let full = BODY_X + row.width + PAD_X;
            let ny = y + if row.date.is_some() { DATE_H } else { 0.0 };
            let lx = full - PAD_X - w;
            let cy = ny + NEW_H / 2.0;
            if lx - 8.0 > PAD_X {
                dc.FillRectangle(&rect(PAD_X, cy, lx - 8.0, cy + 1.0), &g.brushes.terracotta);
            }
            let h = gfx::metrics(l).height;
            crate::text::draw(dc, l, lx, cy - h / 2.0, &g.brushes.terracotta);
        }
        if let Some(q) = &row.quote {
            let qy = y + row.lead + QUOTE_TOP;
            let p = rect(BODY_X, qy, BODY_X + row.width, qy + q.height);
            // Under the pointer the panel lifts and its text brightens, as web.
            let ink = if quote_lit {
                fill_round(dc, p, RADIUS, &g.brushes.raised);
                fill_round(dc, p, RADIUS, &g.brushes.quote_wash);
                stroke_round(dc, p, RADIUS, &g.brushes.quote_edge);
                &g.brushes.text
            } else {
                fill_round(dc, p, RADIUS, &g.brushes.surface);
                stroke_round(dc, p, RADIUS, &g.brushes.border_soft);
                &g.brushes.muted
            };
            let (x, hy) = (p.left + QUOTE_PAD_X, p.top + QUOTE_PAD_Y);
            let a = rect(
                x,
                hy + (QUOTE_HEADING - QUOTE_AVATAR) / 2.0,
                x + QUOTE_AVATAR,
                hy + (QUOTE_HEADING + QUOTE_AVATAR) / 2.0,
            );
            if !crate::avatars::draw(dc, &q.avatar, a, QUOTE_AVATAR * 0.3) {
                fill_round(dc, a, QUOTE_AVATAR * 0.3, &g.solid(q.color)?);
                crate::text::draw(dc, &q.initials, a.left, a.top, &g.brushes.text);
            }
            crate::text::draw(dc, &q.name, a.right + 6.0, hy + 1.0, &g.brushes.muted);
            crate::text::draw(dc, &q.view, p.right - QUOTE_PAD_X - q.view_w, hy + 2.0, ink);
            gfx::fill_quiet_mentions(g, dc, &q.text, &q.mentions, x, hy + QUOTE_HEADING + 1.0);
            crate::text::draw(dc, &q.text, x, hy + QUOTE_HEADING + 1.0, ink);
            if !q.shelf.is_empty() {
                let sy0 = p.top + q.shelf_y;
                for item in &q.shelf {
                    let r = rect(
                        x + item.x,
                        sy0 + item.y,
                        x + item.x + item.w,
                        sy0 + item.y + item.h,
                    );
                    match &item.kind {
                        QuoteShelfKind::Visual(a) => {
                            fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                            let concealed = a.spoiler
                                || a.unavailable
                                || a.status != caper_client::model::AttachmentStatus::Ready;
                            let mut drawn = false;
                            if !concealed && let Some(ctx) = files.as_deref_mut() {
                                let resolved = ctx.media.resolve(a);
                                if matches!(
                                    ctx.media.image(
                                        &resolved.id,
                                        caper_client::attachments::inline_source(&resolved),
                                    ),
                                    caper_client::media::ImageState::Ready(_)
                                ) && let Some(bmp) = ctx.media.texture(&resolved.id)
                                {
                                    crate::files::cover(dc, bmp, r, RADIUS_ITEM)?;
                                    drawn = true;
                                }
                            }
                            if !drawn {
                                let ic = if a.spoiler {
                                    crate::icons::Icon::EyeOff
                                } else if matches!(
                                    a.kind,
                                    caper_client::model::AttachmentKind::Video
                                ) {
                                    crate::icons::Icon::Play
                                } else {
                                    crate::icons::Icon::FileText
                                };
                                crate::icons::draw(
                                    dc,
                                    ic,
                                    rect(
                                        r.left + 14.0,
                                        r.top + 14.0,
                                        r.right - 14.0,
                                        r.bottom - 14.0,
                                    ),
                                    crate::theme::text_muted(),
                                    1.0,
                                );
                            }
                            stroke_round(dc, r, RADIUS_ITEM, &g.brushes.border);
                        }
                        QuoteShelfKind::Gif(gif) => {
                            fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                            let src = gif
                                .still
                                .as_deref()
                                .or(gif.webp.as_deref())
                                .or(gif.gif.as_deref());
                            let mut drawn = false;
                            if let (Some(url), Some(ctx)) = (src, files.as_deref_mut()) {
                                let k = caper_client::klipy::media_key(url);
                                if matches!(
                                    ctx.media.image(&k, Some(url)),
                                    caper_client::media::ImageState::Ready(_)
                                ) && let Some(bmp) = ctx.media.texture(&k)
                                {
                                    crate::files::cover(dc, bmp, r, RADIUS_ITEM)?;
                                    drawn = true;
                                }
                            }
                            if !drawn {
                                crate::icons::draw(
                                    dc,
                                    crate::icons::Icon::Gif,
                                    rect(
                                        r.left + 13.0,
                                        r.top + 13.0,
                                        r.right - 13.0,
                                        r.bottom - 13.0,
                                    ),
                                    crate::theme::text_muted(),
                                    1.0,
                                );
                            }
                            stroke_round(dc, r, RADIUS_ITEM, &g.brushes.border);
                        }
                        QuoteShelfKind::Chip {
                            spoiler,
                            voice,
                            label,
                        } => {
                            fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                            stroke_round(dc, r, RADIUS_ITEM, &g.brushes.border);
                            let ic = if *spoiler {
                                crate::icons::Icon::EyeOff
                            } else if *voice {
                                crate::icons::Icon::Mic
                            } else {
                                crate::icons::Icon::FileText
                            };
                            crate::icons::draw(
                                dc,
                                ic,
                                rect(r.left + 6.0, r.top + 6.0, r.left + 18.0, r.top + 18.0),
                                crate::theme::text_muted(),
                                1.0,
                            );
                            crate::text::draw(
                                dc,
                                label,
                                r.left + 22.0,
                                r.top + 4.0,
                                &g.brushes.muted,
                            );
                        }
                        QuoteShelfKind::Embed {
                            thumb_url,
                            site,
                            title,
                        } => {
                            fill_round(dc, r, RADIUS_ITEM, &g.brushes.raised);
                            stroke_round(dc, r, RADIUS_ITEM, &g.brushes.border);
                            let mut ex = r.left + 6.0;
                            if let Some(url) = thumb_url {
                                let tr = rect(ex, r.top + 4.0, ex + 32.0, r.top + 36.0);
                                fill_round(dc, tr, RADIUS_SMALL + 2.0, &g.brushes.surface);
                                if let Some(ctx) = files.as_deref_mut() {
                                    let k = caper_client::embeds::key(url);
                                    if matches!(
                                        ctx.media.image(&k, Some(url)),
                                        caper_client::media::ImageState::Ready(_)
                                    ) && let Some(bmp) = ctx.media.texture(&k)
                                    {
                                        crate::files::cover(dc, bmp, tr, RADIUS_SMALL + 2.0)?;
                                    }
                                }
                                ex = tr.right + 8.0;
                            }
                            crate::text::draw(dc, site, ex, r.top + 5.0, &g.brushes.muted);
                            crate::text::draw(dc, title, ex, r.top + 19.0, &g.brushes.text);
                        }
                    }
                }
            }
        }
        if let Some(l) = &row.pin {
            // Golden pin icon next to the "Pinned by …" label.
            let (px, py) = (BODY_X, top + row.pin_y + 2.0);
            let gold = g.solid(crate::theme::pin_gold())?;
            fill_round(dc, rect(px + 3.0, py, px + 9.0, py + 6.0), 2.0, &gold);
            dc.FillRectangle(&rect(px + 1.0, py + 6.0, px + 11.0, py + 7.5), &gold);
            dc.FillRectangle(&rect(px + 5.4, py + 7.5, px + 6.6, py + 12.0), &gold);
            crate::text::draw(dc, l, px + 16.0, py - 1.0, &g.brushes.muted);
        }
        let hy = top + row.header_y;
        if let Some(h) = &row.header {
            let a = rect(PAD_X, hy, PAD_X + AVATAR, hy + AVATAR);
            let author = &c.members[m.author];
            if !crate::avatars::draw(dc, &author.avatar, a, AVATAR * 0.3) {
                fill_round(dc, a, AVATAR * 0.3, &g.solid(author.color)?);
                crate::text::draw(dc, &h.initials, a.left, a.top, &g.brushes.text);
            }
            // An animated picture redraws its row on the GIF timer, which
            // holds while nobody watches.
            if let Some(f) = files.as_deref_mut()
                && f.playing
                && let Some(next) = crate::avatars::next_frame(dc, &author.avatar)
            {
                f.next = Some(f.next.map_or(next, |n| n.min(next)));
                f.animated.push(media_row);
            }
            // As web, the name underlines under the pointer: it opens the
            // profile. The shared layout is put back after drawing.
            let whole = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: u32::MAX,
            };
            if name_lit {
                h.name.SetUnderline(true, whole)?;
            }
            crate::text::draw(dc, &h.name, BODY_X, hy, &g.brushes.text);
            if name_lit {
                h.name.SetUnderline(false, whole)?;
            }
            if let Some((l, w)) = &h.admin {
                let gold = crate::theme::pin_gold();
                let bx = BODY_X + h.name_w + BADGE_GAP;
                let by = hy + (gfx::metrics(&h.name).height - BADGE_H) / 2.0;
                let pill = rect(bx, by, bx + w, by + BADGE_H);
                if let Ok(fill) = g.solid_alpha(gold, 0.10) {
                    fill_round(dc, pill, RADIUS_SMALL, &fill);
                }
                if let Ok(edge) = g.solid_alpha(gold, 0.55) {
                    stroke_round(dc, pill, RADIUS_SMALL, &edge);
                }
                let th = gfx::metrics(l).height;
                crate::text::draw(dc, l, bx + 5.0, by + (BADGE_H - th) / 2.0, &g.solid(gold)?);
            }
            // An ungrouped row's "(edited)" rides in its time and
            // underlines under the pointer, as web.
            let edited = (part == Some(Hover::Edited) && row.edited.is_none())
                .then(|| m.time.rfind("(edited)"))
                .flatten()
                .map(|at| text_range(m.time[..at].encode_utf16().count(), 8));
            if let Some(r) = edited {
                h.time.SetUnderline(true, r)?;
            }
            crate::text::draw(dc, &h.time, h.time_x(), hy + 4.0, &g.brushes.muted);
            if let Some(r) = edited {
                h.time.SetUnderline(false, r)?;
            }
        }
        // A call record's phone, as the DM header's Call button draws it,
        // centred in the avatar's column on the text's first line.
        if let Some(call) = &m.call {
            use caper_client::calls::CallTone;
            let line = gfx::range_rects(&row.text, 0, 1)
                .first()
                .map_or(20.0, |r| r.height);
            let size = 16.0;
            let x = PAD_X + (AVATAR - size) / 2.0;
            let iy = top + row.text_y + (line - size) / 2.0;
            let color = match call.tone {
                CallTone::Live => crate::theme::voice_green(),
                CallTone::Ended => crate::theme::text_muted(),
                CallTone::Missed => crate::theme::voice_off(),
            };
            crate::icons::draw(
                dc,
                crate::icons::Icon::Phone,
                rect(x, iy, x + size, iy + size),
                color,
                1.0,
            );
        }
        // Drawn last so its sockets sit over the panel and the avatar.
        if let Some(dangles) = dangles
            && row.quote.is_some()
            && row.header.is_some()
        {
            let qy = y + row.lead + QUOTE_TOP;
            // Row-local, so scrolling moves the frame, not the anchors.
            let anchors = Anchors {
                source: Point {
                    x: f64::from(BODY_X + QUOTE_PAD_X),
                    y: f64::from(qy + QUOTE_PAD_Y + QUOTE_HEADING / 2.0 - y),
                },
                source_r: f64::from(QUOTE_AVATAR / 2.0),
                target: Point {
                    x: f64::from(PAD_X),
                    y: f64::from(hy + AVATAR / 2.0 - y),
                },
                target_r: f64::from(AVATAR / 2.0),
            };
            let now = std::time::Instant::now();
            if dangles.len() > 512 {
                dangles.clear();
            }
            let (dangle, last) = if let Some(slot) = dangles.get_mut(&m.id) {
                slot
            } else {
                dangles
                    .entry(m.id.clone())
                    .or_insert_with(|| (Dangle::new(&m.id, anchors), now))
            };
            if dangle.anchors() != anchors {
                *dangle = Dangle::new(&m.id, anchors);
            }
            let dt = (now - *last).as_secs_f64();
            *last = now;
            if dangle.tick(screen_y, dt, crate::files::motion()) {
                DANGLING.with_borrow_mut(|rows| rows.push(media_row));
            }
            reply_string(g, dc, dangle, y);
        }
        if let Some(l) = &row.context {
            crate::text::draw(dc, l, BODY_X, top + row.context_y, &g.brushes.muted);
        }
        if let Some(t) = &row.thread {
            let uw = t.unread.as_ref().map_or(0.0, |(_, uw)| 18.0 + uw);
            // Web's hover: a wash and hairline over the row's own hover.
            if thread_lit {
                let vw = gfx::metrics(&t.view).widthIncludingTrailingWhitespace;
                let y = top + row.thread_y;
                let r = rect(
                    BODY_X,
                    y,
                    BODY_X + 6.0 + t.count_w + uw + 8.0 + vw + 6.0,
                    y + THREAD_H,
                );
                fill_round(dc, r, RADIUS, &g.brushes.hover);
                stroke_round(dc, r, RADIUS, &g.brushes.border);
            }
            let ty = top + row.thread_y + 3.0;
            crate::text::draw(dc, &t.count, BODY_X + 6.0, ty, &g.brushes.terracotta_bright);
            let mut next_x = BODY_X + 6.0 + t.count_w;
            if let Some((ul, _)) = &t.unread {
                let dot = D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 {
                        X: next_x + 10.0,
                        Y: top + row.thread_y + THREAD_H / 2.0,
                    },
                    radiusX: 2.5,
                    radiusY: 2.5,
                };
                dc.FillEllipse(&dot, &g.brushes.terracotta_bright);
                crate::text::draw(dc, ul, next_x + 18.0, ty, &g.brushes.terracotta_bright);
                next_x += uw;
            }
            crate::text::draw(dc, &t.view, next_x + 8.0, ty, &g.brushes.muted);
        }
        if let Some(notice) = &row.team_notice {
            crate::text::draw(
                dc,
                notice,
                BODY_X,
                top + row.team_notice_y,
                &g.brushes.muted,
            );
        }
        let ty = top + row.text_y;
        let tx = row.text_x();
        let fill = |s: u32, l: u32, brush: &ID2D1SolidColorBrush, pad: f32, radius: f32| {
            for h in gfx::range_rects(&row.text, s, l) {
                fill_round(
                    dc,
                    rect(
                        tx + h.left - pad,
                        ty + h.top,
                        tx + h.left + h.width + pad,
                        ty + h.top + h.height,
                    ),
                    radius,
                    brush,
                );
            }
        };
        // Quote blocks: web's 3px border bar beside the indented lines.
        for &(s, l) in &row.quotes {
            if let Some((t, b)) = gfx::range_extent(&row.text, s, l) {
                dc.FillRectangle(
                    &rect(BODY_X, ty + t, BODY_X + gfx::QUOTE_BAR, ty + b),
                    &g.brushes.border,
                );
            }
        }
        // Fenced code blocks: recessed surface card with hairline border and
        // Copy pill, which lights under the pointer as web's.
        for (k, card, btn) in code_cards(row, ty) {
            fill_round(dc, card, RADIUS_ITEM, &g.brushes.surface);
            stroke_round(dc, card, RADIUS_ITEM, &g.brushes.border);
            if let Some(btn) = btn {
                let copy_lit = part == Some(Hover::Copy(k));
                fill_round(dc, btn, RADIUS_SMALL, &g.brushes.raised);
                if copy_lit {
                    fill_round(dc, btn, RADIUS_SMALL, &g.brushes.hover);
                }
                stroke_round(dc, btn, RADIUS_SMALL, &g.brushes.border);
                let (lbl, w, h) = &g.copy_label;
                crate::text::draw(
                    dc,
                    lbl,
                    btn.left + (48.0 - w) / 2.0,
                    btn.top + (18.0 - h) / 2.0,
                    if copy_lit {
                        &g.brushes.text
                    } else {
                        &g.brushes.muted
                    },
                );
            }
        }
        // Inline code pills.
        for &(s, l) in &row.codes {
            fill(s, l, &g.brushes.raised, 2.0, RADIUS_SMALL);
        }
        // A hidden spoiler is a border-coloured block (its text is drawn
        // invisible); a revealed one keeps a faint background.
        for (k, &(s, l, hidden)) in row.spoilers.iter().enumerate() {
            let brush = if hidden {
                &g.brushes.border
            } else {
                &g.brushes.hover
            };
            fill(s, l, brush, 1.0, RADIUS_SMALL);
            // Web mixes 18% of the text into a hidden spoiler under the pointer.
            if hidden && part == Some(Hover::Spoiler(k)) {
                fill(s, l, &g.brushes.quote_edge, 1.0, RADIUS_SMALL);
            }
        }
        for &(s, l, color) in &row.mentions {
            // The pill under the pointer darkens to 32%, as web's.
            let lit = matches!(part, Some(Hover::Mention(a, b))
                if (s as usize) >= a && ((s + l) as usize) <= b);
            if let Some(rgb) = color
                && let Ok(brush) = g.solid_alpha(rgb, if lit { 0.32 } else { 0.16 })
            {
                fill(s, l, &brush, 2.0, RADIUS_SMALL);
            } else if lit {
                let brush = g.solid_alpha(crate::theme::terracotta(), 0.32)?;
                fill(s, l, &brush, 2.0, RADIUS_SMALL);
            } else {
                fill(s, l, &g.brushes.mention, 2.0, RADIUS_SMALL);
            }
        }
        for &(s, l, color) in &row.quiet_mentions {
            if let Some(rgb) = color
                && let Ok(brush) = g.solid_alpha(rgb, 0.12)
            {
                fill(s, l, &brush, 2.0, RADIUS_SMALL);
            } else {
                fill(s, l, &g.brushes.mention_quiet, 2.0, RADIUS_SMALL);
            }
        }
        for &(s, l, _) in &row.links {
            fill(s, l, &g.brushes.link_bg, 2.0, RADIUS_SMALL);
        }
        if let Some((s, e)) = sel
            && e > s
        {
            fill(s, e - s, &g.brushes.selection, 0.0, 0.0);
        }
        // The link under the pointer brightens, as web's; the shared layout
        // is put back after drawing.
        let link = match part {
            Some(Hover::Link(k)) => row.links.get(k).map(|(s, l, _)| DWRITE_TEXT_RANGE {
                startPosition: *s,
                length: *l,
            }),
            _ => None,
        };
        if let Some(r) = link {
            row.text.SetDrawingEffect(&g.brushes.link_hover, r)?;
        }
        crate::text::draw(dc, &row.text, tx, ty, &g.brushes.text);
        if let Some(r) = link {
            row.text.SetDrawingEffect(&g.brushes.link, r)?;
        }
        if let (Some(p), Some(bmp)) = (&m.picture, bitmap) {
            let r = rect(
                BODY_X,
                top + row.picture_y,
                BODY_X + p.width as f32,
                top + row.picture_y + p.height as f32,
            );
            let brush = dc.CreateBitmapBrush(&bmp, None, None)?;
            brush.SetTransform(&windows_numerics::Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: r.left,
                M32: r.top,
            });
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: RADIUS_ITEM,
                    radiusY: RADIUS_ITEM,
                },
                &brush,
            );
        }
        if let Some((l, _, ex, ey)) = &row.edited {
            let lit = part == Some(Hover::Edited);
            if lit {
                l.SetUnderline(true, text_range(0, 8))?;
            }
            crate::text::draw(dc, l, BODY_X + ex, ty + ey, &g.brushes.muted);
            if lit {
                l.SetUnderline(false, text_range(0, 8))?;
            }
        }
        // A join line: the newcomer's picture in the avatar column, a
        // user-plus where message text starts, and its time, all centred on
        // the text's first line.
        if let Some(j) = &row.join {
            let cy = ty + join_line_h(row) / 2.0;
            let (ix, iy) = (BODY_X, cy - JOIN_ICON / 2.0);
            crate::icons::draw(
                dc,
                crate::icons::Icon::UserPlus,
                rect(ix, iy, ix + JOIN_ICON, iy + JOIN_ICON),
                crate::theme::terracotta_bright(),
                1.0,
            );
            let radius = AVATAR * 0.3;
            for (member, initials) in &j.faces {
                let a = rect(PAD_X, cy - AVATAR / 2.0, PAD_X + AVATAR, cy + AVATAR / 2.0);
                let Some(person) = c.members.get(*member) else {
                    continue;
                };
                if !crate::avatars::draw(dc, &person.avatar, a, radius) {
                    fill_round(dc, a, radius, &g.solid(person.color)?);
                    crate::text::draw(dc, initials, a.left, a.top, &g.brushes.text);
                }
                if let Some(f) = files.as_deref_mut()
                    && f.playing
                    && let Some(next) = crate::avatars::next_frame(dc, &person.avatar)
                {
                    f.next = Some(f.next.map_or(next, |n| n.min(next)));
                    f.animated.push(media_row);
                }
            }
            crate::text::draw(dc, &j.time, tx + j.time_x, ty + j.time_y, &g.brushes.muted);
        }
        if !row.files.list.is_empty() {
            crate::files::draw(
                g,
                dc,
                &row.files,
                &m.attachments,
                &m.revealed,
                files.as_deref_mut(),
                media_row,
                part,
                BODY_X,
                top + row.files_y,
            )?;
        }
        if !row.embeds.cards.is_empty() {
            crate::embeds::draw(
                g,
                dc,
                &row.embeds,
                files.as_deref_mut(),
                media_row,
                match part {
                    Some(Hover::Embed(k)) => Some(k),
                    _ => None,
                },
                BODY_X,
                top + row.embeds_y,
            )?;
        }
        // The forward's card, then each message link's.
        let cards = row
            .forward
            .as_deref()
            .map(|card| (card, row.forward_y, ForwardPart::Conversation))
            .into_iter()
            .chain(
                row.link_cards
                    .iter()
                    .enumerate()
                    .map(|(k, card)| (card, card.y, ForwardPart::Jump(k))),
            );
        for (card, card_y, button_part) in cards {
            let fy = top + card_y;
            let bounds = rect(BODY_X, fy, BODY_X + row.width, fy + card.height);
            fill_round(dc, bounds, RADIUS_CARD, &g.brushes.surface);
            stroke_round(dc, bounds, RADIUS_CARD, &g.brushes.border);
            dc.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
            crate::text::draw(
                dc,
                &card.label,
                BODY_X + FORWARD_PAD,
                fy + FORWARD_PAD,
                &g.brushes.muted,
            );
            let mut sy = fy + FORWARD_PAD + FORWARD_HEAD;
            if let Some((c, nested)) = &card.original {
                // The forward's part under the pointer, as the original's
                // own (only the forward's original has such parts).
                let nested_part = match part {
                    Some(Hover::Forward(p)) if button_part == ForwardPart::Conversation => {
                        match p {
                            ForwardPart::Link(k) => Some(Hover::Link(k)),
                            ForwardPart::Spoiler(k) => Some(Hover::Spoiler(k)),
                            ForwardPart::Hide(k) => Some(Hover::Hide(k)),
                            ForwardPart::File(k)
                                if c.messages
                                    .first()
                                    .and_then(|m| {
                                        m.attachments
                                            .get(k)
                                            .map(|a| !crate::files::hidden(a, &m.revealed))
                                    })
                                    .unwrap_or(false)
                                    && nested
                                        .files
                                        .list
                                        .iter()
                                        .any(|f| f.index == k && f.voice) =>
                            {
                                Some(Hover::Play(k))
                            }
                            ForwardPart::File(k) => Some(Hover::File(k)),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let mut transform = windows_numerics::Matrix3x2::default();
                dc.GetTransform(&mut transform);
                let mut inset = transform;
                inset.M31 += FORWARD_X * transform.M11;
                inset.M32 += FORWARD_X * transform.M12;
                dc.SetTransform(&inset);
                let drawn = draw_content(
                    g,
                    dc,
                    c,
                    nested,
                    0,
                    media_row,
                    sy,
                    f64::from(sy),
                    None,
                    None,
                    files.as_deref_mut(),
                    false,
                    None,
                    false,
                    false,
                    nested_part,
                    None,
                );
                dc.SetTransform(&transform);
                dc.PopAxisAlignedClip();
                drawn?;
                dc.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                sy += nested.height;
            }
            crate::text::draw(
                dc,
                &card.summary,
                BODY_X + FORWARD_PAD,
                sy,
                &g.brushes.muted,
            );
            if card.original.is_some() {
                let vy = fy + card.height - FORWARD_PAD - 32.0;
                let button = rect(
                    BODY_X + FORWARD_PAD,
                    vy,
                    BODY_X + row.width - FORWARD_PAD,
                    vy + 32.0,
                );
                // Lit under the pointer as web's buttons: a border fill and
                // a muted edge.
                if part == Some(Hover::Forward(button_part)) {
                    fill_round(dc, button, RADIUS_CARD - FORWARD_PAD, &g.brushes.border);
                    stroke_round(dc, button, RADIUS_CARD - FORWARD_PAD, &g.brushes.muted);
                } else {
                    stroke_round(dc, button, RADIUS_CARD - FORWARD_PAD, &g.brushes.border);
                }
                crate::text::draw(
                    dc,
                    &card.view,
                    button.left + 8.0,
                    vy + (32.0 - gfx::metrics(&card.view).height) / 2.0,
                    &g.brushes.text,
                );
            }
            dc.PopAxisAlignedClip();
        }
        if let Some((l, _, _)) = &row.error {
            crate::text::draw(dc, l, BODY_X, top + row.error_y + 3.0, &g.brushes.error);
        }
        for (action, r) in controls(row, top) {
            if action == Action::Add {
                let add_lit = lit == Some(Action::Add);
                if add_lit {
                    fill_round(dc, r, RADIUS, &g.brushes.hover);
                }
                let i = rect(r.left + 5.0, r.top + 5.0, r.right - 5.0, r.bottom - 5.0);
                crate::icons::draw(
                    dc,
                    crate::icons::Icon::SmilePlus,
                    i,
                    if add_lit {
                        crate::theme::text()
                    } else {
                        crate::theme::text_muted()
                    },
                    1.0,
                );
                continue;
            }
            let (l, fill, border, label) = match action {
                Action::Chip(k) => {
                    let (l, _, mine) = &row.reactions[k];
                    // Yours, as on web: a pressed terracotta chip.
                    if *mine {
                        (l, &g.brushes.pressed, &g.brushes.terracotta, &g.brushes.own)
                    } else {
                        (l, &g.brushes.raised, &g.brushes.border, &g.brushes.text)
                    }
                }
                Action::Add => continue,
                Action::Retry | Action::Dismiss => {
                    let Some((_, _, buttons)) = &row.error else {
                        continue;
                    };
                    let (l, _) = &buttons[usize::from(action == Action::Dismiss)];
                    // Lit under the pointer as web's buttons.
                    if lit == Some(action) {
                        (l, &g.brushes.border, &g.brushes.muted, &g.brushes.text)
                    } else {
                        (l, &g.brushes.raised, &g.brushes.border, &g.brushes.text)
                    }
                }
            };
            // Chips pad by 8, the small buttons by 6.
            let pad = if matches!(action, Action::Chip(_)) {
                8.0
            } else {
                6.0
            };
            // Reaction chips are pills; the small buttons are controls.
            let radius = if matches!(action, Action::Chip(_)) {
                RADIUS_PILL
            } else {
                RADIUS
            };
            fill_round(dc, r, radius, fill);
            // A chip under the pointer lifts as web's: a text wash, with a
            // brighter edge (terracotta when yours).
            let border = match action {
                Action::Chip(k) if lit == Some(action) => {
                    fill_round(dc, r, radius, &g.brushes.quote_wash);
                    if row.reactions[k].2 {
                        &g.brushes.terracotta_bright
                    } else {
                        &g.brushes.quote_edge
                    }
                }
                _ => border,
            };
            stroke_round(dc, r, radius, border);
            let y = r.top + (r.bottom - r.top - gfx::metrics(l).height) / 2.0;
            crate::text::draw(dc, l, r.left + pad, y, label);
        }
    }
    Ok(())
}

/// A join line's names, for UI Automation: each opens that person's card.
impl crate::App {
    pub fn joiner_count(&self, i: usize) -> usize {
        self.rows
            .row(i)
            .and_then(|row| row.join.as_ref())
            .map_or(0, |j| j.names.len())
    }

    /// The person's name, as the line shows it.
    pub fn joiner_name(&self, i: usize, k: usize) -> String {
        if k != 0 {
            return String::new();
        }
        self.c
            .messages
            .get(i)
            .and_then(|m| m.join.as_ref())
            .map_or_else(String::new, |j| j.name.clone())
    }

    /// Name `k` on row `i`'s join line in client DIPs (its first line).
    pub fn joiner_rect(&self, i: usize, k: usize) -> Option<crate::overlay::Rect> {
        if self.live.is_none() || i < self.rows.lo || i >= self.rows.len() {
            return None;
        }
        let row = self.rows.row(i)?;
        let &(s, l) = row.join.as_ref()?.names.get(k)?;
        let r = *gfx::range_rects(&row.text, s, l).first()?;
        let y = self.history_y()
            + (self.rows.top[i] - self.scroll_top) as f32
            + content_top(true)
            + row.text_y;
        Some((
            self.list_x() + row.text_x() + r.left,
            y + r.top,
            r.width,
            r.height,
        ))
    }

    /// Opens the profile card of name `k` on row `i`'s join line.
    pub fn open_joiner(&mut self, i: usize, k: usize) {
        let (Some((x, y, w, h)), Some(row), Some(m)) = (
            self.joiner_rect(i, k),
            self.rows.row(i),
            self.c.messages.get(i),
        ) else {
            return;
        };
        if let Some((id, entry, author)) = self.person_of(&m.id, row, Who::Join(k)) {
            self.open_profile(id, entry, author, x + w / 2.0, y + h);
        }
    }
}

impl crate::App {
    pub fn forward_parts(
        &self,
        thread: bool,
        i: usize,
    ) -> Vec<(ForwardPart, crate::overlay::Rect, String)> {
        let (c, rows, x, y, bottom) = if thread {
            let Some(t) = &self.thread else {
                return Vec::new();
            };
            let Some((x, y, _, _)) = self.thread_part_rect(crate::thread::Part::Row(i)) else {
                return Vec::new();
            };
            (
                &t.c,
                &t.rows,
                x,
                y,
                crate::theme::HEADER_H + self.thread_hit_h(),
            )
        } else {
            if !self.visible_rows().contains(&i) {
                return Vec::new();
            }
            (
                &self.c,
                &self.rows,
                self.list_x(),
                self.history_y() + (self.rows.top[i] - self.scroll_top) as f32,
                self.typing_rect().1,
            )
        };
        let Some((m, row)) = c.messages.get(i).zip(rows.row(i)) else {
            return Vec::new();
        };
        row.forward_parts(m.grouped)
            .into_iter()
            .filter_map(|(p, r, name)| {
                let top = (y + r.top).max(if thread {
                    crate::theme::HEADER_H
                } else {
                    self.history_y()
                });
                let end = (y + r.bottom).min(bottom);
                (end > top).then_some((
                    p,
                    (x + r.left, y + r.top, r.right - r.left, r.bottom - r.top),
                    name,
                ))
            })
            .collect()
    }

    pub fn forward_at(&self, x: f32, y: f32) -> Option<(usize, ForwardPart)> {
        if !self.in_history(x, y) {
            return None;
        }
        let i = self
            .rows
            .row_at(self.scroll_top + (y - self.history_y()) as f64)?;
        self.forward_parts(false, i)
            .into_iter()
            .find_map(|(p, r, _)| {
                (p != ForwardPart::Body && x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
                    .then_some((i, p))
            })
    }

    /// Pointer clicks keep the voice card's waveform seeking; UIA's File
    /// action remains Play/Pause and Transcript is a separate control.
    pub fn forward_click(&mut self, thread: bool, i: usize, part: ForwardPart, x: f32, y: f32) {
        if let ForwardPart::File(k) = part {
            let rows = if thread {
                self.thread.as_ref().map(|t| &t.rows)
            } else {
                Some(&self.rows)
            };
            if let Some((c, row)) = rows
                .and_then(|rows| rows.row(i))
                .and_then(|r| r.forward.as_ref())
                .and_then(|f| f.original.as_ref())
                && let Some(a) = c.messages[0]
                    .attachments
                    .get(k)
                    .filter(|a| crate::playback::is_voice(a))
                && let Some(f) = row.files.list.iter().find(|f| f.index == k)
                && let Some((_, (rx, ry, w, h), _)) = self
                    .forward_parts(thread, i)
                    .into_iter()
                    .find(|(p, _, _)| *p == part)
                && let Some(hit) = crate::playback::part_at(f, rect(rx, ry, rx + w, ry + h), x, y)
            {
                match hit {
                    crate::playback::Part::Speed => {
                        let sb = crate::playback::speed_rect(rect(rx, ry, rx + w, ry + h));
                        self.open_voice_speed_menu((
                            sb.left,
                            sb.top,
                            sb.right - sb.left,
                            sb.bottom - sb.top,
                        ));
                        return;
                    }
                    crate::playback::Part::Seek(at) => {
                        let a = a.clone();
                        if let Some(duration) = a.duration_ms.filter(|d| *d > 0) {
                            self.play_attachment(&a, Some((at * duration as f32) as u64));
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        self.forward_activate(thread, i, part);
    }

    pub fn forward_activate(&mut self, thread: bool, i: usize, part: ForwardPart) {
        if let ForwardPart::Jump(k) = part {
            let c = if thread {
                self.thread.as_ref().map(|t| &t.c)
            } else {
                Some(&self.c)
            };
            // The API checks access again and opens it like a notification.
            let target = c
                .and_then(|c| c.messages.get(i))
                .and_then(|m| m.links.get(k))
                .and_then(|card| match card {
                    crate::model::LinkCard::Original(m) => {
                        Some((m.channel_id.clone(), m.id.clone()))
                    }
                    crate::model::LinkCard::Locked => None,
                });
            if let (Some((channel, message)), Some(live)) = (target, self.live.as_mut()) {
                live.open_message_link(&channel, &message);
            }
            return;
        }
        if part == ForwardPart::Conversation {
            let c = if thread {
                self.thread.as_ref().map(|t| &t.c)
            } else {
                Some(&self.c)
            };
            if let Some(id) = c.and_then(|c| c.messages.get(i)).map(|m| m.id.clone()) {
                self.open_forward(&id, true);
            }
            return;
        }
        let (c, rows) = if thread {
            let Some(t) = &mut self.thread else { return };
            (&mut t.c, &mut t.rows)
        } else {
            (&mut self.c, &mut self.rows)
        };
        let Some(wrapper) = c.messages.get_mut(i) else {
            return;
        };
        let Some((original, row)) = rows
            .row(i)
            .and_then(|r| r.forward.as_ref())
            .and_then(|f| f.original.as_ref())
        else {
            return;
        };
        let m = &original.messages[0];
        let mut toggle = None;
        match part {
            ForwardPart::Body | ForwardPart::Conversation | ForwardPart::Jump(_) => return,
            ForwardPart::Link(k) => {
                if let Some((_, _, href)) = row.links.get(k) {
                    crate::open_link(href);
                }
                return;
            }
            ForwardPart::Spoiler(k) => {
                let Some(&(s, _, true)) = row.spoilers.get(k) else {
                    return;
                };
                wrapper.forward_revealed.insert(spoiler_key(s));
            }
            ForwardPart::Hide(k) => {
                let Some(a) = m.attachments.get(k).filter(|a| a.spoiler) else {
                    return;
                };
                wrapper.forward_revealed.remove(&a.id);
            }
            ForwardPart::Transcript(k) => {
                let Some(a) = m.attachments.get(k) else {
                    return;
                };
                toggle = Some(crate::playback::expanded_key(&a.id));
            }
            ForwardPart::File(k) => {
                let Some(a) = m.attachments.get(k).cloned() else {
                    return;
                };
                if crate::files::hidden(&a, &wrapper.forward_revealed) {
                    wrapper.forward_revealed.insert(a.id.clone());
                } else if crate::playback::is_voice(&a) {
                    return self.play_attachment(&a, None);
                } else if crate::files::clickable(&a) {
                    if crate::video::playable(&a) {
                        return self.video_activate(crate::video::Control {
                            thread,
                            forward: true,
                            row: i,
                            file: k,
                            part: crate::video::Part::Play,
                        });
                    }
                    if crate::viewer::viewable(&a) {
                        let (items, index) = crate::viewer::gallery(
                            &m.attachments,
                            &wrapper.forward_revealed,
                            &a.id,
                        );
                        return self.open_viewer(items, index);
                    }
                    if let Some(live) = &mut self.live {
                        let a = live.media.resolve(&a);
                        let unix = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        if let Some(url) = live.media.open(&a, unix) {
                            crate::open_link(&url);
                        }
                    }
                    let _ = self.drain_live();
                    return;
                } else {
                    return;
                }
            }
        }
        if let Some(key) = toggle
            && !wrapper.forward_revealed.remove(&key)
        {
            wrapper.forward_revealed.insert(key);
        }
        if let Err(e) = rows.replace(&self.g, c, i) {
            eprintln!("forward layout failed: {e:?}");
        }
        if thread {
            self.dirty.thread = true;
        } else {
            self.drawn = None;
        }
        self.events |= crate::EV_ROWS;
        self.need = true;
    }
}

/// Web's reply string (`chat-reply-connector`): a tin-can red thread hanging
/// from the reply's avatar (its left edge at its vertical center: the leftmost
/// point of a mascot's circle or a picture's rounded square) up to its quote's
/// small avatar, simulated by `caper_client::rope`, with a metal cup at each
/// end that pivots on its mouth, its body and string to the left. `y` is the
/// row's top, where the dangle's row-local coordinates start.
fn reply_string(g: &Gfx, dc: &ID2D1DeviceContext, dangle: &Dangle, y: f32) {
    let point = |p: Point| windows_numerics::Vector2 {
        X: p.x as f32,
        Y: p.y as f32 + y,
    };
    let (start, curves) = dangle.rope().curves();
    unsafe {
        let Ok(factory) = g.d2d.GetFactory() else {
            return;
        };
        let Ok(path) = factory.CreatePathGeometry() else {
            return;
        };
        let Ok(sink) = path.Open() else { return };
        sink.BeginFigure(point(start), Common::D2D1_FIGURE_BEGIN_HOLLOW);
        let mut from = start;
        for (control, to) in curves {
            // A quadratic as the cubic Direct2D draws.
            let lerp = |a: Point, b: Point| Point {
                x: a.x + (b.x - a.x) * 2.0 / 3.0,
                y: a.y + (b.y - a.y) * 2.0 / 3.0,
            };
            sink.AddBezier(&Common::D2D1_BEZIER_SEGMENT {
                point1: point(lerp(from, control)),
                point2: point(lerp(to, control)),
                point3: point(to),
            });
            from = to;
        }
        sink.EndFigure(Common::D2D1_FIGURE_END_OPEN);
        if sink.Close().is_err() {
            return;
        }
        if let Ok(brush) = g.solid_alpha(0xD9363E, 0.85) {
            dc.DrawGeometry(&path, &brush, 1.1, None);
        }
    }
    let a = dangle.anchors();
    for (mouth, turn) in [
        (a.source, dangle.source_turn),
        (a.target, dangle.target_turn),
    ] {
        let (x, cy) = (mouth.x as f32, mouth.y as f32 + y);
        let mut base = windows_numerics::Matrix3x2::default();
        unsafe {
            dc.GetTransform(&mut base);
            let (sin, cos) = (turn as f32).sin_cos();
            // Rotate about the cup's mouth.
            let spin = windows_numerics::Matrix3x2 {
                M11: cos,
                M12: sin,
                M21: -sin,
                M22: cos,
                M31: x - x * cos + cy * sin,
                M32: cy - x * sin - cy * cos,
            };
            dc.SetTransform(&(spin * base));
        }
        crate::icons::draw(
            dc,
            crate::icons::Icon::ReplySocket,
            rect(x - 14.0, cy - 8.0, x + 2.0, cy + 8.0),
            crate::theme::text(),
            1.0,
        );
        unsafe { dc.SetTransform(&base) };
    }
}

#[cfg(test)]
mod tests {
    use super::{DATE_H, bar_top_for, highlight_top_for};

    #[test]
    fn toolbar_sits_inside_highlight_without_crossing_into_previous_row() {
        // Every row: the bar's top edge is the highlight's top edge.
        for lead in [0.0, DATE_H] {
            for (quote, grouped) in [(false, false), (true, false), (false, true)] {
                assert_eq!(
                    bar_top_for(lead, quote, grouped),
                    highlight_top_for(lead, quote, grouped)
                );
            }
        }
        // Non-grouped without divider: below the 10-DIP inter-group gap.
        assert_eq!(bar_top_for(0.0, false, false), 10.0);
        // Non-grouped with date divider: below the divider rule.
        assert_eq!(bar_top_for(DATE_H, false, false), DATE_H + 10.0);
        // Non-grouped with reply quote: at the row's top, beside the quote.
        assert_eq!(bar_top_for(0.0, true, false), 0.0);
        // Grouped row: at the row's top, never above it.
        assert_eq!(bar_top_for(0.0, false, true), 0.0);
        assert_eq!(bar_top_for(DATE_H, false, true), DATE_H);
    }

    #[test]
    fn toolbar_fits_a_one_line_follow_up() {
        use crate::actions::{BAR_H, BAR_MAX_W, bar_width, slot_rect};
        // 22-DIP buttons, 1-DIP gaps, 1-DIP border plus 1-DIP padding.
        assert_eq!(BAR_H, 26.0);
        assert_eq!(slot_rect(0), (2.0, 2.0, 22.0, 22.0));
        assert_eq!(slot_rect(1).0, 25.0);
        assert_eq!(bar_width(7), BAR_MAX_W);
        assert_eq!(BAR_MAX_W, 164.0);
        let (x, _, w, _) = slot_rect(6);
        assert_eq!(x + w + 2.0, BAR_MAX_W);
        // A one-line follow-up: 3 DIPs above and below the 20.25-DIP line
        // (15 DIP × 1.35), rounded up to whole DIPs.
        let highlight = (2.0 * super::content_top(true) + 15.0 * 1.35).ceil();
        assert_eq!(highlight, 27.0);
        assert!(bar_top_for(0.0, false, true) + BAR_H <= highlight);
    }
}
