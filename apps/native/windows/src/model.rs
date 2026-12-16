//! What the UI draws: one open conversation with its space, channels and
//! members. The shared client core (`apps/native/client`) will fill this from
//! the API and gateway; until then `Conversation::demo` generates the
//! benchmark fixture locally (a labelled development mock, never shown as a
//! real account).
use crate::formatting::{BOLD, CODE, CODE_BLOCK, ITALIC, QUOTE, SPOILER, STRIKETHROUGH, UNDERLINE};

/// Presence state for a listed member.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Presence {
    Online,
    Idle,
    Dnd,
    Offline,
    #[default]
    Unknown,
}

impl Presence {
    pub fn from_status(status: &str) -> Self {
        match status {
            "online" => Self::Online,
            "idle" => Self::Idle,
            "dnd" => Self::Dnd,
            "offline" => Self::Offline,
            _ => Self::Unknown,
        }
    }

    /// Online, Idle, or Do Not Disturb (grouped in the "Online" section).
    pub fn is_connected(self) -> bool {
        matches!(self, Self::Online | Self::Idle | Self::Dnd)
    }

    /// Accessible label for UI Automation.
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Idle => "idle",
            Self::Dnd => "Do Not Disturb",
            Self::Offline => "offline",
            Self::Unknown => "status unavailable",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Person {
    pub name: String,
    pub initials: String,
    pub color: u32,
    pub presence: Presence,
    /// Highest colored role's RGB color, for member lists.
    pub role_color: Option<u32>,
    pub avatar: crate::avatars::Avatar,
}

#[derive(PartialEq)]
pub enum Span {
    Text(String),
    /// A live message's text run: its style bits from the shared grammar
    /// (`formatting::BOLD`, ...), and the link it belongs to (its address)
    /// when it is part of one.
    Rich {
        text: String,
        style: i32,
        /// A resolved `@` mention, drawn as a pill.
        mention: bool,
        /// Custom RGB color for a `@role` mention pill, when the role has one.
        mention_color: Option<u32>,
        href: Option<String>,
    },
    /// A fenced code block header or syntax-highlighted token.
    /// `token` is `TokenKind as u8` (0..=9), or `255` for the language header.
    CodeBlock {
        text: String,
        token: u8,
    },
    Bold(String),
    Italic(String),
    Link(String),
    /// A member, by index into `Conversation::members`.
    Mention(usize),
}

#[derive(PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Seed of the generated demo pixels.
    pub seed: u32,
}

#[derive(PartialEq)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
    /// The signed-in account reacted with it.
    pub mine: bool,
    /// A custom emoji's name and picture.
    pub custom: Option<caper_client::custom_emoji::CustomEmoji>,
}

/// The message a reply quotes, drawn in a panel above it.
#[derive(PartialEq)]
pub struct Reply {
    /// The quoted message, and its thread root when it is a thread reply
    /// (View original opens that thread).
    pub id: String,
    pub thread_root: Option<String>,
    pub author: Person,
    /// Its text (or an attachments label); empty when it was deleted.
    pub text: String,
    pub deleted: bool,
    /// The quoted message's resolved mentions, highlighted quietly.
    pub mentions: Vec<caper_client::model::Mention>,
    pub attachments: Vec<caper_client::model::Attachment>,
    pub gif: Option<caper_client::klipy::Gif>,
    pub embeds: Vec<caper_client::model::Embed>,
}

