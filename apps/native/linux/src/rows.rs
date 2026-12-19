//! The message lists' rows: what each shows, how a new list differs from the
//! shown one, and the recycled row widgets of a `GtkListView`.

use crate::images::{AvatarView, Icon, Images};
use caper_client::attachments::FreshUrl;
use caper_client::dates;
use caper_client::model::ReactorGroup;
use caper_client::model::{Author, Mention, Message};
use caper_client::permissions;
use caper_client::rope::{Anchors, Dangle, Point};
use chrono::{DateTime, Local};
use gtk::{glib, pango, prelude::*};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

thread_local! {
    /// The account's quick reactions (`Account::quick_reactions`), set when
    /// it loads and after each reaction you add.
    static QUICK_REACTIONS: RefCell<Vec<String>> = RefCell::new(
        caper_client::model::DEFAULT_QUICK_REACTIONS.map(str::to_owned).to_vec(),
    );
}

/// Toolbars built from now on show `quick`; shown ones update on next hover.
pub fn set_quick_reactions(quick: Vec<String>) {
    QUICK_REACTIONS.with_borrow_mut(|current| *current = quick);
}

/// One reaction chip: the emoji, how many reacted, and whether you did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub emoji: String,
    pub count: usize,
    pub mine: bool,
    /// Who reacted, as every client words it: names once loaded, else a
    /// count. The chip's hover card.
    pub summary: String,
    /// A custom emoji's name and picture, and whether the picture loaded.
    pub custom: Option<caper_client::custom_emoji::CustomEmoji>,
    pub ready: bool,
}

impl Chip {
    /// `:name:` for a custom emoji, else the emoji.
    pub fn label(&self) -> String {
        caper_client::custom_emoji::label(&self.emoji, self.custom.as_ref())
    }
}

/// What a row offers from its toolbar and menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    /// React, reply and pin: a sent message in a joined conversation.
    pub act: bool,
    /// Edit and delete: your own message.
    pub mine: bool,
    /// Add reactions (the channel's Add reactions bit).
    pub react: bool,
    /// Pin and unpin (Pin messages).
    pub pin: bool,
    /// Delete someone else's message (Manage messages).
    pub moderate: bool,
    pub pinned: bool,
    /// Open its thread (main-list messages only).
    pub thread: bool,
}

/// A reply's quote card, as desktop: the quoted author (with their
/// avatar) and up to three lines of their text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    /// "Blocked message" in place of a blocked author.
    pub author: String,
    /// None for a blocked author.
    pub avatar: Option<crate::images::Avatar>,
    /// The whole text, an attachments label, or "Message"; None once the
    /// original is deleted, or for a blocked author.
    pub text: Option<String>,
    pub deleted: bool,
    /// The quoted message's resolved mentions, highlighted quietly.
    pub mentions: Vec<caper_client::model::Mention>,
    pub attachments: Vec<caper_client::model::Attachment>,
    pub gif: Option<caper_client::klipy::Gif>,
    pub embeds: Vec<caper_client::model::Embed>,
}

/// One message row, compared whole: an unchanged row keeps its item and
/// widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The message id, or the client id of your message while it sends.
    pub id: String,
    /// The local day, on the first row of each day.
    pub day: Option<String>,
    /// Drawn under the previous row by the same author (no avatar or name).
    pub grouped: bool,
    /// The next row is `grouped` under this one: as web, the two sit 4px apart.
    pub continued: bool,
    pub author: String,
    /// Who wrote it, for their profile card.
    pub person: Author,
    pub avatar: crate::images::Avatar,
    /// The uploaded picture loaded, so a row redraws once it arrives.
    pub picture_ready: bool,
    pub time: String,
    /// The time's tooltip: "Monday, November 30, 2026 at 12:04 AM".
    pub full_time: String,
    /// The text, block by block (`markup::Body`).
    pub markup: crate::markup::Body,
    pub pending: bool,
    pub edited: bool,
    /// "Pinned by …".
    pub pinned_by: Option<String>,
    /// Who pinned this message, so clicking "Pinned by …" opens their profile.
    pub pinned_author: Option<Author>,
    /// You pinned it: a terracotta wash rather than other pins' gold, as web.
    pub pinned_own: bool,
    /// The quoted message, drawn as desktop's card.
    pub reply: Option<Quote>,
    /// The quoted message and its thread, which a click jumps to.
    pub reply_target: Option<(String, Option<String>)>,
    /// The quote shows in full rather than three lines.
    pub reply_expanded: bool,
    /// A line under the message: an empty thread's invitation to reply.
    pub footer: Option<String>,
    pub reactions: Vec<Chip>,
    /// Your reaction failed: shown under the row with Retry and Dismiss.
    pub reaction_error: Option<String>,
    /// "3 replies ● Unread View thread" (Pango markup), on a thread root in
    /// the main list.
    pub replies: Option<String>,
    /// Up to three recent thread participant avatars beside the reply summary.
    pub thread_participants: Vec<crate::images::Avatar>,
    /// A thread reply also sent to the channel, in the main list: "Replied
    /// to a thread · View thread" above it.
    pub broadcast: bool,
    /// It mentions you: a terracotta-tinted row, as desktop.
    pub mentioned: bool,
    /// Someone replied to you: the same row, tinted a little deeper.
    pub replied: bool,
    /// Currently being edited inline in the composer.
    pub editing: bool,
    /// The message a jump opened ("View original", a forward's original):
    /// when that jump began (monotonic µs), for its fading highlight
    /// (`flash`).
    pub focused: Option<i64>,
    /// The first message that was unread when you opened the conversation:
    /// a "New messages" divider above it.
    pub unread: bool,
    /// The oldest message there is: "Beginning of conversation" above it.
    pub beginning: bool,
    /// It asked the Caper team, so it carries their notice.
    pub team_notice: bool,
    pub offers: Offers,
    /// Files, link previews and a GIF below the text.
    pub content: crate::content::Content,
    /// A run of blocked authors' messages: its key, "N blocked messages"
    /// and whether it is shown. Such a row draws only that notice.
    pub blocked_run: Option<(String, String, bool)>,
    /// A "joined the space" announcement (`caper_client::joins`), drawn as one
    /// quiet line with normal message interactions (reactions, replies,
    /// threads, pins and actions, except editing).
    pub join: Option<JoinLine>,
    /// Written by someone you blocked (inside a run you chose to show).
    pub blocked: bool,
    /// A forward: its card, with the original when it is still available.
    pub forward: Option<(String, Option<Original>)>,
    /// Cards for the message links in its text that have an answer
    /// (`caper_client::link_cards`), as web's `MessageLinkCards`.
    pub links: Vec<LinkCard>,
    /// It just arrived at the live end while you watched: it fades and
    /// rises into place (`mark_arrivals`).
    pub arriving: bool,
    /// A DM call's record: drawn as one compact system line (phone, text,
    /// time) with no avatar or actions, never grouped with its neighbours.
    pub call: Option<caper_client::calls::CallLine>,
}

/// "Ana joined the space.": the newcomer, the line as Pango markup (their name
/// a link to their profile card) and as plain text, and their small picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinLine {
    pub person: Author,
    pub markup: String,
    pub text: String,
    /// The newcomer's avatar, and whether its uploaded picture has loaded, so
    /// the row is filled again when it arrives.
    pub face: (crate::images::Avatar, bool),
}

/// The newcomer's picture edge, and the line's centre is its.
const JOIN_FACE: i32 = 22;

/// A join line's name link.
const JOIN_LINK: &str = "caper-join:";

impl JoinLine {
    pub fn new(person: Author, images: &crate::images::Images) -> Self {
        let markup = format!(
            "<a href=\"{JOIN_LINK}\"><b>{}</b></a>{}",
            glib::markup_escape_text(&person.name),
            glib::markup_escape_text(caper_client::joins::SUFFIX),
        );
        let avatar = author_avatar(&person);
        let ready = images.picture_ready(&avatar);
        Self {
            text: caper_client::joins::sentence(&person.name),
            markup,
            person,
            face: (avatar, ready),
        }
    }
}

/// A message link's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkCard {
    /// The API answered that this account can't see it.
    Unavailable,
    /// The original, live, and the link's channel and message to jump to.
    Original {
        channel: String,
        message: String,
        original: Box<Original>,
    },
}

impl LinkCard {
    fn new(
        source: &caper_client::model::ForwardSource,
        images: &Images,
        revealed: &crate::media::Revealed,
        scope: String,
    ) -> Self {
        let original = &source.message;
        let mut shown = Original::new(original, images, revealed, scope, false);
        // Unlike a forward's snapshot, a linked message brings its previews.
        if !original.is_deleted() && !original.content.suppress_embeds {
            shown.content.embeds.clone_from(&original.content.embeds);
        }
        Self::Original {
            channel: original.channel_id.clone(),
            message: original.id.clone(),
            original: Box::new(shown),
        }
    }

    /// "Linked message", the original and Jump to message; or the muted
    /// "Message you can't view" pill.
    fn view(&self, images: &Rc<Images>, handler: &Handler) -> gtk::Widget {
        let Self::Original {
            channel,
            message,
            original,
        } = self
        else {
            let pill = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            pill.set_halign(gtk::Align::Start);
            pill.add_css_class("link-card-locked");
            let theme = crate::settings::active_theme();
            pill.append(&images.icon_image(Icon::Lock, &theme.text.muted, 13));
            pill.append(
                &gtk::Label::builder()
                    .label("Message you can\u{2019}t view")
                    .xalign(0.0)
                    .css_classes(["muted", "small"])
                    .build(),
            );
            return pill.upcast();
        };
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        card.add_css_class("forward-card");
        card.append(
            &gtk::Label::builder()
                .label("Linked message")
                .xalign(0.0)
                .css_classes(["muted", "small"])
                .build(),
        );
        card.append(&original.view(images, handler, None));
        let jump = gtk::Button::with_label("Jump to message");
        jump.add_css_class("flat");
        jump.add_css_class("inline");
        jump.set_halign(gtk::Align::Start);
        let (handler, channel, message) = (handler.clone(), channel.clone(), message.clone());
        jump.connect_clicked(move |_| {
            handler(Action::OpenMessageLink {
                channel: channel.clone(),
                message: message.clone(),
            })
        });
        card.append(&jump);
        card.upcast()
    }
}

/// A forwarded original, as its card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Original {
    pub author: String,
    pub person: Author,
    pub avatar: crate::images::Avatar,
    pub markup: crate::markup::Body,
    pub edited: bool,
    /// Each reaction and its count.
    pub reactions: Vec<(
        String,
        Option<caper_client::custom_emoji::CustomEmoji>,
        usize,
        bool,
    )>,
    pub content: crate::content::Content,
    /// "2 replies · View conversation", on cards in the list.
    pub view: Option<String>,
}

impl Original {
    pub fn new(
        message: &Message,
        images: &Images,
        revealed: &crate::media::Revealed,
        scope: String,
        view: bool,
    ) -> Self {
        let deleted = message.is_deleted();
        Self {
            author: message.author.name.clone(),
            person: message.author.clone(),
            avatar: author_avatar(&message.author),
            markup: if deleted {
                let theme = crate::settings::active_theme();
                let muted = &theme.text.muted;
                crate::markup::Body::notice(&format!(
                    "<span foreground=\"{muted}\"><i>This message was deleted.</i></span>"
                ))
            } else if message.content.text.is_empty()
                && message.content.attachments.iter().any(|file| file.voice)
            {
                let theme = crate::settings::active_theme();
                let muted = &theme.text.muted;
                crate::markup::Body::notice(&format!(
                    "<span foreground=\"{muted}\">Voice message</span>"
                ))
            } else {
                crate::markup::Body::message(&message.content.text, &message.content.mentions)
            },
            edited: message.edited_at.is_some() && !deleted,
            reactions: if deleted {
                Vec::new()
            } else {
                message
                    .reactions
                    .iter()
                    .map(|reaction| {
                        let custom = caper_client::custom_emoji::of(reaction);
                        let ready = images.custom_emoji_ready(custom.as_ref());
                        (
                            reaction.emoji.clone(),
                            custom,
                            reaction.author_ids.len(),
                            ready,
                        )
                    })
                    .collect()
            },
            content: if deleted {
                crate::content::Content::default()
            } else {
                crate::content::Content {
                    scope: Some(scope.clone()),
                    attachments: message
                        .content
                        .attachments
                        .iter()
                        .map(|attachment| {
                            (
                                images.media.resolve(attachment),
                                attachment.spoiler
                                    && !revealed
                                        .get(&scope)
                                        .is_some_and(|ids| ids.contains(&attachment.id)),
                            )
                        })
                        .collect(),
                    embeds: Vec::new(),
                    gif: message.content.gif.clone(),
                }
            },
            view: view.then(|| {
                let count = message
                    .thread
                    .as_ref()
                    .map_or(0, |summary| summary.reply_count);
                match count {
                    0 => "View conversation".to_owned(),
                    1 => "1 reply · View conversation".to_owned(),
                    count => format!("{count} replies · View conversation"),
                }
            }),
        }
    }

    /// The original's author line, text, files and reactions.
    pub fn view(&self, images: &Rc<Images>, handler: &Handler, open: Option<&str>) -> gtk::Box {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("original");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let avatar = AvatarView::new(24, false);
        avatar.set(images, &self.avatar);
        line.append(&avatar.root);
        let name = gtk::Label::builder()
            .label(&self.author)
            .xalign(0.0)
            .css_classes(["author"])
            .build();
        line.append(&name);
        if self.edited {
            line.append(
                &gtk::Label::builder()
                    .label("(edited)")
                    .css_classes(["time"])
                    .build(),
            );
        }
        root.append(&line);
        if !self.markup.is_empty() {
            let body = crate::markup::View::default();
            body.connect_link(profile_link(handler));
            body.set(&self.markup);
            root.append(&body.root);
        }
        if let Some(view) = crate::content::view(images, &self.content, handler) {
            root.append(&view);
        }
        if !self.reactions.is_empty() {
            let line: gtk::Box = crate::app::named("GtkBox", "Original reactions");
            line.set_spacing(10);
            for (emoji, custom, count, _) in &self.reactions {
                let chip = gtk::Box::new(gtk::Orientation::Horizontal, 3);
                chip.append(&images.reaction_emoji(emoji, custom.as_ref(), 16, "12pt"));
                chip.append(
                    &gtk::Label::builder()
                        .label(count.to_string())
                        .css_classes(["muted", "small"])
                        .build(),
                );
                chip.set_tooltip_text(Some(&format!(
                    "{}, {count} {}",
                    caper_client::custom_emoji::label(emoji, custom.as_ref()),
                    if *count == 1 { "reaction" } else { "reactions" }
                )));
                line.append(&chip);
            }
            root.append(&line);
        }
        if let (Some(label), Some(id)) = (&self.view, open) {
            let button = gtk::Button::with_label(label);
            button.add_css_class("flat");
            button.add_css_class("inline");
            button.set_halign(gtk::Align::Start);
            let (handler, id) = (handler.clone(), id.to_owned());
            button.connect_clicked(move |_| handler(Action::ViewForward(id.clone())));
            root.append(&button);
        }
        root
    }
}

impl Row {
    /// What a screen reader announces for the row (GTK 4.12's list item
    /// label): "Maya, 2:15 AM, see you at noon", then its files, edits and
    /// sending state; a blocked run reads its notice.
    pub fn accessible_label(&self) -> String {
        if let Some((_, notice, _)) = &self.blocked_run {
            return notice.clone();
        }
        if let Some(join) = &self.join {
            return format!("{}, {}", join.text, self.time);
        }
        if let Some(call) = &self.call {
            return format!("{} {}", call.text(), self.time);
        }
        let text = self.markup.plain();
        let files = self.content.attachments.len() + usize::from(self.content.gif.is_some());
        let text = text.trim();
        let mut out = String::with_capacity(self.author.len() + self.time.len() + text.len() + 32);
        let push = |out: &mut String, part: &str| {
            if part.is_empty() {
                return;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(part);
        };
        push(&mut out, &self.author);
        if self.person.admin && !self.person.is_guest {
            push(&mut out, "Admin");
        }
        push(&mut out, &self.time);
        push(&mut out, text);
        if text.is_empty() {
            // Nothing else speaks for the files, so name them: "Image ·
            // picture.png"; a hidden spoiler keeps its name hidden.
            for (file, hidden) in &self.content.attachments {
                use caper_client::model::AttachmentKind;
                if file.voice {
                    push(&mut out, "Voice message");
                    continue;
                }
                let kind = match file.kind {
                    AttachmentKind::Image => "Image",
                    AttachmentKind::Video => "Video",
                    AttachmentKind::Audio => "Audio",
                    AttachmentKind::File => "File",
                };
                if *hidden {
                    push(&mut out, &format!("Spoiler {}", kind.to_lowercase()));
                } else {
                    push(&mut out, &format!("{kind} · {}", file.name));
                }
            }
            if self.content.gif.is_some() {
                push(&mut out, "GIF");
            }
        } else if files == 1 {
            push(&mut out, "1 attachment");
        } else if files > 1 {
            push(&mut out, &format!("{files} attachments"));
        }
        if self.edited {
            push(&mut out, "edited");
        }
        if self.pending {
            push(&mut out, "sending");
        }
        out
    }

    /// "⊘ N blocked messages — Show" for a run by blocked accounts.
    fn notice(key: String, label: String, shown: bool, author: &Author) -> Self {
        Self {
            id: format!("blocked:{key}"),
            day: None,
            grouped: false,
            continued: false,
            author: String::new(),
            person: author.clone(),
            avatar: author_avatar(author),
            picture_ready: false,
            time: String::new(),
            full_time: String::new(),
            markup: crate::markup::Body::default(),
            pending: false,
            edited: false,
            pinned_by: None,
            pinned_author: None,
            pinned_own: false,
            reply: None,
            reply_target: None,
            reply_expanded: false,
            footer: None,
            reactions: Vec::new(),
            reaction_error: None,
            replies: None,
            thread_participants: Vec::new(),
            broadcast: false,
            mentioned: false,
            replied: false,
            editing: false,
            focused: None,
            unread: false,
            beginning: false,
            team_notice: false,
            offers: Offers::default(),
            content: crate::content::Content::default(),
            blocked_run: Some((key, label, shown)),
            join: None,
            blocked: false,
            forward: None,
            links: Vec::new(),
            arriving: false,
            call: None,
        }
    }
}

/// One change to the shown list, applied in order. Positions are already
/// those of the new list.
#[derive(Debug, PartialEq, Eq)]
pub enum Op {
    /// The row at this index changed in place.
    Replace(usize),
    /// Remove `remove` items at `position`, then insert these new rows there.
    Splice {
        position: usize,
        remove: usize,
        insert: Range<usize>,
    },
}

/// The changes from `old` to `new`: rows are matched by id at both ends
/// (history arrives at the top, live messages at the bottom), the middle is
/// replaced, and matched rows whose content changed are replaced alone.
pub fn diff<O: std::borrow::Borrow<Row>, N: std::borrow::Borrow<Row>>(
    old: &[O],
    new: &[N],
) -> Vec<Op> {
    let old: Vec<&Row> = old.iter().map(O::borrow).collect();
    let new: Vec<&Row> = new.iter().map(N::borrow).collect();
    let prefix = old
        .iter()
        .zip(&new)
        .take_while(|(old, new)| old.id == new.id)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(old, new)| old.id == new.id)
        .count();
    let mut ops: Vec<Op> = (0..prefix)
        .filter(|&index| !std::ptr::eq(old[index], new[index]) && old[index] != new[index])
        .map(Op::Replace)
        .collect();
    let (removed, inserted) = (old.len() - prefix - suffix, new.len() - prefix - suffix);
    if removed > 0 || inserted > 0 {
        ops.push(Op::Splice {
            position: prefix,
            remove: removed,
            insert: prefix..prefix + inserted,
        });
    }
    ops.extend(
        (0..suffix)
            .map(|offset| (old.len() - suffix + offset, new.len() - suffix + offset))
            .filter(|&(before, after)| {
                !std::ptr::eq(old[before], new[after]) && old[before] != new[after]
            })
            .map(|(_, after)| Op::Replace(after)),
    );
    ops
}

/// Applies `new` to `store`, which shows `old`: only new or changed rows get
/// new items, so only they are bound again. Returns whether anything changed.
pub fn apply(store: &gtk::gio::ListStore, old: &[Rc<Row>], new: &[Rc<Row>]) -> bool {
    let item = |index: usize| glib::BoxedAnyObject::new(new[index].clone());
    let ops = diff(old, new);
    for op in &ops {
        let (position, remove, items): (usize, usize, Vec<_>) = match op {
            Op::Replace(index) => (*index, 1, vec![item(*index)]),
            Op::Splice {
                position,
                remove,
                insert,
            } => (*position, *remove, insert.clone().map(item).collect()),
        };
        store.splice(position as u32, remove as u32, &items);
    }
    !ops.is_empty()
}

/// How long a row counts as arriving: long enough for its entrance, short
/// enough that a row bound again later never replays it (desktop's
/// `motion::ARRIVAL`).
pub const ARRIVAL: std::time::Duration = std::time::Duration::from_secs(1);

/// Marks the rows that arrived at the live end, as desktop: rows after the
/// old last row that it did not have, while `watching` (the list follows its
/// end). History pages, a first load and another conversation never move.
/// `sent` names the pending row a sent message replaces, so it keeps its
/// entrance instead of starting another.
pub fn mark_arrivals(
    arrived: &mut HashMap<String, std::time::Instant>,
    old: &[Rc<Row>],
    new: &mut [Rc<Row>],
    watching: bool,
    sent: impl Fn(&str) -> Option<String>,
) {
    let now = std::time::Instant::now();
    arrived.retain(|_, at| now.duration_since(*at) < ARRIVAL);
    // The newest old row still here: a sent message replaces its pending
    // row, which was the old end. Each id's first place in `new`.
    let mut places = HashMap::with_capacity(new.len());
    for (i, row) in new.iter().enumerate() {
        places.entry(row.id.as_str()).or_insert(i);
    }
    let tail = old
        .iter()
        .rev()
        .find_map(|old| places.get(old.id.as_str()).copied());
    if let Some(tail) = tail.filter(|_| watching) {
        for row in &new[tail + 1..] {
            if row.id.is_empty() || arrived.contains_key(&row.id) {
                continue;
            }
            let pending = sent(&row.id).and_then(|client| {
                old.iter()
                    .any(|old| old.id == client)
                    .then(|| arrived.get(&client).copied())
            });
            match pending {
                Some(Some(at)) => {
                    arrived.insert(row.id.clone(), at);
                }
                Some(None) => {}
                None if !old.iter().any(|old| old.id == row.id) => {
                    arrived.insert(row.id.clone(), now);
                }
                None => {}
            }
        }
    }
    for row in new {
        let arriving = arrived.contains_key(&row.id);
        if row.arriving != arriving {
            Rc::make_mut(row).arriving = arriving;
        }
    }
}

/// Message markup by id, rebuilt only when the text or its mentions change.
#[derive(Default)]
pub struct Markup(HashMap<String, (String, Vec<Mention>, crate::markup::Body)>);

impl Markup {
    fn text(&mut self, message: &Message) -> crate::markup::Body {
        let content = &message.content;
        if let Some((text, mentions, markup)) = self.0.get(&message.id)
            && *text == content.text
            && *mentions == content.mentions
        {
            return markup.clone();
        }
        let markup = crate::markup::Body::message(&content.text, &content.mentions);
        self.0.insert(
            message.id.clone(),
            (
                content.text.clone(),
                content.mentions.clone(),
                markup.clone(),
            ),
        );
        markup
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

fn body(message: &Message, markup: &mut Markup) -> crate::markup::Body {
    if message.is_deleted() {
        let theme = crate::settings::active_theme();
        let muted = &theme.text.muted;
        return crate::markup::Body::notice(&format!(
            "<span foreground=\"{muted}\"><i>This message was deleted.</i></span>"
        ));
    }
    markup.text(message)
}

/// A message's built rows by id: a row is built again only when something
/// it shows changed, so an event costs only the rows it touches.
#[derive(Default)]
pub struct Cache {
    /// Who views, as the cached rows were built for.
    viewer: Option<Viewed>,
    /// The date order and clock the cached rows' times and days were written in.
    dates: Option<(dates::DateOrder, dates::Clock)>,
    /// Active theme ID the cached Pango markup colors were baked for.
    theme: Option<String>,
    rows: HashMap<String, Kept>,
    /// Reused across builds so `prepare` swaps maps without reallocating.
    scratch: HashMap<String, Kept>,
}

/// You (account and chat author), whether you can write, and whom you blocked.
type Viewed = (Option<String>, Option<String>, bool, u64, BTreeSet<String>);
/// A message's inputs, its cached `Rc<Row>`, and its local day.
type Kept = (
    Key<'static>,
    Rc<Row>,
    Option<String>,
    Option<(i64, chrono::NaiveDate)>,
);

impl Cache {
    /// Moves the last build's rows into `scratch` and empties `rows` to
    /// collect this build's; all cached rows are dropped when the viewer,
    /// date/time format, or theme changed.
    fn prepare(&mut self, viewer: &Viewer<'_>) {
        let same = self
            .viewer
            .as_ref()
            .is_some_and(|(me, author, joined, bits, blocked)| {
                me.as_deref() == viewer.me
                    && author.as_deref() == viewer.author
                    && *joined == viewer.joined
                    && *bits == viewer.bits
                    && blocked == viewer.blocked
            });
        let order = (dates::current(), dates::current_clock());
        let theme = crate::settings::active_theme();
        if !same || self.dates != Some(order) || self.theme.as_deref() != Some(theme.id.as_str()) {
            self.dates = Some(order);
            self.theme = Some(theme.id.clone());
            self.rows.clear();
            self.viewer = Some((
                viewer.me.map(str::to_owned),
                viewer.author.map(str::to_owned),
                viewer.joined,
                viewer.bits,
                viewer.blocked.clone(),
            ));
        }
        self.scratch.clear();
        std::mem::swap(&mut self.rows, &mut self.scratch);
    }
}

/// Everything one message's row is built from besides the viewer: when it
/// is unchanged, so is the row. Borrowed to compare, owned to keep.
#[derive(PartialEq)]
struct Key<'a> {
    message: Cow<'a, Message>,
    blocked: bool,
    picture_ready: bool,
    /// Your visible pending reactions (emoji, reacting) and the error.
    pending: Vec<(Cow<'a, str>, bool)>,
    error: Option<Cow<'a, str>>,
    reactors: Option<Cow<'a, [ReactorGroup]>>,
    thread_unread: bool,
    expanded: bool,
    editing: bool,
    /// Revealed spoilers of the message and of its forwarded original.
    revealed: [Option<Cow<'a, HashSet<String>>>; 2],
    /// Refreshed URLs of its files and its forwarded original's.
    fresh: Vec<Option<Cow<'a, FreshUrl>>>,
    /// Its message links' answers, in order.
    links: Vec<Option<Option<Cow<'a, caper_client::model::ForwardSource>>>>,
}

impl<'a> Key<'a> {
    fn new(
        message: &'a Message,
        blocked: bool,
        viewer: &Viewer<'a>,
        fresh: &'a BTreeMap<String, FreshUrl>,
    ) -> Self {
        let original = message
            .forward
            .as_ref()
            .and_then(|forward| forward.message.as_ref());
        let files = message.content.attachments.iter().chain(
            original
                .into_iter()
                .flat_map(|original| &original.content.attachments),
        );
        let revealed = |scope: String| viewer.revealed.get(&scope).map(Cow::Borrowed);
        let spoiler =
            |message: &Message| message.content.attachments.iter().any(|file| file.spoiler);
        Self {
            message: Cow::Borrowed(message),
            blocked,
            picture_ready: viewer.images.picture_ready_asset(
                message
                    .author
                    .avatar_asset
                    .as_deref()
                    .filter(|_| message.author.avatar_url.is_some()),
            ),
            pending: if viewer.reactions.pending.is_empty() {
                Vec::new()
            } else {
                viewer
                    .reactions
                    .pending
                    .iter()
                    .filter(|((id, _), pending)| *id == message.id && pending.visible)
                    .map(|((_, emoji), pending)| (Cow::Borrowed(emoji.as_str()), pending.desired))
                    .collect()
            },
            error: viewer.reactions.error(&message.id).map(Cow::Borrowed),
            reactors: viewer
                .reactors
                .get(&message.id)
                .map(|cache| Cow::Borrowed(cache.groups.as_slice())),
            thread_unread: viewer.thread_unread.contains_key(&message.id),
            expanded: viewer.expanded_quotes.contains(&message.id),
            editing: viewer.editing_id == Some(message.id.as_str()),
            revealed: [
                spoiler(message)
                    .then(|| revealed(format!("{}:{}", viewer.surface, message.id)))
                    .flatten(),
                original
                    .filter(|original| spoiler(original))
                    .and_then(|_| revealed(format!("{}:forward:{}", viewer.surface, message.id))),
            ],
            fresh: files
                .map(|file| fresh.get(&file.id).map(Cow::Borrowed))
                .collect(),
            links: linked(message)
                .into_iter()
                .map(|(_, id)| {
                    viewer
                        .link_cards
                        .card(&id)
                        .map(|source| source.map(Cow::Borrowed))
                })
                .collect(),
        }
    }

    fn into_owned(self) -> Key<'static> {
        let owned =
            |set: Option<Cow<'_, HashSet<String>>>| set.map(|set| Cow::Owned(set.into_owned()));
        let [revealed, forward] = self.revealed;
        Key {
            message: Cow::Owned(self.message.into_owned()),
            blocked: self.blocked,
            picture_ready: self.picture_ready,
            pending: self
                .pending
                .into_iter()
                .map(|(emoji, desired)| (Cow::Owned(emoji.into_owned()), desired))
                .collect(),
            error: self.error.map(|error| Cow::Owned(error.into_owned())),
            reactors: self.reactors.map(|groups| Cow::Owned(groups.into_owned())),
            thread_unread: self.thread_unread,
            expanded: self.expanded,
            editing: self.editing,
            revealed: [owned(revealed), owned(forward)],
            fresh: self
                .fresh
                .into_iter()
                .map(|url| url.map(|url| Cow::Owned(url.into_owned())))
                .collect(),
            links: self
                .links
                .into_iter()
                .map(|card| card.map(|source| source.map(|source| Cow::Owned(source.into_owned()))))
                .collect(),
        }
    }
}

/// The message links in a live message's text (none in a tombstone).
fn linked(message: &Message) -> Vec<(String, String)> {
    if message.is_deleted() || !message.content.text.contains("/m/") {
        return Vec::new();
    }
    caper_client::link_cards::links_in(&message.content.text)
}

/// A time's row label ("3:04 PM", "Yesterday at 3:04 PM"), its full hover
/// label, its local day ("Monday, May 4, 2026"), and its cached
/// `(timestamp_millis, NaiveDate)` for grouping — from a single RFC 3339 parse.
fn when(
    created_at: &str,
    now: DateTime<Local>,
    order: dates::DateOrder,
) -> (
    String,
    String,
    Option<String>,
    Option<(i64, chrono::NaiveDate)>,
) {
    let Some(local) = DateTime::parse_from_rfc3339(created_at)
        .ok()
        .map(|date| date.with_timezone(&Local))
    else {
        return (String::new(), String::new(), None, None);
    };
    let parsed = (local.timestamp_millis(), local.date_naive());
    (
        caper_client::grouping::header_time_parsed(local, now, order),
        caper_client::grouping::full_time_parsed(local, order),
        Some(dates::long(local.date_naive(), order)),
        Some(parsed),
    )
}

/// Your message while it sends: its client id, author, time and text.
pub struct Draft<'a> {
    pub id: &'a str,
    pub author: &'a Author,
    pub created_at: &'a str,
    pub text: &'a str,
    /// The files it sends, shown from your local copies.
    pub content: crate::content::Content,
}

/// Who is reading, for reactions and the actions each row offers.
pub struct Viewer<'a> {
    /// Your account id, as reactions list it.
    pub me: Option<&'a str>,
    /// Your chat author id, which your messages carry.
    pub author: Option<&'a str>,
    /// You can write here (a joined channel or a DM, with a chat session).
    pub joined: bool,
    /// Your permission bits in the channel (every bit in a DM).
    pub bits: u64,
    /// Rows in the thread pane: no thread action or reply counts.
    pub in_thread: bool,
    pub images: &'a Images,
    /// Your reactions still on their way, drawn over the server's counts.
    pub reactions: &'a caper_client::reactions::Reactions,
    /// Spoiler attachments you revealed.
    pub revealed: &'a crate::media::Revealed,
    /// Independent presentation of a message (channel, thread or pins).
    pub surface: &'static str,
    /// People you blocked, and the blocked runs you chose to show.
    pub blocked: &'a std::collections::BTreeSet<String>,
    pub shown_blocked: &'a std::collections::HashSet<String>,
    /// Thread roots with replies you haven't read.
    pub thread_unread: &'a std::collections::BTreeMap<String, String>,
    /// Who reacted, by message, as far as loaded.
    pub reactors: &'a std::collections::BTreeMap<String, caper_client::reactions::ReactorCache>,
    /// Messages whose reply quote shows in full.
    pub expanded_quotes: &'a std::collections::HashSet<String>,
    /// What each message link in the text resolved to.
    pub link_cards: &'a caper_client::link_cards::LinkCards,
    /// The message currently being edited inline in the composer.
    pub editing_id: Option<&'a str>,
}