#[derive(PartialEq)]
pub struct Message {
    pub id: String,
    pub author: usize,
    pub time: String,
    /// The time's tooltip, as web's: "Monday, November 30, 2026 at 12:04 AM".
    pub full_time: String,
    /// Same author shortly after the previous message: no avatar or name.
    pub grouped: bool,
    pub spans: Vec<Span>,
    pub picture: Option<Picture>,
    pub reactions: Vec<Reaction>,
    /// A grouped row's "(edited)" marker after its text (ungrouped rows
    /// carry it in `time`).
    pub edited_inline: bool,
    /// A tombstone: its notice is drawn muted.
    pub deleted: bool,
    /// Your message while it sends, keyed by its client message ID: drawn
    /// muted and offering no actions until the server's copy replaces it.
    pub pending: bool,
    pub reply: Option<Reply>,
    /// A thread root's reply count, shown under it.
    pub thread_replies: Option<u64>,
    /// Whether this thread has unread replies for the viewer.
    pub thread_unread: bool,
    /// A thread reply also sent to the channel: "Replied to a thread".
    pub thread_context: bool,
    /// Highlights the row when it mentions the viewer (`@you`, `@everyone`, `@here`).
    pub mentioned: bool,
    /// Highlights the row when it replies to one of the viewer's messages.
    pub reply_to_me: bool,
    /// Renders the `@feedback` confirmation note below the message body.
    pub team_notice: bool,
    /// Why your last reaction failed, shown with Retry and Dismiss.
    pub reaction_error: Option<String>,
    /// The date divider above the message, when it starts a new local day.
    pub date: Option<String>,
    /// The first message you had not read when the channel opened: the
    /// "New messages" divider above it, which also ends the group above.
    pub unread: bool,
    /// Who pinned it ("you" for yourself), shown above it.
    pub pinned_by: Option<String>,
    /// Its files, and which spoilers among them are revealed.
    pub attachments: Vec<caper_client::model::Attachment>,
    pub revealed: std::collections::HashSet<String>,
    /// Link preview cards under its files.
    pub embeds: Vec<caper_client::model::Embed>,
    /// The original's live snapshot, distinct from the wrapper's own content.
    pub forward: Option<Box<caper_client::model::MessageForward>>,
    /// Spoiler reveals belong to this forward, not to its wrapper or siblings.
    pub forward_revealed: std::collections::HashSet<String>,
    /// Cards for the message links in its text, as web's `MessageLinkCards`.
    pub links: Vec<LinkCard>,
    /// A DM call's record: one compact line (phone, sentence, time) with no
    /// avatar, header or actions; `spans` hold its sentence and time.
    pub call: Option<caper_client::calls::CallLine>,
    /// A "joined the space" announcement (`caper_client::joins`): drawn as one
    /// quiet line with normal message interactions (reactions, replies,
    /// threads, pins and actions, except editing).
    pub join: Option<Join>,
    /// Written by a Caper admin (feedback team member): the ADMIN badge
    /// after the name, as web.
    pub admin: bool,
}

/// A join announcement's row: the newcomer's announcement id, display name and
/// index in `Conversation::members` (whose picture the line draws).
#[derive(Clone, PartialEq)]
pub struct Join {
    pub id: String,
    pub name: String,
    pub member: usize,
}

/// A message link's card.
#[derive(PartialEq)]
pub enum LinkCard {
    /// The API answered that this account can't see it.
    Locked,
    /// The original, live: Jump to message opens it.
    Original(Box<caper_client::model::Message>),
}

pub struct Channel {
    pub name: String,
    pub private: bool,
}

/// An owner-named heading over channels in the sidebar: its channels are
/// `Conversation::channels[start..start + count]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    pub start: usize,
    pub count: usize,
}

impl Category {
    /// "emoji name", as the shared core titles it.
    pub fn title(&self) -> String {
        match &self.emoji {
            Some(emoji) => format!("{emoji} {}", self.name),
            None => self.name.clone(),
        }
    }
}

pub struct Space {
    pub name: String,
    /// Its uploaded icon, drawn instead of its initial.
    pub icon: crate::avatars::Avatar,
    /// The official Caper space: a check on its tile and beside its name.
    pub official: bool,
}

/// The open DM: its peer's name, whether it is your own (notes to
/// yourself), and what an empty conversation says under "No messages yet."
#[derive(Clone, PartialEq, Debug)]
pub struct Direct {
    pub name: String,
    pub own: bool,
    pub note: String,
}

pub struct Conversation {
    pub spaces: Vec<Space>,
    pub space: usize,
    pub channels: Vec<Channel>,
    pub channel: usize,
    /// The open space's categories in sidebar order; `channels` lists
    /// those outside any category first, then each category's.
    pub categories: Vec<Category>,
    pub members: Vec<Person>,
    /// The first `listed_members` of `members` are the member list; the
    /// rest are authors who are no longer members.
    pub listed_members: usize,
    /// Whether `Person::presence` is known (the gateway reports presence).
    pub presence: bool,
    /// Private channel member grouping: `(channel_name, reader_user_ids)`.
    pub channel_members: Option<(String, std::collections::HashSet<String>)>,
    /// Whether the viewer can add reactions in this conversation.
    pub can_add_reactions: bool,
    pub messages: Vec<Message>,
    /// A DM instead of a channel: `channel` is then past `channels` (no
    /// channel row is selected) and there is no member list.
    pub direct: Option<Direct>,
    /// A channel you haven't joined, open from Browse (a read-only
    /// preview): `channel` is then past `channels`.
    pub preview: Option<Channel>,
    /// The empty stage's note when the open space has no channel to browse
    /// or invitation to accept: create one, or ask its owner to.
    pub no_channels: Option<String>,
    demo: Option<Demo>,
}