impl Viewer<'_> {
    /// The id reactions list you by: your chat author, else your account.
    pub fn reactor(&self) -> Option<&str> {
        self.author.or(self.me)
    }
}

fn author_avatar(author: &Author) -> crate::images::Avatar {
    crate::images::Avatar::new(
        &author.name,
        author.avatar_id,
        &author.avatar_asset,
        &author.avatar_url,
    )
}

/// The rows for `messages`, oldest first, then `draft`.
pub fn build<'a>(
    messages: impl Iterator<Item = &'a Message>,
    draft: Option<Draft<'a>>,
    markup: &mut Markup,
    cache: &mut Cache,
    viewer: &Viewer<'_>,
) -> Vec<Rc<Row>> {
    const GROUP_WINDOW_MS: i64 = 5 * 60 * 1_000;
    let now = Local::now();
    let order = dates::current();
    let mut rows: Vec<Rc<Row>> = Vec::new();
    let mut previous: Option<(&'a str, Option<(i64, chrono::NaiveDate)>)> = None;
    let mut day: Option<String> = None;
    let mut push = |rows: &mut Vec<Rc<Row>>,
                    id: &str,
                    author: &'a Author,
                    parsed: Option<(i64, chrono::NaiveDate)>,
                    mut row: Rc<Row>,
                    this_day: Option<&str>,
                    separate: bool|
     -> Rc<Row> {
        // A call record or join announcement never joins a group, and the row after it starts one.
        let system = row.call.is_some() || row.join.is_some();
        if separate || system {
            previous = None;
        }
        let first_of_day = this_day.is_some() && this_day != day.as_deref();
        if first_of_day {
            previous = None;
            day = this_day.map(str::to_owned);
        }
        // A reply quote, pin or thread link keeps its header, like desktop.
        let header = row.reply.is_some() || row.pinned_by.is_some() || row.broadcast;
        let grouped = match (previous, parsed) {
            (Some((prev_author, Some((prev_ms, prev_day)))), Some((ms, local_day)))
                if !header && prev_author == author.id =>
            {
                (ms - prev_ms).abs() <= GROUP_WINDOW_MS && prev_day == local_day
            }
            _ => false,
        };
        previous = (!system).then_some((author.id.as_str(), parsed));
        let expected_day = this_day.filter(|_| first_of_day);
        if row.id != id || row.day.as_deref() != expected_day || row.grouped != grouped {
            let row_mut = Rc::make_mut(&mut row);
            if row_mut.id != id {
                row_mut.id = id.to_owned();
            }
            row_mut.day = expected_day.map(str::to_owned);
            row_mut.grouped = grouped;
        }
        rows.push(Rc::clone(&row));
        row
    };
    let fresh = viewer.images.media.fresh();
    cache.prepare(viewer);
    let messages: Vec<&Message> = messages.collect();
    // Each message, whether a shown blocked run holds it, and whether a
    // notice comes right before it (so it starts a new group).
    enum Step {
        Notice(Box<Row>),
        Message(usize, bool),
    }
    let mut plan = Vec::new();
    for item in caper_client::blocking::rows(&messages, viewer.blocked, viewer.me) {
        match item {
            caper_client::blocking::Row::Message(index) => plan.push(Step::Message(index, false)),
            caper_client::blocking::Row::Blocked { range, key } => {
                let shown = viewer.shown_blocked.contains(&key);
                plan.push(Step::Notice(Box::new(Row::notice(
                    key,
                    caper_client::blocking::label(range.len()),
                    shown,
                    &messages[range.start].author,
                ))));
                if shown {
                    plan.extend(range.map(|index| Step::Message(index, true)));
                }
            }
        }
    }
    let mut separate_next = false;
    for step in plan {
        let (index, blocked) = match step {
            Step::Notice(row) => {
                rows.push(Rc::new(*row));
                separate_next = true;
                continue;
            }
            Step::Message(index, blocked) => (index, blocked),
        };
        let message = messages[index];
        let separate = std::mem::take(&mut separate_next);
        let key = Key::new(message, blocked, viewer, &fresh);
        let (owned_id, key, row, this_day, parsed) = match cache.scratch.remove_entry(&message.id) {
            Some((owned_id, entry)) if entry.0 == key => {
                (owned_id, entry.0, entry.1, entry.2, entry.3)
            }
            _ => {
                let (time, full_time, this_day, parsed) = when(&message.created_at, now, order);
                let row = Rc::new(Row {
                    id: message.id.clone(),
                    time,
                    full_time,
                    ..message_row(message, blocked, markup, viewer)
                });
                (message.id.clone(), key.into_owned(), row, this_day, parsed)
            }
        };
        let row = push(
            &mut rows,
            &message.id,
            &message.author,
            parsed,
            row,
            this_day.as_deref(),
            separate,
        );
        cache.rows.insert(owned_id, (key, row, this_day, parsed));
    }
    if let Some(draft) = draft {
        let avatar = author_avatar(draft.author);
        let (time, full_time, this_day, parsed) = when(draft.created_at, now, order);
        let row = Rc::new(Row {
            id: draft.id.to_owned(),
            day: None,
            grouped: false,
            continued: false,
            author: draft.author.name.clone(),
            person: draft.author.clone(),
            picture_ready: viewer.images.picture_ready(&avatar),
            avatar,
            time,
            full_time,
            markup: crate::markup::Body::message(draft.text, &[]),
            pending: true,
            edited: false,
            pinned_by: None,
            pinned_author: None,
            pinned_own: false,
            reply: None,
            reply_target: None,
            reply_expanded: false,
            footer: None,
            reactions: Vec::new(),
            reaction_error: None,
            replies: None,
            thread_participants: Vec::new(),
            broadcast: false,
            mentioned: false,
            replied: false,
            editing: false,
            focused: None,
            unread: false,
            beginning: false,
            team_notice: false,
            offers: Offers::default(),
            content: draft.content,
            blocked_run: None,
            join: None,
            blocked: false,
            forward: None,
            links: Vec::new(),
            arriving: false,
            call: None,
        });
        let separate = std::mem::take(&mut separate_next);
        let _ = push(
            &mut rows,
            draft.id,
            draft.author,
            parsed,
            row,
            this_day.as_deref(),
            separate,
        );
    }
    for index in 1..rows.len() {
        let continued = rows[index].grouped;
        if rows[index - 1].continued != continued {
            Rc::make_mut(&mut rows[index - 1]).continued = continued;
            if rows[index - 1].blocked_run.is_none()
                && let Some(entry) = cache.rows.get_mut(&rows[index - 1].id)
            {
                entry.1 = Rc::clone(&rows[index - 1]);
            }
        }
    }
    if let Some(last) = rows.last_mut()
        && last.continued
    {
        Rc::make_mut(last).continued = false;
        if last.blocked_run.is_none()
            && let Some(entry) = cache.rows.get_mut(&last.id)
        {
            entry.1 = Rc::clone(last);
        }
    }
    cache.scratch.clear();
    rows
}

/// A message's row, apart from where it sits in the list.
fn message_row(message: &Message, blocked: bool, markup: &mut Markup, viewer: &Viewer<'_>) -> Row {
    let avatar = author_avatar(&message.author);
    let deleted = message.is_deleted();
    let call =
        caper_client::calls::call_line(message, &message.author.name, viewer.author.or(viewer.me));
    // A call record offers nothing: no reply, reaction, pin, edit or menu.
    let act = viewer.joined && !deleted && call.is_none();
    let is_join = !deleted && caper_client::joins::is_join(message);
    let replies_to_me = viewer.me.is_some_and(|me| {
        message.author.id != me
            && message
                .reply_to
                .as_ref()
                .is_some_and(|reply| reply.author.id == me)
    });
    Row {
        id: String::new(),
        day: None,
        grouped: false,
        continued: false,
        author: message.author.name.clone(),
        person: message.author.clone(),
        picture_ready: viewer.images.picture_ready(&avatar),
        avatar,
        time: String::new(),
        full_time: String::new(),
        markup: if is_join {
            crate::markup::Body::default()
        } else {
            body(message, markup)
        },
        pending: false,
        edited: message.edited_at.is_some() && !deleted,
        pinned_by: message
            .pin
            .as_ref()
            .map(|pin| format!("Pinned by {}", pin.author.name)),
        pinned_author: message.pin.as_ref().map(|pin| pin.author.clone()),
        pinned_own: message
            .pin
            .as_ref()
            .is_some_and(|pin| viewer.me == Some(pin.author.id.as_str())),
        reply_target: message
            .reply_to
            .as_ref()
            .filter(|reply| !viewer.blocked.contains(&reply.author.id))
            .map(|reply| (reply.id.clone(), reply.thread_root_id.clone())),
        reply_expanded: viewer.expanded_quotes.contains(&message.id),
        footer: None,
        reply: message.reply_to.as_ref().map(|reply| {
            if viewer.blocked.contains(&reply.author.id) {
                return Quote {
                    author: "Blocked message".to_owned(),
                    avatar: None,
                    text: None,
                    deleted: reply.deleted,
                    mentions: Vec::new(),
                    attachments: Vec::new(),
                    gif: None,
                    embeds: Vec::new(),
                };
            }
            let text = reply.full_text.as_deref().unwrap_or(&reply.text);
            let text = if !text.trim().is_empty() {
                text.to_owned()
            } else if reply.has_attachments {
                caper_client::model::attachments_label(&reply.attachments).to_owned()
            } else {
                "Message".to_owned()
            };
            Quote {
                author: reply.author.name.clone(),
                avatar: Some(author_avatar(&reply.author)),
                text: (!reply.deleted).then_some(text),
                deleted: reply.deleted,
                mentions: reply.mentions.clone(),
                attachments: if reply.deleted {
                    Vec::new()
                } else {
                    reply.attachments.clone()
                },
                gif: if reply.deleted {
                    None
                } else {
                    reply.gif.clone()
                },
                embeds: if reply.deleted {
                    Vec::new()
                } else {
                    reply.embeds.clone()
                },
            }
        }),
        reactions: if deleted {
            Vec::new()
        } else {
            viewer
                .reactions
                .projected(&message.reactions, &message.id, viewer.reactor())
                .into_iter()
                .filter(|reaction| !reaction.author_ids.is_empty())
                .map(|reaction| Chip {
                    mine: viewer
                        .reactor()
                        .is_some_and(|me| reaction.author_ids.iter().any(|id| id == me)),
                    count: reaction.author_ids.len(),
                    summary: caper_client::reactions::reactor_summary(
                        viewer.reactors.get(&message.id),
                        &reaction,
                        viewer.reactor(),
                    ),
                    ready: viewer
                        .images
                        .custom_emoji_ready(caper_client::custom_emoji::of(&reaction).as_ref()),
                    custom: caper_client::custom_emoji::of(&reaction),
                    emoji: reaction.emoji,
                })
                .collect()
        },
        reaction_error: viewer.reactions.error(&message.id).map(str::to_owned),
        replies: message
            .thread
            .as_ref()
            // A broadcast reply's channel copy carries its root's summary.
            .filter(|thread| {
                !viewer.in_thread && message.thread_root_id.is_none() && thread.reply_count > 0
            })
            .map(|thread| {
                let count = match thread.reply_count {
                    1 => "1 reply".to_owned(),
                    count => format!("{count} replies"),
                };
                // As desktop: "3 replies ● Unread View thread".
                let unread = if viewer.thread_unread.contains_key(&message.id) {
                    "  <span foreground=\"#e4c76a\">● Unread</span>"
                } else {
                    ""
                };
                let theme = crate::settings::active_theme();
                let muted = &theme.text.muted;
                format!("<b>{count}</b>{unread}  <span foreground=\"{muted}\">View thread</span>")
            }),
        thread_participants: message
            .thread
            .as_ref()
            .filter(|thread| {
                !viewer.in_thread && message.thread_root_id.is_none() && thread.reply_count > 0
            })
            .map(|thread| {
                thread
                    .participants
                    .iter()
                    .take(3)
                    .map(author_avatar)
                    .collect()
            })
            .unwrap_or_default(),
        broadcast: !viewer.in_thread && message.broadcast && message.thread_root_id.is_some(),
        // As desktop: a pinned row keeps its pin wash instead.
        focused: None,
        unread: false,
        beginning: false,
        mentioned: !deleted
            && message.pin.is_none()
            && !replies_to_me
            && caper_client::mentions::mentions_me(
                &message.content.mentions,
                &message.author.id,
                viewer.me,
            ),
        replied: !deleted && message.pin.is_none() && replies_to_me,
        editing: !deleted && viewer.editing_id == Some(message.id.as_str()),
        team_notice: !deleted && caper_client::mentions::notifies_team(&message.content.mentions),
        content: if deleted {
            crate::content::Content::default()
        } else {
            crate::content::Content {
                scope: Some(format!("{}:{}", viewer.surface, message.id)),
                attachments: message
                    .content
                    .attachments
                    .iter()
                    .map(|attachment| {
                        (
                            viewer.images.media.resolve(attachment),
                            attachment.spoiler
                                && !viewer
                                    .revealed
                                    .get(&format!("{}:{}", viewer.surface, message.id))
                                    .is_some_and(|ids| ids.contains(&attachment.id)),
                        )
                    })
                    .collect(),
                embeds: if message.content.suppress_embeds {
                    Vec::new()
                } else {
                    message.content.embeds.clone()
                },
                gif: message.content.gif.clone(),
            }
        },
        offers: Offers {
            act,
            mine: act && viewer.author == Some(message.author.id.as_str()),
            react: act && viewer.bits & permissions::ADD_REACTIONS != 0,
            pin: act && viewer.bits & permissions::PIN_MESSAGES != 0,
            moderate: act && viewer.bits & permissions::MANAGE_MESSAGES != 0,
            pinned: message.pin.is_some(),
            thread: act && !viewer.in_thread && message.thread_root_id.is_none(),
        },
        blocked_run: None,
        join: is_join.then(|| JoinLine::new(message.author.clone(), viewer.images)),
        blocked,
        arriving: false,
        call,
        forward: message
            .forward
            .as_ref()
            .filter(|_| !deleted)
            .map(|forward| {
                let original = forward.message.as_ref().map(|original| {
                    let mut shown = Original::new(
                        original,
                        viewer.images,
                        viewer.revealed,
                        format!("{}:forward:{}", viewer.surface, message.id),
                        true,
                    );
                    shown.markup.quiet();
                    shown
                });
                (forward.label(), original)
            }),
        links: linked(message)
            .into_iter()
            .filter_map(|(_, id)| {
                Some(match viewer.link_cards.card(&id)? {
                    None => LinkCard::Unavailable,
                    Some(source) => LinkCard::new(
                        source,
                        viewer.images,
                        viewer.revealed,
                        format!("{}:link:{}:{id}", viewer.surface, message.id),
                    ),
                })
            })
            .collect(),
    }
}

/// What a row's controls ask for.
pub enum Action {
    /// Add (`active`) or remove your reaction.
    React {
        id: String,
        emoji: String,
        active: bool,
    },
    /// The full reaction picker, anchored to `anchor`.
    Pick {
        id: String,
        anchor: gtk::Widget,
    },
    /// Send your failed reaction again.
    RetryReaction(String),
    /// Drop your failed reaction and its error.
    DismissReaction(String),
    /// The reply quote: jump to the quoted message (in its thread).
    Quote {
        id: String,
        root: Option<String>,
    },
    /// Show more or less of a reply quote.
    ExpandQuote(String),
    /// "(edited)": the message's retained versions.
    History(String),
    /// A chip is hovered: load who reacted to this message.
    LoadReactors(String),
    Reply(String),
    Thread(String),
    /// A thread button or summary is hovered/focused: preload its replies.
    PrefetchThread(String),
    /// Edit, delete and pin, anchored to `anchor`, or at a right click's
    /// point in it with the body's selected text.
    Menu {
        id: String,
        anchor: gtk::Widget,
        at: Option<(f64, f64)>,
        selected: Option<String>,
    },
    /// Show or re-hide this attachment only at its originating message/presentation.
    Reveal {
        scope: String,
        id: String,
        revealed: bool,
    },
    /// Show these images in the viewer, starting at the index.
    View(Vec<caper_client::model::Attachment>, usize, Option<String>),
    /// Open the full file in the browser or the system's player.
    Open(caper_client::model::Attachment),
    /// An image's own menu (Copy image, Copy image link, Open image in
    /// browser), anchored to its tile.
    ImageMenu {
        attachment: caper_client::model::Attachment,
        anchor: gtk::Widget,
    },
    /// Open an http(s) link.
    OpenUrl(String),
    /// A link preview's player: Caper's `play` page in the web player, or
    /// `fallback` in the browser when it cannot play here.
    PlayEmbed {
        play: String,
        provider: String,
        size: (i32, i32),
        fallback: String,
    },
    /// Show or hide a run of blocked messages.
    ToggleBlocked(String),
    /// Open the forwarded conversation behind this forward.
    ViewForward(String),
    /// Jump to message on a message link's card.
    OpenMessageLink {
        channel: String,
        message: String,
    },
    /// A person's profile card, from an author or a mention pill.
    Profile {
        id: String,
        /// The message's author, when the click was on it.
        author: Option<Author>,
        anchor: gtk::Widget,
    },
}

pub type Handler = Rc<dyn Fn(Action)>;

/// A message body's links: a mention pill opens the person's profile card
/// beside its label; other links open as GTK opens them.
fn profile_link(handler: &Handler) -> impl Fn(&gtk::Label, &str) -> glib::Propagation + 'static {
    let handler = handler.clone();
    move |label, uri| {
        if let Some(id) = uri.strip_prefix(crate::markup::PERSON) {
            handler(Action::Profile {
                id: id.to_owned(),
                author: None,
                anchor: label.clone().upcast(),
            });
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }
}

/// One recycled row's widgets and the row it shows.
struct Widgets {
    root: gtk::Box,
    /// Draws the string from a reply's avatar up to its quote.
    connector: gtk::DrawingArea,
    /// The shown reply's hanging string (`caper_client::rope`).
    swing: Rc<RefCell<Swing>>,
    /// A jump's fading highlight under the message.
    flash: Rc<Flash>,
    day: gtk::Label,
    /// The day's centered label between two rules.
    day_row: gtk::Box,
    unread: gtk::Box,
    beginning: gtk::Label,
    /// The quote card: its avatar, author and "View original" heading, its
    /// text, and Show more/less.
    reply: gtk::Box,
    /// `Row::footer`.
    footer: gtk::Label,
    quote_heading: gtk::Box,
    quote_avatar: AvatarView,
    quote_author: gtk::Label,
    quote_view: gtk::Label,
    quote_text: gtk::Label,
    quote_shelf: gtk::Box,
    quote_more: gtk::Button,
    avatar: AvatarView,
    /// A grouped row's time in the avatar's column ("9:42"), shown on
    /// hover as web and the egui desktop.
    gutter_time: gtk::Label,
    header: gtk::Box,
    author: gtk::Label,
    /// The ADMIN badge after a feedback team member's name, as web.
    admin: gtk::Label,
    time: gtk::Label,
    /// "(edited)" in the header, and a grouped row's inline marker: both
    /// open the message's history.
    edited: gtk::Button,
    edited_inline: gtk::Button,
    pinned: gtk::Label,
    body: crate::markup::View,
    content: gtk::Box,
    forward: gtk::Box,
    links: gtk::Box,
    notice: gtk::Label,
    card: gtk::Overlay,
    reactions: gtk::Box,
    reaction_error: gtk::Box,
    reaction_error_label: gtk::Label,
    retry_reaction: gtk::Button,
    dismiss_reaction: gtk::Button,
    replies: gtk::Button,
    replies_avatars: [AvatarView; 3],
    replies_label: gtk::Label,
    thread_context: gtk::Button,
    /// Holds the toolbar: hover shows it, `offers` hides it.
    tools: gtk::Box,
    /// Built when the pointer or keyboard focus first enters the row.
    toolbar: RefCell<Option<Toolbar>>,
    /// The blocked run notice and its Show/Hide.
    blocked: gtk::Box,
    blocked_label: gtk::Label,
    blocked_toggle: gtk::Button,
    /// A join line inside `card`: its icon (overlay in the avatar column),
    /// the newcomer's picture, name link, time and pin label.
    join: gtk::Box,
    join_icon: gtk::Box,
    join_face: AvatarView,
    join_text: gtk::Label,
    join_time: gtk::Label,
    join_pinned: gtk::Label,
    /// A call record's line, in place of `card`: its phone, sentence and
    /// time.
    call: gtk::Box,
    call_icon: gtk::Box,
    call_text: gtk::Label,
    call_time: gtk::Label,
    root_classes: RefCell<Vec<&'static str>>,
    row: RefCell<Option<Rc<Row>>>,
}

/// A row's hover toolbar. It is about a quarter of a row's widgets, and GTK
/// 4.8 lays out every row a page of history adds in one frame, so a row
/// builds it only when the pointer or keyboard focus first enters it; Tab
/// still walks into it, as on web.
struct Toolbar {
    /// Web's "Actions for {author}'s message" group, renamed in `dress`; its
    /// widget name is the author it was last named for.
    group: gtk::Box,
    /// The quick reactions it was built with.
    quick: Vec<String>,
    /// The quick reactions and Add reaction, hidden without Add reactions.
    reacting: Vec<gtk::Button>,
    thread: gtk::Button,
    reply: gtk::Button,
    more: gtk::Button,
}

/// The toolbar as an accessible group named `name`.
fn group(name: &str) -> gtk::Box {
    let xml = format!(
        "<interface><object class=\"GtkBox\" id=\"widget\"><property name=\"accessible-role\">group</property><accessibility><property name=\"label\">{}</property></accessibility></object></interface>",
        glib::markup_escape_text(name)
    );
    let group: gtk::Box = gtk::Builder::from_string(&xml)
        .object("widget")
        .expect("a GTK box");
    group.add_css_class("tools");
    group
}

/// A row's fixed tooltip, Caper's tip (`hover::set`) without a GTK
/// tooltip. GTK 4.8's `set_tooltip_text` also sets an accessible
/// description, and doing that for every row's controls cost more than
/// building the rest of the row. These controls already carry the same
/// text as their name.
fn tooltip(widget: &impl IsA<gtk::Widget>, text: &str) {
    crate::hover::set(widget, text);
}

/// Sets a time's tooltip, its full date, only when it changes: GTK answers
/// each `set_tooltip_text` on a shown widget by looking up the pointer
/// (`gtk_tooltip_trigger_tooltip_query`), an X11 round trip, and a page of
/// history binds dozens of rows at once. Screen readers hear the tooltip
/// text as the time's description, so it stays a real tooltip.
fn time_tip(label: &gtk::Label, full_time: &str) {
    let tip = Some(full_time).filter(|tip| !tip.is_empty());
    if label.tooltip_text().as_deref() != tip {
        label.set_tooltip_text(tip);
    }
}

fn tool(images: &Images, icon: Icon, label: &str) -> gtk::Button {
    let button = crate::app::named::<gtk::Button>("GtkButton", label);
    let theme = crate::settings::active_theme();
    // At its own size: a filled 28px button would scale it up.
    let image = images.icon_image(icon, &theme.text.muted, 16);
    image.set_halign(gtk::Align::Center);
    image.set_valign(gtk::Align::Center);
    button.set_child(Some(&image));
    tooltip(&button, label);
    button.add_css_class("flat");
    button.add_css_class("tool");
    button
}

/// Recycled message row widgets: each list item builds its widgets once and
/// fills them whenever it is bound to another row.
///
fn reset_widgets(widgets: &Widgets) {
    for container in [
        &widgets.content,
        &widgets.forward,
        &widgets.links,
        &widgets.reactions,
        &widgets.quote_shelf,
    ] {
        while let Some(child) = container.first_child() {
            crate::animate::stop_subtree(&child);
            container.remove(&child);
        }
    }
    widgets.avatar.clear();
    widgets.quote_avatar.clear();
    widgets.join_face.clear();
    for face in &widgets.replies_avatars {
        face.clear();
    }
    *widgets.row.borrow_mut() = None;
}

/// GTK 4.8 gives every row a page of history brings into range a new list
/// item, all in the frame that page lands in (about 1 ms each). So torn-down
/// rows' widgets are kept for new items, and idle time builds `spare` ahead.
pub fn factory(images: Rc<Images>, handler: Handler, spare: usize) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let pool: Rc<RefCell<Vec<Rc<Widgets>>>> = Rc::default();
    let live: Rc<RefCell<HashMap<gtk::ListItem, Rc<Widgets>>>> = Rc::default();
    let filling = Rc::new(std::cell::Cell::new(false));
    let refill = {
        let (pool, images, handler) = (pool.clone(), images.clone(), handler.clone());
        move || {
            if filling.get() || pool.borrow().len() >= spare {
                return;
            }
            filling.set(true);
            let (pool, images, handler, filling) = (
                pool.clone(),
                images.clone(),
                handler.clone(),
                filling.clone(),
            );
            // One row per pass, after anything else waiting, frames included.
            glib::idle_add_local_full(glib::Priority::LOW, move || {
                let widgets = Rc::new(build_widgets());
                connect(&widgets, &images, &handler);
                pool.borrow_mut().push(widgets);
                if pool.borrow().len() < spare {
                    return glib::ControlFlow::Continue;
                }
                filling.set(false);
                glib::ControlFlow::Break
            });
        }
    };
    refill();
    let setup_live = live.clone();
    let setup_pool = pool.clone();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        item.set_activatable(false);
        item.set_selectable(false);
        let spare = setup_pool.borrow_mut().pop();
        let widgets = spare.unwrap_or_else(|| {
            let widgets = Rc::new(build_widgets());
            connect(&widgets, &images, &handler);
            widgets
        });
        item.set_child(Some(&widgets.root));
        setup_live
            .borrow_mut()
            .insert(item.clone(), widgets.clone());
        refill();
        // GTK 4.12 names list rows; 4.8 has no such property, and the row's
        // labels carry the same text there. The description lists the
        // toolbar, which a row builds once focus or the pointer enters it.
        let labelled = item.find_property("accessible-label").is_some();
        if item.find_property("accessible-description").is_some() {
            item.set_property(
                "accessible-description",
                "Press Tab for reactions, Reply in thread, Reply and Message actions",
            );
        }
        let (images, handler) = (images.clone(), handler.clone());
        item.connect_item_notify(move |item| {
            if let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                let row = object.borrow::<Rc<Row>>().clone();
                if labelled {
                    item.set_property("accessible-label", row.accessible_label());
                }
                fill(&widgets, &images, &row, &handler);
                *widgets.row.borrow_mut() = Some(row);
            } else {
                reset_widgets(&widgets);
            }
        });
    });
    // Twice the spares at most: a cleared list hands back every row it had.
    // The row is found by its item: GTK has already taken the child off the
    // item when it asks for the teardown.
    factory.connect_teardown(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        item.set_child(None::<&gtk::Widget>);
        if let Some(widgets) = live.borrow_mut().remove(item) {
            reset_widgets(&widgets);
            if pool.borrow().len() < spare * 2 {
                pool.borrow_mut().push(widgets);
            }
        }
    });
    factory
}

/// One row outside a list (Pins): its widgets live as long as this does.
pub struct Standalone(Rc<Widgets>);

impl Standalone {
    pub fn new(images: &Rc<Images>, row: &Row, handler: &Handler) -> Self {
        let widgets = Rc::new(build_widgets());
        connect(&widgets, images, handler);
        fill(&widgets, images, row, handler);
        *widgets.row.borrow_mut() = Some(Rc::new(row.clone()));
        Self(widgets)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }
}

fn build_widgets() -> Widgets {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // As desktop: the date centered between two rules.
    let day = gtk::Label::builder().css_classes(["day"]).build();
    let day_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    day_row.add_css_class("day-row");
    for (index, _) in [(), ()].iter().enumerate() {
        let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
        rule.set_hexpand(true);
        rule.set_valign(gtk::Align::Center);
        day_row.append(&rule);
        if index == 0 {
            day_row.append(&day);
        }
    }
    let reply = gtk::Box::new(gtk::Orientation::Vertical, 2);
    reply.add_css_class("quote");
    let quote_heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tooltip(&quote_heading, "View original message");
    let quote_avatar = AvatarView::new(16, false);
    quote_heading.append(&quote_avatar.root);
    let quote_author = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["quote-author"])
        .build();
    quote_heading.append(&quote_author);
    let quote_view = gtk::Label::builder()
        .label("View original")
        .hexpand(true)
        .xalign(1.0)
        .css_classes(["quote-view"])
        .build();
    quote_heading.append(&quote_view);
    reply.append(&quote_heading);
    let quote_text = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .css_classes(["quote-text"])
        .build();
    reply.append(&quote_text);
    let quote_shelf = gtk::Box::new(gtk::Orientation::Vertical, 0);
    quote_shelf.set_visible(false);
    reply.append(&quote_shelf);
    // A terracotta rule with "New messages" at its end.
    let unread = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    unread.add_css_class("new-messages");
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.set_hexpand(true);
    rule.set_valign(gtk::Align::Center);
    unread.append(&rule);
    unread.append(&gtk::Label::new(Some("New messages")));
    unread.set_visible(false);
    let beginning = gtk::Label::builder()
        .label("Beginning of conversation")
        .css_classes(["history-start"])
        .visible(false)
        .build();
    // As desktop: a 34px avatar, 10px from the text. The avatar overlays
    // the text's margin rather than sitting beside it in a horizontal box:
    // GTK 4.8 measures a horizontal box's wrapping text by searching its
    // width for each height, which made every new page of rows stall.
    let avatar = AvatarView::new(34, false);
    // Screen readers already hear the time in the row's name.
    let gutter_time = gtk::Label::builder()
        .xalign(1.0)
        .width_request(34)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .css_classes(["grouped-time"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
    content.set_hexpand(true);
    content.set_margin_start(44);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let label = |class: &str| {
        gtk::Label::builder()
            .xalign(0.0)
            .css_classes([class])
            .build()
    };
    let author = label("author");
    // A long name gives way to the time, which stays beside it in a narrow
    // pane instead of being pushed past the edge (the row keeps the full
    // name for screen readers).
    author.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let time = label("time");
    let marker = || {
        let button: gtk::Button = crate::app::named("GtkButton", "Message history");
        crate::app::show_text(&button, "(edited)");
        tooltip(&button, "Message history");
        button.add_css_class("flat");
        button.add_css_class("edited");
        button
    };
    let edited = marker();
    let edited_inline = marker();
    edited_inline.set_halign(gtk::Align::Start);
    let pinned = label("pinned");
    let admin = label("admin-badge");
    admin.set_label("ADMIN");
    admin.set_valign(gtk::Align::Center);
    admin.set_visible(false);
    let body = crate::markup::View::default();
    let notice = label("notice");
    notice.set_label(caper_client::mentions::FEEDBACK_NOTICE);
    let reactions = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    reactions.add_css_class("reactions");
    let reaction_error = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    reaction_error.add_css_class("reaction-error");
    // As web's `role="alert"`, and its button's words.
    let reaction_error_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["error"])
        .accessible_role(gtk::AccessibleRole::Alert)
        .build();
    let retry_reaction = gtk::Button::with_label("Retry reaction");
    let dismiss_reaction = gtk::Button::with_label("Dismiss");
    for button in [&retry_reaction, &dismiss_reaction] {
        button.add_css_class("flat");
        button.add_css_class("inline");
    }
    reaction_error.append(&reaction_error_label);
    reaction_error.append(&retry_reaction);
    reaction_error.append(&dismiss_reaction);
    let thread_context: gtk::Button =
        crate::app::named("GtkButton", "Replied to a thread · View thread");
    thread_context.set_label("Replied to a thread · View thread");
    thread_context.add_css_class("flat");
    thread_context.add_css_class("thread-context");
    thread_context.set_halign(gtk::Align::Start);
    thread_context.set_visible(false);
    let replies = gtk::Button::new();
    let replies_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let replies_faces = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let replies_avatars = [
        AvatarView::new(20, false),
        AvatarView::new(20, false),
        AvatarView::new(20, false),
    ];
    for face in &replies_avatars {
        face.root.set_visible(false);
        replies_faces.append(&face.root);
    }
    let replies_label = gtk::Label::new(None);
    replies_box.append(&replies_faces);
    replies_box.append(&replies_label);
    replies.set_child(Some(&replies_box));
    replies.add_css_class("flat");
    replies.add_css_class("replies");
    replies.set_halign(gtk::Align::Start);
    // As web: the icon centred in the avatars' 34px column, the newcomer's
    // picture where message text starts (10px on), the sentence 10px after it,
    // all inside `card` so hover tools, reactions, replies and pins share it.
    let join = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    join.add_css_class("join-line");
    join.set_visible(false);
    let join_icon = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    join_icon.set_size_request(34, JOIN_FACE);
    join_icon.set_halign(gtk::Align::Start);
    join_icon.set_valign(gtk::Align::Start);
    join_icon.set_can_target(false);
    join_icon.set_visible(false);
    let join_face = AvatarView::new(JOIN_FACE, false);
    join_face.root.add_css_class("join-face");
    join_face.root.set_valign(gtk::Align::Start);
    join_face.root.set_can_target(false);
    let join_text = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .valign(gtk::Align::Start)
        .css_classes(["join-text"])
        .build();
    let join_time = gtk::Label::builder()
        .css_classes(["time"])
        .valign(gtk::Align::Start)
        .build();
    let join_pinned = label("pinned");
    join_pinned.set_valign(gtk::Align::Start);
    join_pinned.set_visible(false);
    join.append(&join_face.root);
    join.append(&join_text);
    join.append(&join_time);
    join.append(&join_pinned);
    header.append(&author);
    header.append(&admin);
    header.append(&time);
    header.append(&edited);
    header.append(&pinned);
    content.append(&join);
    content.append(&header);
    let extra = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&body.root);
    content.append(&edited_inline);
    content.append(&extra);
    let forward = gtk::Box::new(gtk::Orientation::Vertical, 4);
    forward.add_css_class("forward-card");
    content.append(&forward);
    let links = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&links);
    content.append(&notice);
    content.append(&reactions);
    content.append(&reaction_error);
    content.append(&replies);

    let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    slot.set_halign(gtk::Align::End);
    slot.set_valign(gtk::Align::Start);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&content));
    overlay.add_overlay(&avatar.root);
    overlay.add_overlay(&gutter_time);
    overlay.add_overlay(&join_icon);
    overlay.add_overlay(&slot);
    let blocked = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    blocked.add_css_class("blocked-run");
    let blocked_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["muted", "small"])
        .build();
    let blocked_toggle = gtk::Button::with_label("Show");
    blocked_toggle.add_css_class("flat");
    blocked_toggle.add_css_class("inline");
    blocked.append(&blocked_label);
    blocked.append(&blocked_toggle);
    root.append(&beginning);
    root.append(&blocked);
    root.append(&day_row);
    root.append(&unread);
    // The message itself, below any day rule or divider: what a mention or
    // focus wash covers, edge to edge as desktop.
    let message = gtk::Box::new(gtk::Orientation::Vertical, 0);
    message.add_css_class("body");
    // The quote and the message under one layer that draws the reply's
    // connector between them, as egui, web and Android do.
    let connector = gtk::DrawingArea::new();
    connector.set_can_target(false);
    connector.set_visible(false);
    let swing = Rc::new(RefCell::new(Swing::default()));
    // A jump's highlight lies under the message, below its own wash, hover
    // and text; the message sizes the layer.
    let flash = Flash::new();
    let layered = gtk::Overlay::new();
    layered.set_child(Some(&flash.layer));
    layered.add_overlay(&message);
    layered.set_measure_overlay(&message, true);
    layered.add_overlay(&connector);
    message.append(&reply);
    let quote_more = gtk::Button::with_label("Show more");
    quote_more.add_css_class("flat");
    quote_more.add_css_class("quote-more");
    quote_more.set_halign(gtk::Align::Start);
    quote_more.set_visible(false);
    reply.append(&quote_more);
    message.append(&thread_context);
    message.append(&overlay);
    // The phone sits centred in the avatar's 34px column and the text
    // where message text starts, 10px on.
    let call = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    call.add_css_class("call-record");
    let call_icon = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    call_icon.set_width_request(34);
    call_icon.set_halign(gtk::Align::Start);
    call_icon.set_valign(gtk::Align::Center);
    let call_text = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build();
    let call_time = gtk::Label::builder().css_classes(["time"]).build();
    call.append(&call_icon);
    call.append(&call_text);
    call.append(&call_time);
    call.set_visible(false);
    message.append(&call);
    {
        let (area, quote, quote_avatar, avatar) = (
            connector.downgrade(),
            reply.clone(),
            quote_avatar.root.clone().upcast::<gtk::Widget>(),
            avatar.root.clone().upcast::<gtk::Widget>(),
        );
        let shown = swing.clone();
        connector.set_draw_func(move |_, cr, _, _| {
            if let Some(area) = area.upgrade() {
                draw_connector(&area, cr, &quote, &quote_avatar, &avatar, &shown);
            }
        });
    }
    follow_scrolling(&connector, &swing);
    root.append(&layered);
    let footer = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["thread-empty"])
        .visible(false)
        .build();
    root.append(&footer);
    Widgets {
        blocked,
        blocked_label,
        blocked_toggle,
        join,
        join_icon,
        join_face,
        join_text,
        join_time,
        join_pinned,
        call,
        call_icon,
        call_text,
        call_time,
        notice,
        card: overlay.clone(),
        root,
        day,
        day_row,
        unread,
        beginning,
        reply,
        connector,
        swing,
        flash,
        footer,
        quote_heading,
        quote_avatar,
        quote_author,
        quote_view,
        quote_text,
        quote_shelf,
        quote_more,
        avatar,
        gutter_time,
        header,
        author,
        admin,
        time,
        edited,
        edited_inline,
        pinned,
        body,
        content: extra,
        forward,
        links,
        reactions,
        reaction_error,
        reaction_error_label,
        retry_reaction,
        dismiss_reaction,
        replies,
        replies_avatars,
        replies_label,
        thread_context,
        tools: slot,
        toolbar: RefCell::new(None),
        root_classes: RefCell::new(vec!["message-row"]),
        row: RefCell::new(None),
    }
}