impl Conversation {
    /// A real conversation from the client core, not the development mock.
    pub fn is_live(&self) -> bool {
        self.demo.is_none()
    }

    pub fn has_conversation(&self) -> bool {
        self.direct.is_some() || self.preview.is_some() || self.channel < self.channels.len()
    }

    pub fn live(
        spaces: Vec<Space>,
        space: usize,
        channels: Vec<Channel>,
        channel: usize,
        members: Vec<Person>,
        messages: Vec<Message>,
    ) -> Self {
        let listed_members = members.len();
        Self {
            spaces,
            space,
            channels,
            channel,
            categories: Vec::new(),
            members,
            listed_members,
            presence: false,
            channel_members: None,
            can_add_reactions: false,
            messages,
            direct: None,
            preview: None,
            no_channels: None,
            demo: None,
        }
    }

    /// The header's title: the channel's name, or the DM peer's.
    pub fn title(&self) -> String {
        match (&self.direct, &self.preview) {
            (Some(d), _) => d.name.clone(),
            (None, Some(p)) => p.name.clone(),
            (None, None) => self
                .channels
                .get(self.channel)
                .map_or_else(String::new, |c| c.name.clone()),
        }
    }

    /// The conversation as the composer and screen readers name it:
    /// `#general`, or the peer's name in a DM.
    pub fn place(&self) -> String {
        match &self.direct {
            Some(d) => d.name.clone(),
            None => format!("#{}", self.title()),
        }
    }

    /// What an empty conversation shows: "No messages yet." and its note
    /// (egui's), or your own DM's single line.
    pub fn empty_text(&self) -> (Option<&'static str>, String) {
        if !self.has_conversation() {
            if let Some(note) = self
                .no_channels
                .as_ref()
                .filter(|_| !self.spaces.is_empty())
            {
                return (Some("No channels yet"), note.clone());
            }
            if !self.spaces.is_empty() {
                return (
                    Some("No joined channels"),
                    "Browse channels to find a conversation, or accept a private channel invitation."
                        .into(),
                );
            }
            return (
                Some("Start a conversation"),
                "Create a space for your people, or start a direct message.".into(),
            );
        }
        match &self.direct {
            Some(d) if d.own => (
                None,
                "You can message yourself here to keep notes, reminders, and ideas.".into(),
            ),
            Some(d) => (Some("No messages yet."), d.note.clone()),
            None => (
                Some("No messages yet."),
                format!("Start the conversation in {}.", self.place()),
            ),
        }
    }