/// Builds `widgets`' toolbar if it has none yet, or none with the current
/// quick reactions, dressed for its row.
fn toolbar(widgets: &Rc<Widgets>, images: &Images, handler: &Handler) {
    let quick_reactions = QUICK_REACTIONS.with_borrow(Clone::clone);
    let current = widgets
        .toolbar
        .borrow()
        .as_ref()
        .map(|toolbar| toolbar.quick == quick_reactions);
    match current {
        Some(true) => {
            if let (Some(toolbar), Some(row)) = (
                widgets.toolbar.borrow().as_ref(),
                widgets.row.borrow().as_ref(),
            ) {
                dress(toolbar, row);
            }
            return;
        }
        Some(false) => {
            if let Some(stale) = widgets.toolbar.take() {
                widgets.tools.remove(&stale.group);
            }
        }
        None => {}
    }
    // Web's group, "Actions for {author}'s message" (named per message in
    // `dress`), so a screen reader hears whose tools these are.
    let tools = group("Message actions");
    let quick: Vec<gtk::Button> = quick_reactions
        .iter()
        .map(|emoji| {
            let button =
                crate::app::named::<gtk::Button>("GtkButton", &format!("React with {emoji}"));
            // A child label, not `set_label`, which would rename the button.
            button.set_child(Some(&gtk::Label::new(Some(emoji))));
            tooltip(&button, &format!("React with {emoji}"));
            button.add_css_class("flat");
            button.add_css_class("tool");
            button.add_css_class("quick");
            button.set_focus_on_click(false);
            tools.append(&button);
            button
        })
        .collect();
    let pick = tool(images, Icon::SmilePlus, "Add reaction");
    let reply = tool(images, Icon::Reply, "Reply");
    let thread = tool(images, Icon::Thread, "Reply in thread");
    let more = tool(images, Icon::More, "More actions");
    // Desktop's order: thread, reply, add reaction, more.
    for button in [&thread, &reply, &pick, &more] {
        // A click should not leave the toolbar pinned open by focus; keyboard
        // focus still reveals it through `:focus-within`.
        button.set_focus_on_click(false);
        tools.append(button);
    }
    for (button, emoji) in quick.iter().zip(quick_reactions.clone()) {
        let (weak, handler) = (Rc::downgrade(widgets), handler.clone());
        button.connect_clicked(move |_| {
            let Some(widgets) = weak.upgrade() else {
                return;
            };
            let row = widgets.row.borrow().clone();
            if let Some(row) = row {
                let mine = row
                    .reactions
                    .iter()
                    .any(|chip| chip.emoji == emoji && chip.mine);
                handler(Action::React {
                    id: row.id.clone(),
                    emoji: emoji.to_owned(),
                    active: !mine,
                });
            }
        });
    }
    let actions: [(&gtk::Button, Make); 4] = [
        (&pick, |id, anchor| Action::Pick { id, anchor }),
        (&reply, |id, _| Action::Reply(id)),
        (&thread, |id, _| Action::Thread(id)),
        (&more, |id, anchor| Action::Menu {
            id,
            anchor,
            at: None,
            selected: None,
        }),
    ];
    connect_actions(widgets, handler, &actions);
    connect_thread_prefetch(widgets, &thread, handler);
    widgets.tools.append(&tools);
    let reacting = quick.iter().chain([&pick]).cloned().collect();
    let toolbar = Toolbar {
        group: tools,
        quick: quick_reactions,
        reacting,
        thread,
        reply,
        more,
    };
    if let Some(row) = widgets.row.borrow().as_ref() {
        dress(&toolbar, row);
    }
    *widgets.toolbar.borrow_mut() = Some(toolbar);
}

type Make = fn(String, gtk::Widget) -> Action;

fn connect_thread_prefetch(widgets: &Rc<Widgets>, button: &gtk::Button, handler: &Handler) {
    let fire = {
        let (weak, handler) = (Rc::downgrade(widgets), handler.clone());
        Rc::new(move || {
            let id = weak
                .upgrade()
                .and_then(|widgets| widgets.row.borrow().as_ref().map(|row| row.id.clone()));
            if let Some(id) = id {
                handler(Action::PrefetchThread(id));
            }
        })
    };
    let motion = gtk::EventControllerMotion::new();
    let on_enter = fire.clone();
    motion.connect_enter(move |_, _, _| on_enter());
    button.add_controller(motion);

    let focus = gtk::EventControllerFocus::new();
    focus.connect_enter(move |_| fire());
    button.add_controller(focus);
}

/// Whether a right click on `widget` belongs to it: a link under the
/// pointer (GTK shows the hand there) or its own secondary click.
/// Shift+F10 or the Menu key: the keyboard's right click.
pub fn is_menu_key(key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType) -> bool {
    key == gtk::gdk::Key::Menu
        || (key == gtk::gdk::Key::F10 && modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK))
}

fn owns_menu(widget: &gtk::Widget) -> bool {
    if widget.is::<gtk::Label>()
        && widget.cursor().and_then(|cursor| cursor.name()).as_deref() == Some("pointer")
    {
        return true;
    }
    widget
        .observe_controllers()
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|object| object.downcast::<gtk::GestureClick>().ok())
        .any(|click| click.button() == gtk::gdk::BUTTON_SECONDARY)
}

/// Each button sends its action for the row it shows now.
fn connect_actions(widgets: &Rc<Widgets>, handler: &Handler, actions: &[(&gtk::Button, Make)]) {
    let id = |widgets: &Widgets| widgets.row.borrow().as_ref().map(|row| row.id.clone());
    for (button, make) in actions {
        let make = *make;
        let (weak, handler) = (Rc::downgrade(widgets), handler.clone());
        button.connect_clicked(move |button| {
            if let Some(id) = weak.upgrade().and_then(|widgets| id(&widgets)) {
                handler(make(id, button.clone().upcast()));
            }
        });
    }
}