    /// The message's plain text (what selection copies and screen readers
    /// read) and its styled spans as (UTF-16 start, length, kind).
    /// Row `i`'s plain text, its styled UTF-16 ranges, and each link's
    /// range and address.
    pub fn plain(&self, i: usize) -> (String, Vec<(usize, usize, SpanKind)>, Vec<Href>) {
        let mut out = String::new();
        let mut len16 = 0;
        let mut spans = Vec::new();
        let mut hrefs = Vec::new();
        for span in &self.messages[i].spans {
            let start = len16;
            if let Span::Rich {
                text,
                style,
                mention,
                mention_color,
                href,
            } = span
            {
                len16 += text.encode_utf16().count();
                out.push_str(text);
                let len = len16 - start;
                let on = |bit: i32| style & bit != 0;
                for (on, kind) in [
                    (on(BOLD), SpanKind::Bold),
                    (on(ITALIC), SpanKind::Italic),
                    (on(UNDERLINE), SpanKind::Underline),
                    (on(STRIKETHROUGH), SpanKind::Strikethrough),
                    (on(CODE), SpanKind::Code),
                    (on(CODE_BLOCK), SpanKind::CodeBlock),
                    (on(SPOILER), SpanKind::Spoiler),
                    (on(QUOTE), SpanKind::Quote),
                ] {
                    if on {
                        spans.push((start, len, kind));
                    }
                }
                if *mention {
                    spans.push((start, len, SpanKind::Mention(*mention_color)));
                }
                if let Some(href) = href {
                    spans.push((start, len, SpanKind::Link));
                    hrefs.push((start, len, href.clone()));
                }
                continue;
            }
            if let Span::CodeBlock { text, token } = span {
                len16 += text.encode_utf16().count();
                out.push_str(text);
                let len = len16 - start;
                spans.push((start, len, SpanKind::CodeBlock));
                if *token == 255 {
                    spans.push((start, len, SpanKind::CodeHeader));
                } else if *token > 0 {
                    spans.push((start, len, SpanKind::CodeToken(*token)));
                }
                continue;
            }
            let (text, kind) = match span {
                Span::Text(t) => (t.clone(), None),
                Span::Bold(t) => (t.clone(), Some(SpanKind::Bold)),
                Span::Italic(t) => (t.clone(), Some(SpanKind::Italic)),
                Span::Link(u) => {
                    hrefs.push((start, u.encode_utf16().count(), u.clone()));
                    (u.clone(), Some(SpanKind::Link))
                }
                Span::Rich { .. } | Span::CodeBlock { .. } => unreachable!("handled above"),
                Span::Mention(a) => (
                    format!("@{}", self.members[*a].name),
                    Some(SpanKind::Mention(None)),
                ),
            };
            len16 += text.encode_utf16().count();
            out.push_str(&text);
            if let Some(kind) = kind {
                spans.push((start, len16 - start, kind));
            }
        }
        (out, spans, hrefs)
    }
}

/// A link's UTF-16 start and length in its row's text, and its address.
pub type Href = (usize, usize, String);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpanKind {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    /// Inline code (`code`).
    Code,
    /// Fenced code block lines.
    CodeBlock,
    /// Language header above a fenced code block.
    CodeHeader,
    /// Syntax highlight token kind (`TokenKind as u8`, 1..=9).
    CodeToken(u8),
    /// Hidden until revealed; neighbouring spoiler spans reveal together.
    Spoiler,
    /// A quoted line (and the newline between two of them).
    Quote,
    Link,
    Mention(Option<u32>),
}

// ---------------------------------------------------------------------------
// Development mock: the benchmark fixture (3000 messages, 48 members), the
// same deterministic generator the earlier Win32, egui and GPUI recreations
// used, so numbers stay comparable.

const AUTHORS: usize = 48;
const CHANNELS: usize = 36;
const FIRST: &[&str] = &[
    "Ana", "Bruno", "Chen", "Dalia", "Emeka", "Fatima", "Gus", "Hana", "Ivan", "Jules", "Kai",
    "Lena", "Mateo", "Nia", "Omar", "Priya", "Quinn", "Rosa", "Sam", "Tomás", "Uma", "Viktor",
    "Wren", "Yuki",
];
const LAST: &[&str] = &["Okafor", "Silva", "Nakamura", "Kowalski", "Haddad", "Reyes"];
const WORDS: &[&str] = &[
    "the",
    "voice",
    "channel",
    "is",
    "pretty",
    "good",
    "today",
    "but",
    "we",
    "should",
    "probably",
    "ship",
    "it",
    "after",
    "lunch",
    "anyone",
    "seen",
    "my",
    "headphones",
    "latency",
    "feels",
    "lower",
    "than",
    "yesterday",
    "release",
    "notes",
    "look",
    "great",
    "can",
    "you",
    "check",
    "staging",
    "again",
    "I",
    "think",
    "the",
    "invite",
    "link",
    "expired",
    "already",
    "lol",
    "honestly",
    "that",
    "was",
    "fast",
    "nice",
    "work",
    "everyone",
    "meeting",
    "moved",
    "to",
    "tomorrow",
    "morning",
    "coffee",
    "first",
    "then",
    "bugs",
    "screenshots",
    "attached",
    "below",
    "server",
    "restarted",
    "fine",
    "now",
    "thanks",
    "for",
    "the",
    "quick",
    "fix",
    "who",
    "owns",
    "this",
    "space",
    "game",
    "night",
    "friday",
    "playlist",
    "updated",
    "with",
    "new",
    "songs",
];
const EMOJI: &[&str] = &[
    "😅",
    "🎉",
    "👍",
    "✨",
    "🤔",
    "🚀",
    "🙌🏽",
    "☕",
    "👨‍👩‍👧",
    "🔥",
    "💯",
    "😂",
];
const REACTIONS: &[&str] = &["👍", "🎉", "😂", "🔥", "❤️", "👀"];
const INTERNATIONAL: &[&str] = &[
    "今日のリリースは最高でした！",
    "我们明天早上开会吧",
    "회의는 내일 아침으로 옮겼어요",
    "مرحبا بالجميع، كيف حالكم؟",
    "शाम को मिलते हैं, ठीक है?",
    "Привет всем, сервер снова работает",
    "שלום לכולם, הכול עובד עכשיו",
];
pub const AUTHOR_COLORS: [u32; 6] = [0x6F9948, 0xB64D32, 0x4D6FB6, 0x8A5BB0, 0xC29A3A, 0x3A9C9A];