fn connect(widgets: &Rc<Widgets>, images: &Rc<Images>, handler: &Handler) {
    let id = |widgets: &Widgets| widgets.row.borrow().as_ref().map(|row| row.id.clone());
    // The toolbar, on first hover or focus.
    let motion = gtk::EventControllerMotion::new();
    let focus = gtk::EventControllerFocus::new();
    for (controller, enter) in [
        (motion.upcast_ref::<gtk::EventController>(), "enter"),
        (focus.upcast_ref(), "enter"),
    ] {
        let (weak, images, handler) = (Rc::downgrade(widgets), images.clone(), handler.clone());
        controller.connect_local(enter, false, move |_| {
            if let Some(widgets) = weak.upgrade() {
                toolbar(&widgets, &images, &handler);
            }
            None
        });
    }
    widgets.root.add_controller(motion);
    widgets.root.add_controller(focus);
    // A right click opens the More menu at the pointer, as on the desktop,
    // except on a link or a widget with its own menu (an image tile).
    // Captured first so the body's own text menu stays closed.
    let secondary = gtk::GestureClick::new();
    secondary.set_button(gtk::gdk::BUTTON_SECONDARY);
    secondary.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, menu_handler) = (Rc::downgrade(widgets), handler.clone());
    secondary.connect_pressed(move |gesture, _, x, y| {
        let Some(widgets) = weak.upgrade() else {
            return;
        };
        let Some(id) = widgets
            .row
            .borrow()
            .as_ref()
            .filter(|row| row.offers.act)
            .map(|row| row.id.clone())
        else {
            return;
        };
        let root = widgets.root.upcast_ref::<gtk::Widget>();
        let target = root.pick(x, y, gtk::PickFlags::DEFAULT);
        // The author's uploaded picture is an image: its own menu (Copy
        // image, Copy image link, Open image in browser), as on the card.
        let avatar = widgets.avatar.root.upcast_ref::<gtk::Widget>();
        if target
            .as_ref()
            .is_some_and(|target| target == avatar || target.is_ancestor(avatar))
            && let Some(picture) = widgets.row.borrow().as_ref().and_then(|row| {
                let person = &row.person;
                caper_client::pictures::Source::new(&person.avatar_asset, &person.avatar_url)
                    .and_then(|source| {
                        caper_client::attachments::profile_picture(source, &person.name)
                    })
            })
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            menu_handler(Action::ImageMenu {
                attachment: picture,
                anchor: avatar.clone(),
            });
            return;
        }
        if let Some(target) = target
            && std::iter::successors(Some(target), gtk::Widget::parent)
                .take_while(|widget| widget != root)
                .any(|widget| owns_menu(&widget))
        {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let selected = widgets.body.selected();
        menu_handler(Action::Menu {
            id,
            anchor: root.clone(),
            at: Some((x, y)),
            selected: selected.filter(|text| !text.is_empty()),
        });
    });
    widgets.root.add_controller(secondary);
    // The keyboard's right click, as web's context menu event: Shift+F10 or
    // the Menu key anywhere in the row opens the same menu, except on a
    // widget with its own (an image tile). The list calls "row-keys.menu"
    // when the row itself has focus (`ui::List`).
    let (weak, menu_handler) = (Rc::downgrade(widgets), handler.clone());
    let open_menu = move || {
        let Some(widgets) = weak.upgrade() else {
            return false;
        };
        let Some(id) = widgets
            .row
            .borrow()
            .as_ref()
            .filter(|row| row.offers.act)
            .map(|row| row.id.clone())
        else {
            return false;
        };
        let root = widgets.root.upcast_ref::<gtk::Widget>();
        let focus = root.root().and_then(|window| window.focus());
        if std::iter::successors(focus, gtk::Widget::parent)
            .take_while(|widget| widget != root)
            .any(|widget| owns_menu(&widget))
        {
            return false;
        }
        let selected = widgets.body.selected();
        menu_handler(Action::Menu {
            id,
            anchor: root.clone(),
            at: None,
            selected: selected.filter(|text| !text.is_empty()),
        });
        true
    };
    let open_menu = Rc::new(open_menu);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let open = open_menu.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if is_menu_key(key, modifiers) && open() {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    widgets.root.add_controller(keys);
    let menu = gtk::gio::SimpleAction::new("menu", None);
    menu.connect_activate(move |_, _| {
        open_menu();
    });
    let group = gtk::gio::SimpleActionGroup::new();
    group.add_action(&menu);
    widgets.root.insert_action_group("row-keys", Some(&group));
    let actions: [(&gtk::Button, Make); 6] = [
        (&widgets.edited, |id, _| Action::History(id)),
        (&widgets.edited_inline, |id, _| Action::History(id)),
        (&widgets.thread_context, |id, _| Action::Thread(id)),
        (&widgets.retry_reaction, |id, _| Action::RetryReaction(id)),
        (&widgets.dismiss_reaction, |id, _| {
            Action::DismissReaction(id)
        }),
        (&widgets.replies, |id, _| Action::Thread(id)),
    ];
    connect_actions(widgets, handler, &actions);
    connect_thread_prefetch(widgets, &widgets.replies, handler);
    connect_thread_prefetch(widgets, &widgets.thread_context, handler);
    for target in [
        widgets.author.clone().upcast::<gtk::Widget>(),
        widgets.avatar.root.clone().upcast(),
    ] {
        let click = gtk::GestureClick::new();
        // Weak: the target owns this gesture, and holding it here would keep
        // it (and a discarded row's avatar) alive for good.
        let (weak, handler, anchor) = (Rc::downgrade(widgets), handler.clone(), target.downgrade());
        click.connect_released(move |_, _, _, _| {
            let person = weak
                .upgrade()
                .and_then(|widgets| widgets.row.borrow().as_ref().map(|row| row.person.clone()));
            if let (Some(person), Some(anchor)) =
                (person.filter(|person| !person.is_guest), anchor.upgrade())
            {
                handler(Action::Profile {
                    id: person.id.clone(),
                    author: Some(person),
                    anchor,
                });
            }
        });
        target.add_controller(click);
        target.set_cursor_from_name(Some("pointer"));
    }
    for target in [
        widgets.pinned.clone().upcast::<gtk::Widget>(),
        widgets.join_pinned.clone().upcast(),
    ] {
        let click = gtk::GestureClick::new();
        let (weak, handler, anchor) = (Rc::downgrade(widgets), handler.clone(), target.downgrade());
        click.connect_released(move |_, _, _, _| {
            let pinner = weak.upgrade().and_then(|widgets| {
                widgets
                    .row
                    .borrow()
                    .as_ref()
                    .and_then(|row| row.pinned_author.clone())
            });
            if let (Some(person), Some(anchor)) =
                (pinner.filter(|person| !person.is_guest), anchor.upgrade())
            {
                handler(Action::Profile {
                    id: person.id.clone(),
                    author: Some(person),
                    anchor,
                });
            }
        });
        target.add_controller(click);
        target.set_cursor_from_name(Some("pointer"));
    }
    widgets.body.connect_link(profile_link(handler));
    // The whole card opens the original, as on web and macOS; Show more
    // claims its own clicks.
    let click = gtk::GestureClick::new();
    let (weak, jump) = (Rc::downgrade(widgets), handler.clone());
    click.connect_released(move |_, _, _, _| {
        let target = weak
            .upgrade()
            .filter(|widgets| widgets.quote_heading.is_sensitive())
            .and_then(|widgets| widgets.row.borrow().as_ref()?.reply_target.clone());
        if let Some((id, root)) = target {
            jump(Action::Quote { id, root });
        }
    });
    widgets.reply.add_controller(click);
    // Under the pointer the card lifts and its string to the reply
    // brightens (`draw_connector`), so the link reads as one control.
    let motion = gtk::EventControllerMotion::new();
    let weak = Rc::downgrade(widgets);
    motion.connect_enter(move |_, _, _| {
        if let Some(widgets) = weak.upgrade()
            && widgets.quote_heading.is_sensitive()
        {
            widgets.reply.add_css_class("lit");
            widgets.connector.queue_draw();
        }
    });
    let weak = Rc::downgrade(widgets);
    motion.connect_leave(move |_| {
        if let Some(widgets) = weak.upgrade() {
            widgets.reply.remove_css_class("lit");
            widgets.connector.queue_draw();
        }
    });
    widgets.reply.add_controller(motion);
    let (weak, toggle) = (Rc::downgrade(widgets), handler.clone());
    widgets.quote_more.connect_clicked(move |_| {
        if let Some(id) = weak.upgrade().and_then(|widgets| id(&widgets)) {
            toggle(Action::ExpandQuote(id));
        }
    });
    // A join line: its icon under the avatars, and the name opening the
    // newcomer's profile card, as an author's name does.
    let icon = images.icon_image(Icon::UserPlus, "#77a659", 16);
    // Its 34x22 cell centres the 16px glyph.
    icon.set_size_request(34, JOIN_FACE);
    widgets.join_icon.append(&icon);
    let (weak, profile) = (Rc::downgrade(widgets), handler.clone());
    widgets.join_text.connect_activate_link(move |label, uri| {
        if uri != JOIN_LINK {
            return glib::Propagation::Proceed;
        }
        let person = weak.upgrade().and_then(|widgets| {
            let row = widgets.row.borrow();
            Some(row.as_ref()?.join.as_ref()?.person.clone())
        });
        if let Some(person) = person.filter(|person| !person.is_guest) {
            profile(Action::Profile {
                id: person.id.clone(),
                author: Some(person),
                anchor: label.clone().upcast(),
            });
        }
        glib::Propagation::Stop
    });
    let (weak, toggle) = (Rc::downgrade(widgets), handler.clone());
    widgets.blocked_toggle.connect_clicked(move |_| {
        let key = weak.upgrade().and_then(|widgets| {
            widgets
                .row
                .borrow()
                .as_ref()
                .and_then(|row| row.blocked_run.as_ref().map(|(key, _, _)| key.clone()))
        });
        if let Some(key) = key {
            toggle(Action::ToggleBlocked(key));
        }
    });
}

/// Drops the join line's parts so the icon, the picture, the first line of the
/// sentence and the time share one centre: the picture's unless the text's
/// first line is taller.
fn align_join(widgets: &Widgets) {
    let line = |label: &gtk::Label| label.create_pango_layout(Some("Ag")).pixel_size().1;
    let (text, time) = (line(&widgets.join_text), line(&widgets.join_time));
    let centre = JOIN_FACE.max(text) / 2;
    widgets.join_icon.set_margin_top(centre - JOIN_FACE / 2);
    widgets
        .join_face
        .root
        .set_margin_top(centre - JOIN_FACE / 2);
    widgets.join_text.set_margin_top(centre - text / 2);
    widgets.join_time.set_margin_top((centre - time / 2).max(0));
    widgets
        .join_pinned
        .set_margin_top((centre - time / 2).max(0));
}

/// The quote card, as desktop: a deleted original names its author and says
/// so; a blocked author's quote says only "Blocked message". Show more
/// appears once the text runs past three lines.
fn fill_quote(widgets: &Widgets, images: &Rc<Images>, row: &Row, handler: &Handler) {
    // A recycled row never saw the pointer leave its previous message.
    widgets.reply.remove_css_class("lit");
    {
        // A recycled row showing another reply gets that reply's thread.
        let mut swing = widgets.swing.borrow_mut();
        if swing.key != row.id {
            swing.key.clone_from(&row.id);
            swing.dangle = None;
        }
    }
    let Some(quote) = &row.reply else {
        widgets.reply.set_visible(false);
        widgets.connector.set_visible(false);
        return;
    };
    widgets.reply.set_visible(true);
    widgets.connector.set_visible(true);
    widgets.connector.queue_draw();
    widgets
        .quote_avatar
        .root
        .set_visible(quote.avatar.is_some());
    if let Some(avatar) = &quote.avatar {
        widgets.quote_avatar.set(images, avatar);
    }
    widgets.quote_author.set_label(&quote.author);
    // Only a quote with an original to show opens it.
    let opens = row.reply_target.is_some() && !quote.deleted;
    widgets.quote_view.set_visible(opens);
    widgets.quote_heading.set_sensitive(opens);
    widgets
        .reply
        .set_cursor_from_name(opens.then_some("pointer"));
    let text = match &quote.text {
        Some(text) => Some(text.as_str()),
        None if quote.deleted && quote.avatar.is_some() => Some("Original message was deleted."),
        None => None,
    };
    widgets.quote_text.set_visible(text.is_some());
    let mentions = &quote.mentions;
    let expanded = row.reply_expanded;
    // Skip parsing full markup when the collapsed branch below will immediately
    // overwrite `quote_text` with the truncated 3-paragraph preview.
    if expanded || quote.text.is_none() {
        let text = text.unwrap_or_default();
        widgets
            .quote_text
            .set_markup(&crate::markup::quiet_mentions(text, text.len(), mentions));
    }
    if quote.deleted {
        widgets.quote_text.add_css_class("deleted");
    } else {
        widgets.quote_text.remove_css_class("deleted");
    }
    while let Some(child) = widgets.quote_shelf.first_child() {
        widgets.quote_shelf.remove(&child);
    }
    if !quote.deleted
        && quote.avatar.is_some()
        && let Some(shelf) = crate::content::reply_shelf(
            images,
            &quote.attachments,
            quote.gif.as_ref(),
            &quote.embeds,
            None,
            Some(handler),
        )
    {
        widgets.quote_shelf.append(&shelf);
        widgets.quote_shelf.set_visible(true);
    } else {
        widgets.quote_shelf.set_visible(false);
    }
    // Underlined as desktop draws it; GTK 4.8 ignores CSS decoration here.
    if let Some(label) = widgets.quote_more.child().and_downcast::<gtk::Label>() {
        label.set_markup(if expanded {
            "<u>Show less</u>"
        } else {
            "<u>Show more</u>"
        });
    }
    widgets.quote_more.set_visible(expanded);
    let Some(full) = quote.text.clone().filter(|_| !expanded) else {
        return;
    };
    // Short single-line quotes cannot wrap past 3 lines even in narrow panes:
    // set markup once and skip scheduling a 60 Hz PangoLayout tick callback.
    if full.len() <= 40 && !full.contains('\n') {
        widgets
            .quote_text
            .set_markup(&crate::markup::quiet_mentions(&full, full.len(), mentions));
        return;
    }
    // As desktop, three rows at most. Pango limits lines per paragraph, so
    // the cut is measured here once the card has a width; until then it
    // shows the first three paragraphs.
    let start: String = full.split('\n').take(3).collect::<Vec<_>>().join("\n");
    let start = crate::markup::quiet_mentions(&full, start.len(), mentions);
    widgets.quote_text.set_markup(&start);
    let mentions = mentions.clone();
    // Weak: a row discarded before this runs would otherwise keep its label
    // and button alive through their own callback.
    let more = widgets.quote_more.downgrade();
    widgets.quote_text.add_tick_callback(move |label, _| {
        let Some(more) = more.upgrade() else {
            return glib::ControlFlow::Break;
        };
        // An unmapped or recycled row must not spin at 60 Hz waiting for width.
        if !label.is_mapped() || label.label() != start {
            return glib::ControlFlow::Break;
        }
        let width = label.width();
        if width <= 0 {
            return glib::ControlFlow::Continue;
        }
        let layout = label.create_pango_layout(Some(&full));
        layout.set_width(width * pango::SCALE);
        layout.set_wrap(pango::WrapMode::WordChar);
        let cut = (layout.line_count() > 3)
            .then(|| layout.line_readonly(2))
            .flatten()
            .and_then(|line| usize::try_from(line.start_index() + line.length()).ok());
        match cut {
            Some(end) => {
                let kept = full.get(..end).unwrap_or(&full).trim_end();
                let kept = crate::markup::quiet_mentions(&full, kept.len(), &mentions);
                label.set_markup(&format!("{kept}…"));
                more.set_visible(true);
            }
            None => label.set_markup(&crate::markup::quiet_mentions(&full, full.len(), &mentions)),
        }
        glib::ControlFlow::Break
    });
}

/// A call record's line: the DM call button's phone (live green while the
/// call goes on, danger red for a call you missed, else muted), the
/// sentence with the caller's name in the name style, then the time.
fn fill_call(widgets: &Widgets, images: &Images, call: &caper_client::calls::CallLine, time: &str) {
    use caper_client::calls::CallTone;
    let theme = crate::settings::active_theme();
    let color = match call.tone {
        CallTone::Live => theme.status.voice.as_str(),
        CallTone::Ended => theme.text.muted.as_str(),
        CallTone::Missed => theme.status.error_text.as_str(),
    };
    while let Some(child) = widgets.call_icon.first_child() {
        widgets.call_icon.remove(&child);
    }
    widgets
        .call_icon
        .append(&images.icon_image(Icon::Phone, color, 16));
    let muted = &theme.text.muted;
    widgets.call_text.set_markup(&format!(
        "<span foreground=\"{muted}\">{}</span><b>{}</b><span foreground=\"{muted}\">{}</span>",
        glib::markup_escape_text(&call.before),
        glib::markup_escape_text(&call.name),
        glib::markup_escape_text(&call.after),
    ));
    widgets.call_time.set_label(time);
}

/// A forwarded message's "Forwarded" label and live original card.
fn fill_forward(widgets: &Widgets, images: &Rc<Images>, row: &Row, handler: &Handler) {
    while let Some(child) = widgets.forward.first_child() {
        widgets.forward.remove(&child);
    }
    widgets.forward.set_visible(row.forward.is_some());
    if let Some((label, original)) = &row.forward {
        widgets.forward.append(
            &gtk::Label::builder()
                .label(label)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .xalign(0.0)
                .css_classes(["muted", "small"])
                .build(),
        );
        match original {
            Some(original) => {
                widgets
                    .forward
                    .append(&original.view(images, handler, Some(&row.id)))
            }
            None => widgets.forward.append(
                &gtk::Label::builder()
                    .label("Original conversation unavailable.")
                    .xalign(0.0)
                    .css_classes(["muted"])
                    .build(),
            ),
        }
    }
}

fn fill(widgets: &Widgets, images: &Rc<Images>, row: &Row, handler: &Handler) {
    let mut classes = vec!["message"];
    if row.grouped {
        classes.push("grouped");
    }
    if row.continued {
        classes.push("continued");
    }
    if row.pending {
        classes.push("pending");
    }
    if row.blocked {
        classes.push("blocked");
    }
    if row.join.is_some() {
        classes.push("join");
    }
    if row.call.is_some() {
        classes.push("call");
    }
    // Kept while it arrives: the same entrance continues through re-fills.
    // Kept while it arrives: the same entrance continues through re-fills.
    if row.arriving {
        classes.push("arriving");
    }
    // The wash. A jump's highlight lies under it (`Flash`).
    if row.blocked_run.is_none() {
        if row.editing {
            classes.push("editing");
        } else if row.pinned_own {
            classes.push("pin-wash-own");
        } else if row.pinned_by.is_some() {
            classes.push("pin-wash");
        } else if row.replied {
            classes.push("replied");
        } else if row.mentioned {
            classes.push("mentioned");
        }
    }
    // Nothing above the message: the wash reaches into the row's top padding.
    if !row.beginning && !row.unread && row.day.is_none() {
        classes.push("flush");
    }
    // The unread banner finds the divider's row by it (`app::unread_banner`).
    if row.unread {
        classes.push("unread-start");
    }
    if widgets
        .row
        .borrow()
        .as_ref()
        .is_some_and(|prev| prev.id == row.id)
        && widgets.root.has_css_class("menu-open")
    {
        classes.push("menu-open");
    }
    {
        let mut prev_classes = widgets.root_classes.borrow_mut();
        if *prev_classes != classes {
            widgets.root.set_css_classes(&classes);
            *prev_classes = classes;
        }
    }
    widgets
        .flash
        .show(row.focused.filter(|_| row.blocked_run.is_none()));
    widgets.beginning.set_visible(row.beginning);
    widgets.blocked.set_visible(row.blocked_run.is_some());
    widgets.join.set_visible(row.join.is_some());
    widgets.join_icon.set_visible(row.join.is_some());
    widgets.call.set_visible(row.call.is_some());
    widgets
        .card
        .set_visible(row.blocked_run.is_none() && row.call.is_none());
    if let Some(call) = &row.call {
        fill_call(widgets, images, call, &row.time);
    }
    if let Some((_, label, shown)) = &row.blocked_run {
        widgets.blocked_label.set_label(&format!("⊘ {label} —"));
        widgets
            .blocked_toggle
            .set_label(if *shown { "Hide" } else { "Show" });
        widgets.day_row.set_visible(false);
        widgets.reply.set_visible(false);
        widgets.quote_more.set_visible(false);
        return;
    }
    widgets.notice.set_visible(row.team_notice);
    widgets.unread.set_visible(row.unread);
    widgets.day_row.set_visible(row.day.is_some());
    widgets
        .day
        .set_label(row.day.as_deref().unwrap_or_default());
    fill_quote(widgets, images, row, handler);
    widgets.footer.set_visible(row.footer.is_some());
    widgets
        .footer
        .set_label(row.footer.as_deref().unwrap_or_default());
    let is_join = row.join.is_some();
    if let Some(join) = &row.join {
        widgets.join_text.set_markup(&join.markup);
        widgets.join_time.set_label(&row.time);
        time_tip(&widgets.join_time, &row.full_time);
        widgets.join_pinned.set_visible(row.pinned_by.is_some());
        widgets
            .join_pinned
            .set_label(row.pinned_by.as_deref().unwrap_or_default());
        widgets.join_face.set(images, &join.face.0);
        align_join(widgets);
    }
    widgets.header.set_visible(!row.grouped && !is_join);
    widgets.avatar.root.set_visible(!row.grouped && !is_join);
    widgets.gutter_time.set_visible(row.grouped && !is_join);
    if row.grouped && !is_join {
        // "Yesterday at 9:42 AM" → "9:42", as web's compact time: the clock
        // ends the header time.
        let short = row.time.split(' ').rev().nth(1).unwrap_or_default();
        widgets.gutter_time.set_label(short);
    }
    if !row.grouped && !is_join {
        widgets.avatar.set(images, &row.avatar);
    }
    widgets.author.set_label(&row.author);
    let want_clickable = !row.person.is_guest;
    if widgets.author.has_css_class("clickable") != want_clickable {
        if want_clickable {
            widgets.author.add_css_class("clickable");
            widgets.author.set_cursor_from_name(Some("pointer"));
            widgets.avatar.root.set_cursor_from_name(Some("pointer"));
        } else {
            widgets.author.remove_css_class("clickable");
            widgets.author.set_cursor_from_name(None);
            widgets.avatar.root.set_cursor_from_name(None);
        }
    }
    widgets
        .admin
        .set_visible(row.person.admin && !row.person.is_guest);
    widgets.time.set_label(&row.time);
    // As web: rest on either time for its full date. A grouped row's header,
    // and so its time, is hidden: neither hovered nor read out until shown.
    // The gutter's time is presentational (no description to keep), so it
    // takes Caper's tip directly (see `time_tip`).
    if row.grouped {
        crate::hover::set(&widgets.gutter_time, &row.full_time);
    } else {
        time_tip(&widgets.time, &row.full_time);
    }
    widgets.edited.set_visible(row.edited);
    widgets.edited_inline.set_visible(row.edited && row.grouped);
    widgets.pinned.set_visible(row.pinned_by.is_some());
    widgets
        .pinned
        .set_label(row.pinned_by.as_deref().unwrap_or_default());
    widgets.body.set(&row.markup);
    widgets.body.root.set_visible(!row.markup.is_empty());
    // The same message updated elsewhere (its arrival settling, a reaction,
    // a hover card's names) keeps its attachments, forward and link cards:
    // nothing is decoded again and a playing video carries on.
    let (same_content, same_forward, same_links) = widgets
        .row
        .borrow()
        .as_ref()
        .filter(|shown| shown.id == row.id)
        .map_or((false, false, false), |shown| {
            (
                shown.content == row.content,
                shown.forward == row.forward,
                shown.links == row.links,
            )
        });
    if !same_content {
        while let Some(child) = widgets.content.first_child() {
            widgets.content.remove(&child);
        }
        if let Some(view) = crate::content::view(images, &row.content, handler) {
            widgets.content.append(&view);
        }
        widgets.content.set_visible(!row.content.is_empty());
    }
    if !same_forward {
        fill_forward(widgets, images, row, handler);
    }
    if !same_links {
        while let Some(child) = widgets.links.first_child() {
            widgets.links.remove(&child);
        }
        widgets.links.set_visible(!row.links.is_empty());
        for card in &row.links {
            widgets.links.append(&card.view(images, handler));
        }
    }
    // Only the hover cards changed (names loaded): update them in place so
    // a card that is showing follows.
    let same_chips = widgets.row.borrow().as_ref().is_some_and(|shown| {
        shown.id == row.id
            && shown.offers.react == row.offers.react
            && shown.reactions.len() == row.reactions.len()
            && shown.reactions.iter().zip(&row.reactions).all(|(a, b)| {
                (&a.emoji, a.count, a.mine, &a.custom, a.ready)
                    == (&b.emoji, b.count, b.mine, &b.custom, b.ready)
            })
    });
    if same_chips {
        let mut child = widgets.reactions.first_child();
        for chip in &row.reactions {
            let Some(button) = child else { break };
            // Each set on a shown widget asks the display for the pointer.
            if button.tooltip_text().as_deref() != Some(chip.summary.as_str()) {
                button.set_tooltip_text(Some(&chip.summary));
            }
            child = button.next_sibling();
        }
    } else {
        while let Some(child) = widgets.reactions.first_child() {
            widgets.reactions.remove(&child);
        }
    }
    for chip in row.reactions.iter().filter(|_| !same_chips) {
        // Named as on web: "👍, 2 reactions, including you".
        let button: gtk::Button = crate::app::named(
            "GtkButton",
            &format!(
                "{}, {} {}{}",
                chip.label(),
                chip.count,
                if chip.count == 1 {
                    "reaction"
                } else {
                    "reactions"
                },
                if chip.mine { ", including you" } else { "" }
            ),
        );
        // Web's 18px emoji (a custom one at `CHIP_SIZE`) beside a 12px count.
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let size = if chip.custom.is_some() {
            caper_client::custom_emoji::CHIP_SIZE
        } else {
            18
        };
        content.append(&images.reaction_emoji(&chip.emoji, chip.custom.as_ref(), size, "13.5pt"));
        content.append(&gtk::Label::new(Some(&chip.count.to_string())));
        button.set_child(Some(&content));
        button.add_css_class("reaction");
        if chip.mine {
            button.add_css_class("mine");
        }
        // Taking your own reaction back is always allowed.
        button.set_sensitive(row.offers.react || row.offers.act && chip.mine);
        // Set while hidden: GTK looks up the pointer (an X11 round trip) for
        // a tooltip set on a shown widget, even one not in a window yet. The
        // text stays a tooltip, since screen readers hear it as the summary.
        button.set_visible(false);
        button.set_tooltip_text(Some(&chip.summary));
        button.set_visible(true);
        // GTK's tooltip, for its custom card (`hover`'s tips are text).
        button.add_css_class("rich-tip");
        // Discord-style: the emoji large, then who reacted. Hovering is
        // what loads the names.
        let (load, id, emoji, custom, pictures) = (
            handler.clone(),
            row.id.clone(),
            chip.emoji.clone(),
            chip.custom.clone(),
            images.clone(),
        );
        button.connect_query_tooltip(move |button, _, _, _, tooltip| {
            load(Action::LoadReactors(id.clone()));
            let card = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            card.add_css_class("reactor-card");
            let big = pictures.reaction_emoji(&emoji, custom.as_ref(), 36, "21pt");
            big.add_css_class("reactor-emoji");
            let summary = gtk::Label::new(button.tooltip_text().as_deref());
            summary.set_wrap(true);
            summary.set_max_width_chars(32);
            summary.set_xalign(0.0);
            card.append(&big);
            card.append(&summary);
            tooltip.set_custom(Some(&card));
            true
        });
        let (handler, id, emoji, active) = (
            handler.clone(),
            row.id.clone(),
            chip.emoji.clone(),
            !chip.mine,
        );
        button.connect_clicked(move |_| {
            handler(Action::React {
                id: id.clone(),
                emoji: emoji.clone(),
                active,
            })
        });
        widgets.reactions.append(&button);
    }
    // As web and the other clients: "Add reaction" ends the chips.
    if !same_chips && row.offers.react && !row.reactions.is_empty() {
        let add: gtk::Button = crate::app::named("GtkButton", "Add reaction");
        let theme = crate::settings::active_theme();
        add.set_child(Some(&images.icon_image(
            Icon::SmilePlus,
            &theme.text.muted,
            18,
        )));
        // Named "Add reaction" already, as the toolbar's buttons (`tooltip`).
        tooltip(&add, "Add reaction");
        add.add_css_class("reaction");
        add.add_css_class("reaction-add");
        let (handler, id) = (handler.clone(), row.id.clone());
        add.connect_clicked(move |add| {
            handler(Action::Pick {
                id: id.clone(),
                anchor: add.clone().upcast(),
            })
        });
        widgets.reactions.append(&add);
    }
    widgets.reactions.set_visible(!row.reactions.is_empty());
    widgets
        .reaction_error
        .set_visible(row.reaction_error.is_some());
    if let Some(error) = row.reaction_error.as_deref() {
        widgets.reaction_error_label.set_label(error);
    } else if !widgets.reaction_error_label.text().is_empty() {
        widgets.reaction_error_label.set_label("");
    }
    widgets.retry_reaction.set_visible(row.offers.act);
    widgets.replies.set_visible(row.replies.is_some());
    widgets.thread_context.set_visible(row.broadcast);
    if let Some(replies) = row.replies.as_deref() {
        widgets.replies_label.set_markup(replies);
    } else if !widgets.replies_label.text().is_empty() {
        widgets.replies_label.set_markup("");
    }
    for (idx, face) in widgets.replies_avatars.iter().enumerate() {
        if let Some(avatar) = row.thread_participants.get(idx) {
            face.root.set_visible(true);
            face.set(images, avatar);
        } else {
            face.root.set_visible(false);
            face.clear();
        }
    }
    widgets.tools.set_visible(row.offers.act);
    if let Some(toolbar) = widgets.toolbar.borrow().as_ref() {
        let engaged = widgets.root.has_css_class("active")
            || widgets
                .root
                .state_flags()
                .intersects(gtk::StateFlags::PRELIGHT | gtk::StateFlags::FOCUS_WITHIN);
        if engaged {
            dress(toolbar, row);
        }
    }
}

/// The toolbar for `row`: web's labels, renamed when the author changes
/// (rows are recycled; the group's widget name remembers whose they are),
/// and the actions it offers.
fn dress(toolbar: &Toolbar, row: &Row) {
    let author = &row.author;
    if toolbar.group.widget_name() != author.as_str() {
        toolbar.group.set_widget_name(author);
        for (widget, text) in [
            (
                toolbar.group.upcast_ref::<gtk::Widget>(),
                format!("Actions for {author}'s message"),
            ),
            (
                toolbar.thread.upcast_ref(),
                format!("Reply in thread to {author}"),
            ),
            (toolbar.reply.upcast_ref(), format!("Reply to {author}")),
            (
                toolbar.more.upcast_ref(),
                format!("Message actions for {author}"),
            ),
        ] {
            crate::app::rename(widget, &text);
        }
    }
    toolbar.thread.set_visible(row.offers.thread);
    toolbar.more.set_visible(row.offers.act);
    for button in &toolbar.reacting {
        button.set_visible(row.offers.react);
    }
}

/// How long a jump's highlight holds at full strength, then fades (µs).
const FLASH_HOLD: i64 = 1_000_000;
const FLASH_FADE: i64 = 4_000_000;

/// A jump's highlight `elapsed` µs after it began, 1 to 0: full for
/// `FLASH_HOLD`, then a quadratic ease-out, (1 − t)², over `FLASH_FADE` (web's
/// cubic-bezier(0.33, 0.67, 0.67, 1)). Without animations it stays full
/// until both have passed, then goes at once.
fn flash_strength(elapsed: i64, animate: bool) -> f64 {
    let t = (elapsed - FLASH_HOLD) as f64 / FLASH_FADE as f64;
    if t >= 1.0 {
        0.0
    } else if t <= 0.0 || !animate {
        1.0
    } else {
        (1.0 - t).powi(2)
    }
}

/// A jump's highlight under a row's message (`Row::focused`): web's 12%
/// accent and 3px edge (`.flash` in style.css) at `flash_strength`, as the
/// layer's opacity. Only the look fades: the row stays the jump's target.
struct Flash {
    layer: gtk::Box,
    /// When the jump it shows began (monotonic µs).
    start: std::cell::Cell<Option<i64>>,
    /// The wait for the fade (or, without animations, for the end).
    timer: RefCell<Option<glib::SourceId>>,
    /// The fade, frame by frame.
    tick: RefCell<Option<gtk::TickCallbackId>>,
}

impl Flash {
    fn new() -> Rc<Self> {
        let layer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layer.add_css_class("flash");
        layer.set_can_target(false);
        layer.set_opacity(0.0);
        Rc::new(Self {
            layer,
            start: Default::default(),
            timer: RefCell::default(),
            tick: RefCell::default(),
        })
    }

    /// Shows the jump that began at `start`, or none. The same jump carries
    /// on through re-fills; another one, even to the same message, restarts.
    fn show(self: &Rc<Self>, start: Option<i64>) {
        if self.start.replace(start) == start {
            return;
        }
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        let animate = crate::images::motion();
        let Some(start) = start else {
            self.layer.set_opacity(0.0);
            return;
        };
        let elapsed = glib::monotonic_time() - start;
        let strength = flash_strength(elapsed, animate);
        self.layer.set_opacity(strength);
        if strength == 0.0 {
            return;
        }
        let wait = if animate {
            FLASH_HOLD
        } else {
            FLASH_HOLD + FLASH_FADE
        } - elapsed;
        if wait <= 0 {
            self.fade(start);
            return;
        }
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(
            std::time::Duration::from_micros(wait as u64),
            move || {
                let Some(flash) = weak.upgrade() else {
                    return;
                };
                // It has run: nothing to remove any more.
                flash.timer.take();
                if animate {
                    flash.fade(start);
                } else {
                    flash.layer.set_opacity(0.0);
                }
            },
        );
        *self.timer.borrow_mut() = Some(timer);
    }