struct Demo {
    rng: u64,
    next: u64,
    minute: u32,
}

impl Demo {
    fn next(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

impl Conversation {
    pub fn demo(count: usize) -> Self {
        let members = (0..AUTHORS)
            .map(|i| {
                let first = FIRST[i % FIRST.len()];
                let last = LAST[(i / FIRST.len() + i) % LAST.len()];
                Person {
                    name: format!("{first} {last}"),
                    initials: format!("{}{}", &first[..1], &last[..1]),
                    color: AUTHOR_COLORS[i % 6],
                    presence: if i % 3 == 0 {
                        Presence::Offline
                    } else if i % 5 == 0 {
                        Presence::Idle
                    } else {
                        Presence::Online
                    },
                    role_color: None,
                    // The mock shows mascots, as most accounts do.
                    avatar: crate::avatars::Avatar {
                        mascot: Some((i * 37 % 800) as u16),
                        picture: None,
                    },
                }
            })
            .collect();
        let names = [
            "general",
            "random",
            "release",
            "voice-lab",
            "design",
            "music",
            "games",
            "support",
            "feedback",
            "photos",
            "off-topic",
            "planning",
        ];
        let channels = (0..CHANNELS)
            .map(|i| Channel {
                name: names[i % 12].to_string()
                    + &if i >= 12 {
                        format!("-{}", i / 12)
                    } else {
                        String::new()
                    },
                private: i % 12 == 11,
            })
            .collect();
        let spaces = [
            "Caper Crew",
            "Friends",
            "Game night",
            "Music",
            "Work",
            "Design",
            "Reading",
            "Photos",
        ]
        .iter()
        .map(|n| Space {
            name: (*n).into(),
            icon: crate::avatars::Avatar::default(),
            official: false,
        })
        .collect();
        let mut demo = Demo {
            rng: 0x9E37_79B9_7F4A_7C15,
            next: 0,
            minute: 9 * 60,
        };
        demo.next();
        let mut c = Self {
            spaces,
            space: 0,
            channels,
            channel: 0,
            categories: Vec::new(),
            members,
            listed_members: AUTHORS,
            presence: true,
            channel_members: None,
            can_add_reactions: false,
            messages: Vec::with_capacity(count + 512),
            direct: None,
            preview: None,
            no_channels: None,
            demo: Some(demo),
        };
        for _ in 0..count {
            c.push_demo();
        }
        c
    }

    /// Appends one generated message (how the mock simulates live arrivals).
    pub fn push_demo(&mut self) {
        let Some(rng) = self.demo.as_mut() else {
            return;
        };
        let previous = self.messages.last().map(|m| m.author);
        let author = match previous {
            Some(p) if rng.chance(45) => p,
            _ => rng.below(AUTHORS as u64) as usize,
        };
        let gap = if rng.chance(70) {
            1
        } else {
            1 + rng.below(12) as u32
        };
        rng.minute += gap;
        let grouped = previous == Some(author) && gap < 5;
        let mut spans = Vec::new();
        let words = match rng.below(10) {
            0..=4 => 3 + rng.below(10),
            5..=7 => 12 + rng.below(25),
            _ => 40 + rng.below(70),
        };
        let mut buffer = String::new();
        let flush = |buffer: &mut String, spans: &mut Vec<Span>| {
            if !buffer.is_empty() {
                spans.push(Span::Text(std::mem::take(buffer)));
            }
        };
        for w in 0..words {
            if w > 0 {
                buffer.push(' ');
            }
            match rng.below(100) {
                0..=2 => {
                    flush(&mut buffer, &mut spans);
                    let (a, b) = (rng.pick(WORDS), rng.pick(WORDS));
                    spans.push(Span::Bold(format!("{a} {b}")));
                }
                3..=4 => {
                    flush(&mut buffer, &mut spans);
                    spans.push(Span::Italic(rng.pick(WORDS).to_string()));
                }
                5 => {
                    flush(&mut buffer, &mut spans);
                    spans.push(Span::Mention(rng.below(AUTHORS as u64) as usize));
                }
                6 => {
                    flush(&mut buffer, &mut spans);
                    let n = rng.below(9000);
                    spans.push(Span::Link(format!("https://caper.chat/s/{n}")));
                }
                7..=9 => buffer.push_str(rng.pick(EMOJI)),
                10 if rng.chance(30) => buffer.push_str(rng.pick(INTERNATIONAL)),
                _ => buffer.push_str(rng.pick(WORDS)),
            }
        }
        flush(&mut buffer, &mut spans);
        let picture = rng.chance(4).then(|| {
            let w = 240 + rng.below(160) as u32;
            Picture {
                width: w,
                height: w * (5 + rng.below(4) as u32) / 10,
                seed: rng.next() as u32,
            }
        });
        let reactions = if rng.chance(12) {
            (0..1 + rng.below(3))
                .map(|i| Reaction {
                    emoji: REACTIONS[(i as usize * 2 + author) % REACTIONS.len()].into(),
                    count: 1 + rng.below(9) as u32,
                    mine: false,
                    custom: None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let id = format!("m{:06}", rng.next);
        rng.next += 1;
        let (h, m) = ((rng.minute / 60) % 12, rng.minute % 60);
        let time = format!(
            "{}:{m:02} {}",
            if h == 0 { 12 } else { h },
            if (rng.minute / 60) % 24 < 12 {
                "AM"
            } else {
                "PM"
            }
        );
        self.messages.push(Message {
            id,
            author,
            time,
            full_time: String::new(),
            grouped,
            spans,
            picture,
            reactions,
            edited_inline: false,
            unread: false,
            deleted: false,
            pending: false,
            reply: None,
            thread_replies: None,
            thread_unread: false,
            thread_context: false,
            mentioned: false,
            reply_to_me: false,
            team_notice: false,
            reaction_error: None,
            date: None,
            pinned_by: None,
            attachments: Vec::new(),
            revealed: Default::default(),
            embeds: Vec::new(),
            forward: None,
            forward_revealed: Default::default(),
            links: Vec::new(),
            join: None,
            call: None,
            admin: false,
        });
    }
}

impl Conversation {
    /// Adds a message from the signed-in member (member 0 in the mock) to
    /// this conversation only; the client core will send it instead.
    pub fn send_local(&mut self, text: String) {
        let time = self
            .messages
            .last()
            .map(|m| m.time.clone())
            .unwrap_or_default();
        let grouped = self.messages.last().is_some_and(|m| m.author == 0);
        let id = format!("local{}", self.messages.len());
        self.messages.push(Message {
            id,
            author: 0,
            time,
            full_time: String::new(),
            grouped,
            spans: vec![Span::Text(text)],
            picture: None,
            reactions: Vec::new(),
            edited_inline: false,
            unread: false,
            deleted: false,
            pending: false,
            reply: None,
            thread_replies: None,
            thread_unread: false,
            thread_context: false,
            mentioned: false,
            reply_to_me: false,
            team_notice: false,
            reaction_error: None,
            date: None,
            pinned_by: None,
            attachments: Vec::new(),
            revealed: Default::default(),
            embeds: Vec::new(),
            forward: None,
            forward_revealed: Default::default(),
            links: Vec::new(),
            join: None,
            call: None,
            admin: false,
        });
    }
}

/// Procedural premultiplied BGRA pixels for a demo picture.
pub fn demo_pixels(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    let (r0, g0, b0) = (seed & 0xff, (seed >> 8) & 0xff, (seed >> 16) & 0xff);
    for y in 0..h {
        for x in 0..w {
            let v = ((x * 255 / w) ^ (y * 255 / h)) & 0xff;
            out.extend_from_slice(&[
                ((b0 + y % 89) / 2) as u8,
                ((g0 + x % 97) / 2) as u8,
                ((r0 + v) / 2) as u8,
                255,
            ]);
        }
    }
    out
}