    fn fade(self: &Rc<Self>, start: i64) {
        let weak = Rc::downgrade(self);
        let tick = self.layer.add_tick_callback(move |layer, clock| {
            let strength = flash_strength(clock.frame_time() - start, true);
            layer.set_opacity(strength);
            if strength > 0.0 {
                return glib::ControlFlow::Continue;
            }
            if let Some(flash) = weak.upgrade() {
                flash.tick.take();
            }
            glib::ControlFlow::Break
        });
        *self.tick.borrow_mut() = Some(tick);
    }
}

/// One recycled row's reply string: the reply it shows (by message id), its
/// hanging thread once drawn, and the frame clock driving it while it swings.
#[derive(Default)]
struct Swing {
    key: String,
    dangle: Option<Dangle>,
    last: Option<Instant>,
    ticking: bool,
    scrolling: Option<(gtk::Adjustment, glib::SignalHandlerId)>,
}

/// While the row is on screen, scrolling its list swings its string: each
/// frame feeds the row's height on screen to the thread until it hangs still.
fn follow_scrolling(area: &gtk::DrawingArea, swing: &Rc<RefCell<Swing>>) {
    let shown = swing.clone();
    area.connect_map(move |area| {
        let Some(scroller) = area
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_then(|w| w.downcast::<gtk::ScrolledWindow>().ok())
        else {
            return;
        };
        let adjustment = scroller.vadjustment();
        let (weak, swing) = (area.downgrade(), shown.clone());
        let id = adjustment.connect_value_changed(move |_| {
            if let Some(area) = weak.upgrade() {
                start_swinging(&area, &swing);
            }
        });
        if let Some((old, id)) = shown.borrow_mut().scrolling.replace((adjustment, id)) {
            old.disconnect(id);
        }
    });
    let shown = swing.clone();
    area.connect_unmap(move |_| {
        let mut swing = shown.borrow_mut();
        if let Some((adjustment, id)) = swing.scrolling.take() {
            adjustment.disconnect(id);
        }
        if let Some(dangle) = &mut swing.dangle {
            dangle.rest();
        }
        swing.last = None;
    });
}

fn start_swinging(area: &gtk::DrawingArea, swing: &Rc<RefCell<Swing>>) {
    {
        let mut s = swing.borrow_mut();
        if s.ticking || s.dangle.is_none() {
            return;
        }
        s.ticking = true;
        s.last = None;
    }
    let swing = swing.clone();
    area.add_tick_callback(move |area, _| {
        let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
        let y = area
            .root()
            .and_then(|root| area.compute_bounds(&root))
            .map(|b| f64::from(b.y()));
        let mut s = swing.borrow_mut();
        let now = Instant::now();
        let dt = s.last.map_or(1.0 / 60.0, |last| (now - last).as_secs_f64());
        s.last = Some(now);
        let more = match (y, &mut s.dangle) {
            (Some(y), Some(dangle)) => dangle.tick(y, dt, animate),
            _ => false,
        };
        area.queue_draw();
        if !more && s.dangle.as_ref().is_none_or(|d| !d.is_moving()) {
            s.ticking = false;
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

/// egui's reply string (`reply_connector`), as web's: a tin-can red thread
/// hanging from the reply's avatar up to the quote's, simulated by
/// `caper_client::rope`, a metal cup at each end with its mouth on the
/// avatar's left edge at its vertical center, where the circle (or a picture
/// clipped to it) meets that edge, pivoting there toward the thread's pull.
/// Not for a blocked author's quote, which shows no avatar.
fn draw_connector(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    quote: &gtk::Box,
    quote_avatar: &gtk::Widget,
    avatar: &gtk::Widget,
    swing: &RefCell<Swing>,
) {
    if !quote.is_visible() || !quote_avatar.is_visible() || !avatar.is_visible() {
        return;
    }
    let (Some(source), Some(target)) = (
        quote_avatar.compute_bounds(area),
        avatar.compute_bounds(area),
    ) else {
        return;
    };
    let anchors = Anchors {
        source: Point {
            x: f64::from(source.x()),
            y: f64::from(source.y() + source.height() / 2.0),
        },
        source_r: f64::from(source.width() / 2.0),
        target: Point {
            x: f64::from(target.x()),
            y: f64::from(target.y() + target.height() / 2.0),
        },
        target_r: f64::from(target.width() / 2.0),
    };
    let mut swing = swing.borrow_mut();
    if swing
        .dangle
        .as_ref()
        .is_none_or(|dangle| dangle.anchors() != anchors)
    {
        swing.dangle = Some(Dangle::new(&swing.key, anchors));
    }
    let Some(dangle) = swing.dangle.as_ref() else {
        return;
    };
    let (start, curves) = dangle.rope().curves();
    cr.move_to(start.x, start.y);
    let mut from = start;
    for (control, to) in curves {
        // A quadratic as the cubic cairo draws.
        cr.curve_to(
            from.x + (control.x - from.x) * 2.0 / 3.0,
            from.y + (control.y - from.y) * 2.0 / 3.0,
            to.x + (control.x - to.x) * 2.0 / 3.0,
            to.y + (control.y - to.y) * 2.0 / 3.0,
            to.x,
            to.y,
        );
        from = to;
    }
    // Tin-can red (#D9363E) at 85%, full while the card is lit.
    let alpha = if quote.has_css_class("lit") {
        1.0
    } else {
        0.85
    };
    cr.set_source_rgba(217.0 / 255.0, 54.0 / 255.0, 62.0 / 255.0, alpha);
    cr.set_line_width(1.1);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    let _ = cr.stroke();
    if let Some(socket) = socket() {
        for (mouth, turn) in [
            (anchors.source, dangle.source_turn),
            (anchors.target, dangle.target_turn),
        ] {
            let _ = cr.save();
            cr.translate(mouth.x, mouth.y);
            cr.rotate(turn);
            cr.translate(-14.0, -6.0);
            cr.scale(0.5, 0.5);
            let _ = cr.set_source_surface(&socket, 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
        }
    }
}

/// `shared/reply-socket.svg` at 2x, once per thread.
fn socket() -> Option<gtk::cairo::ImageSurface> {
    thread_local! {
        static SOCKET: Option<gtk::cairo::ImageSurface> = render_socket();
    }
    SOCKET.with(Clone::clone)
}

fn render_socket() -> Option<gtk::cairo::ImageSurface> {
    let svg = include_bytes!("../../../../shared/reply-socket.svg");
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let (width, height) = (32, 24);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(2.0, 2.0),
        &mut pixmap.as_mut(),
    );
    let mut surface =
        gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, width as i32, height as i32)
            .ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        // Premultiplied RGBA to cairo's native-endian premultiplied ARGB.
        for (y, row) in pixmap.data().chunks(width as usize * 4).enumerate() {
            for (x, px) in row.chunks(4).enumerate() {
                let pixel = u32::from(px[3]) << 24
                    | u32::from(px[0]) << 16
                    | u32::from(px[1]) << 8
                    | u32::from(px[2]);
                let at = y * stride + x * 4;
                data[at..at + 4].copy_from_slice(&pixel.to_ne_bytes());
            }
        }
    }
    Some(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, text: &str) -> Row {
        Row {
            id: id.into(),
            day: None,
            grouped: false,
            continued: false,
            author: "Maya".into(),
            person: Author {
                id: "maya".into(),
                avatar_id: Some(31),
                avatar_asset: None,
                avatar_url: None,
                name: "Maya".into(),
                is_guest: false,
                admin: false,
            },
            avatar: crate::images::Avatar::new("Maya", Some(31), &None, &None),
            picture_ready: false,
            time: String::new(),
            full_time: String::new(),
            markup: crate::markup::Body::notice(text),
            pending: false,
            edited: false,
            pinned_by: None,
            pinned_author: None,
            pinned_own: false,
            reply: None,
            reply_target: None,
            reply_expanded: false,
            footer: None,
            reactions: Vec::new(),
            reaction_error: None,
            replies: None,
            thread_participants: Vec::new(),
            broadcast: false,
            mentioned: false,
            replied: false,
            editing: false,
            focused: None,
            unread: false,
            beginning: false,
            team_notice: false,
            offers: Offers::default(),
            content: Default::default(),
            blocked_run: None,
            join: None,
            blocked: false,
            forward: None,
            links: Vec::new(),
            arriving: false,
            call: None,
        }
    }

    fn rows(ids: &[&str]) -> Vec<Row> {
        ids.iter().map(|id| row(id, "")).collect()
    }

    #[test]
    fn unchanged_rows_produce_no_changes() {
        assert!(diff(&rows(&["a", "b"]), &rows(&["a", "b"])).is_empty());
    }

    #[test]
    fn history_inserts_at_the_top_and_live_messages_at_the_bottom() {
        assert_eq!(
            diff(&rows(&["c", "d"]), &rows(&["a", "b", "c", "d"])),
            [Op::Splice {
                position: 0,
                remove: 0,
                insert: 0..2
            }]
        );
        assert_eq!(
            diff(&rows(&["a", "b"]), &rows(&["a", "b", "c"])),
            [Op::Splice {
                position: 2,
                remove: 0,
                insert: 2..3
            }]
        );
    }

    #[test]
    fn a_call_record_is_named_by_its_sentence_and_time() {
        let mut message = row("a", "started a call.");
        message.time = "9:22 PM".into();
        message.call = Some(caper_client::calls::CallLine {
            before: "You missed a call from ".into(),
            name: "Maya".into(),
            after: ".".into(),
            tone: caper_client::calls::CallTone::Missed,
        });
        assert_eq!(
            message.accessible_label(),
            "You missed a call from Maya. 9:22 PM"
        );
    }

    #[test]
    fn rows_are_named_by_author_time_and_plain_text() {
        let mut message = row("a", "see <b>you</b> at noon &amp; bring <i>snacks</i>");
        message.time = "2:15 AM".into();
        assert_eq!(
            message.accessible_label(),
            "Maya, 2:15 AM, see you at noon & bring snacks"
        );
        let maya = Mention {
            kind: "user".into(),
            id: Some("id".into()),
            username: Some("maya".into()),
            color: None,
        };
        // A mention pill and a link: both `<a>` tags.
        message.markup =
            crate::markup::Body::message("hi @maya, see www.caper.chat ||the end||", &[maya]);
        assert!(
            message.markup.blocks(&Default::default())[0]
                .1
                .contains("<a href")
        );
        assert_eq!(
            message.accessible_label(),
            "Maya, 2:15 AM, hi @maya, see www.caper.chat Spoiler, reveal"
        );
        message.markup = crate::markup::Body::default();
        message.edited = true;
        message.pending = true;
        assert_eq!(message.accessible_label(), "Maya, 2:15 AM, edited, sending");
        // Files with no text are named; with text, only counted.
        let file = |name: &str, spoiler: bool| {
            (
                caper_client::model::Attachment {
                    spoiler,
                    id: name.into(),
                    kind: caper_client::model::AttachmentKind::Image,
                    content_type: "image/png".into(),
                    name: name.into(),
                    size: 2048,
                    width: None,
                    height: None,
                    duration_ms: None,
                    preview: false,
                    url: None,
                    preview_url: None,
                    unavailable: false,
                    status: caper_client::model::AttachmentStatus::Ready,
                    animated: false,
                    voice: false,
                    waveform: None,
                    transcript: None,
                    progress: None,
                },
                spoiler,
            )
        };
        message.edited = false;
        message.pending = false;
        message.content.attachments = vec![file("picture.png", false), file("secret.png", true)];
        assert_eq!(
            message.accessible_label(),
            "Maya, 2:15 AM, Image · picture.png, Spoiler image"
        );
        message.markup = crate::markup::Body::message("look", &[]);
        assert_eq!(
            message.accessible_label(),
            "Maya, 2:15 AM, look, 2 attachments"
        );
        message.blocked_run = Some(("k".into(), "2 blocked messages".into(), false));
        assert_eq!(message.accessible_label(), "2 blocked messages");
    }

    #[test]
    fn a_confirmed_send_replaces_only_its_draft() {
        let mut new = rows(&["a", "b", "sent"]);
        new[1].grouped = true;
        assert_eq!(
            diff(&rows(&["a", "b", "draft"]), &new),
            [
                Op::Replace(1),
                Op::Splice {
                    position: 2,
                    remove: 1,
                    insert: 2..3
                }
            ]
        );
    }

    #[test]
    fn reactions_pictures_and_edits_replace_only_their_row() {
        let old = rows(&["a", "b", "c", "d"]);
        let mut new = old.clone();
        new.insert(2, row("x", ""));
        new[0].reactions.push(Chip {
            emoji: "👍".into(),
            count: 1,
            mine: true,
            summary: "You reacted with :thumbs-up:".into(),
            custom: None,
            ready: false,
        });
        new[4].markup = crate::markup::Body::notice("edited");
        new[4].picture_ready = true;
        assert_eq!(
            diff(&old, &new),
            [
                Op::Replace(0),
                Op::Splice {
                    position: 2,
                    remove: 0,
                    insert: 2..3
                },
                Op::Replace(4)
            ]
        );
    }

    #[test]
    fn a_new_channel_replaces_everything() {
        assert_eq!(
            diff(&rows(&["a", "b"]), &rows(&["x"])),
            [Op::Splice {
                position: 0,
                remove: 2,
                insert: 0..1
            }]
        );
    }

    #[test]
    fn a_jump_highlight_holds_then_eases_out() {
        let second = 1_000_000;
        assert_eq!(flash_strength(0, true), 1.0);
        assert_eq!(flash_strength(second, true), 1.0);
        // Halfway through the fade: (1 - 0.5)².
        assert_eq!(flash_strength(3 * second, true), 0.25);
        assert_eq!(flash_strength(5 * second, true), 0.0);
        assert_eq!(flash_strength(9 * second, true), 0.0);
        // Without animations: full for five seconds, then gone.
        assert_eq!(flash_strength(4 * second, false), 1.0);
        assert_eq!(flash_strength(5 * second, false), 0.0);
    }

    #[test]
    fn only_rows_landing_at_a_watched_live_end_arrive() {
        let rows = |ids: &[&str]| {
            ids.iter()
                .map(|id| Rc::new(row(id, id)))
                .collect::<Vec<_>>()
        };
        fn arriving(rows: &[Rc<Row>]) -> Vec<&str> {
            rows.iter()
                .filter(|row| row.arriving)
                .map(|row| row.id.as_str())
                .collect()
        }
        fn none(_: &str) -> Option<String> {
            None
        }
        let mut arrived = HashMap::new();
        // A first load and a history page above stay put.
        let mut first = rows(&["b", "c"]);
        mark_arrivals(&mut arrived, &[], &mut first, true, none);
        let mut page = rows(&["a", "b", "c"]);
        mark_arrivals(&mut arrived, &first, &mut page, true, none);
        assert!(arriving(&page).is_empty());
        // Away from the end, a new message arrives unseen.
        let mut unseen = rows(&["a", "b", "c", "d"]);
        mark_arrivals(&mut arrived, &page, &mut unseen, false, none);
        assert!(arriving(&unseen).is_empty());
        // Watching, your pending send arrives, and the message that replaces
        // it keeps that entrance's start.
        let mut pending = rows(&["a", "b", "c", "d", "client-1"]);
        mark_arrivals(&mut arrived, &unseen, &mut pending, true, none);
        assert_eq!(arriving(&pending), ["client-1"]);
        let started = arrived["client-1"];
        let mut sent = rows(&["a", "b", "c", "d", "m1"]);
        let client = |id: &str| (id == "m1").then(|| "client-1".to_owned());
        mark_arrivals(&mut arrived, &pending, &mut sent, true, client);
        assert_eq!(arriving(&sent), ["m1"]);
        assert_eq!(arrived["m1"], started);
        // A repeated id (rows without one) counts from its first place.
        let mut arrived = HashMap::new();
        let mut repeated = rows(&["", "a", "b", ""]);
        mark_arrivals(&mut arrived, &rows(&["a", ""]), &mut repeated, true, none);
        assert_eq!(arriving(&repeated), ["b"]);
    }
}
