//! Message text for GTK labels: the shared formatting grammar
//! (`shared/messages/formatting.rs`: bold, italic, underline,
//! strikethrough, spoilers and quotes), mentions the server resolved, then
//! links found between them (`shared/messages/links.rs`), as web draws them.
//! Each quote block is its own label with a bar on its left (`View`), and a
//! spoiler hides its text until it is clicked.

use crate::formatting::{BOLD, CODE, ITALIC, QUOTE, SPOILER, STRIKETHROUGH, UNDERLINE};
use caper_client::formatting::code::{self, Language, MessageBlock, TokenKind};
use caper_client::model::Mention;
use gtk::{gdk, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone)]
struct ThemeSpans {
    mention: String,
    quiet_mention: String,
    hidden: String,
    revealed: String,
    inline_code: String,
    is_light: bool,
}

/// The spoiler wash colour cached for one theme ID.
type SpoilerWash = (String, (u16, u16, u16));

thread_local! {
    static CACHED_THEME_SPANS: RefCell<Option<(String, ThemeSpans)>> = const { RefCell::new(None) };
    static CACHED_SPOILER_WASH: RefCell<Option<SpoilerWash>> = const { RefCell::new(None) };
}

fn with_theme_spans<R>(f: impl FnOnce(&ThemeSpans) -> R) -> R {
    crate::settings::with_active_theme(|theme| {
        CACHED_THEME_SPANS.with(|slot| {
            let needs_refresh = slot.borrow().as_ref().is_none_or(|(id, _)| *id != theme.id);
            if needs_refresh {
                let is_light = theme.is_light();
                let accent = &theme.accent.primary;
                let primary = &theme.text.primary;
                let border = &theme.borders.default;
                let reveal_bg = if is_light { "#0f172a" } else { "#ffffff" };
                let code_bg = if is_light {
                    theme.surfaces.composer.as_str()
                } else {
                    "#232329"
                };
                let spans = ThemeSpans {
                    mention: format!(
                        "background=\"{accent}\" bgalpha=\"22%\" foreground=\"{primary}\" weight=\"500\" underline=\"none\""
                    ),
                    quiet_mention: format!(
                        "background=\"{accent}\" bgalpha=\"15%\" underline=\"none\""
                    ),
                    hidden: format!(
                        "background=\"{border}\" foreground=\"{border}\" fgalpha=\"1\" underline=\"none\""
                    ),
                    revealed: format!("background=\"{reveal_bg}\" bgalpha=\"5%\""),
                    inline_code: format!("font_family=\"Paper Mono,monospace\" background=\"{code_bg}\""),
                    is_light,
                };
                *slot.borrow_mut() = Some((theme.id.clone(), spans));
            }
            let borrowed = slot.borrow();
            let (_, spans) = borrowed.as_ref().expect("theme spans populated");
            f(spans)
        })
    })
}

#[cfg(test)]
fn theme_spans() -> ThemeSpans {
    with_theme_spans(Clone::clone)
}

/// Clean understated link underline, matching web's `.chat-link`.
const URL_PILL: &str = "underline=\"single\"";

/// The link scheme of a person's mention pill: `caper-person:<account id>`.
pub const PERSON: &str = "caper-person:";

/// The link scheme of a hidden spoiler: `caper-spoiler:<index>`.
pub const SPOILER_LINK: &str = "caper-spoiler:";

/// What a hidden spoiler is called, as web's button.
pub const SPOILER_NAME: &str = "Spoiler, reveal";

/// One stretch of a message's text with a single look.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    text: String,
    /// The shared style bits.
    style: i32,
    link: Option<String>,
    /// A mention pill, with the account id its link opens for a person.
    pill: Option<Option<String>>,
    /// Custom RGB role color for a `@role` mention pill, when the role has one.
    pill_color: Option<u32>,
    /// The pill is drawn quietly and opens nothing (`Body::quiet`).
    quiet: bool,
    /// The contiguous spoiler it belongs to, which reveals as one.
    spoiler: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Block {
    /// Fixed Pango markup, such as a deleted message's notice.
    Notice(String),
    Text {
        quote: bool,
        pieces: Vec<Piece>,
    },
    Code {
        language: Language,
        code: String,
    },
}

/// A message's text, block by block: consecutive quoted lines form one
/// block, fenced code blocks form their own card, and prose around them others.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Body(Vec<Block>);

impl Body {
    /// Fixed Pango `markup`, shown as is.
    pub fn notice(markup: &str) -> Self {
        Self(vec![Block::Notice(markup.into())])
    }

    pub fn message(text: &str, mentions: &[Mention]) -> Self {
        let mut all_blocks: Vec<Block> = Vec::new();
        let mut spoilers = 0usize;

        for message_block in code::parse_blocks(text) {
            match message_block {
                MessageBlock::Code(blk) => {
                    all_blocks.push(Block::Code {
                        language: blk.language,
                        code: blk.code.to_owned(),
                    });
                }
                MessageBlock::Prose { text: prose, .. } => {
                    let highlighted = caper_client::mentions::highlights(prose, mentions);
                    let pills: Vec<Range<usize>> =
                        highlighted.iter().map(|(range, _)| range.clone()).collect();
                    let people: Vec<Option<&str>> = highlighted
                        .iter()
                        .map(|(_, mention)| {
                            (mention.kind == "user")
                                .then_some(mention.id.as_deref())
                                .flatten()
                        })
                        .collect();
                    let pill_colors: Vec<Option<u32>> = highlighted
                        .iter()
                        .map(|(_, mention)| {
                            (mention.kind == "role")
                                .then_some(mention.color.filter(|&c| c > 0))
                                .flatten()
                        })
                        .collect();
                    let mut links: Vec<(Range<usize>, String)> = Vec::new();
                    let mut gap_start = 0;
                    for gap_end in pills
                        .iter()
                        .map(|pill| (pill.start, pill.end))
                        .chain([(prose.len(), prose.len())])
                    {
                        let mut offset = gap_start;
                        for segment in crate::links::segments(&prose[gap_start..gap_end.0]) {
                            let next = offset + segment.text.len();
                            if let Some(href) = segment.href {
                                links.push((offset..next, href));
                            }
                            offset = next;
                        }
                        gap_start = gap_end.1;
                    }
                    let mut pieces: Vec<Piece> = Vec::new();
                    let mut p_idx = 0usize;
                    let mut l_idx = 0usize;
                    crate::formatting::visit_runs(prose, |range, style| {
                        if style & CODE != 0 {
                            pieces.push(Piece {
                                text: prose[range].into(),
                                style,
                                link: None,
                                pill: None,
                                pill_color: None,
                                quiet: false,
                                spoiler: None,
                            });
                            return;
                        }
                        // Linear sweep over disjoint sorted `pills` and `links` (O(R + P + L)).
                        while p_idx < pills.len() && pills[p_idx].end <= range.start {
                            p_idx += 1;
                        }
                        while l_idx < links.len() && links[l_idx].0.end <= range.start {
                            l_idx += 1;
                        }
                        let mut pos = range.start;
                        let mut pi = p_idx;
                        let mut li = l_idx;
                        while pos < range.end {
                            while pi < pills.len() && pills[pi].end <= pos {
                                pi += 1;
                            }
                            while li < links.len() && links[li].0.end <= pos {
                                li += 1;
                            }
                            let in_pill = pi < pills.len() && pills[pi].start <= pos;
                            let in_link = li < links.len() && links[li].0.start <= pos;
                            let mut next = range.end;
                            if in_pill {
                                next = next.min(pills[pi].end);
                            } else if pi < pills.len() && pills[pi].start < next {
                                next = pills[pi].start;
                            }
                            if in_link {
                                next = next.min(links[li].0.end);
                            } else if li < links.len() && links[li].0.start < next {
                                next = links[li].0.start;
                            }
                            pieces.push(Piece {
                                text: prose[pos..next].into(),
                                style,
                                link: in_link.then(|| links[li].1.clone()),
                                pill: in_pill.then(|| people[pi].map(str::to_owned)),
                                pill_color: in_pill.then(|| pill_colors[pi]).flatten(),
                                quiet: false,
                                spoiler: None,
                            });
                            pos = next;
                        }
                        p_idx = pi;
                        l_idx = li;
                    });
                    // Neighbouring spoiler pieces, such as one with a bold word, reveal together.
                    let mut previous = false;
                    for piece in &mut pieces {
                        let spoiler = piece.style & SPOILER != 0;
                        if spoiler && !previous {
                            spoilers += 1;
                        }
                        previous = spoiler;
                        piece.spoiler = spoiler.then(|| spoilers - 1);
                    }
                    let mut blocks: Vec<(bool, Vec<Piece>)> = Vec::new();
                    for piece in pieces {
                        let quote = piece.style & QUOTE != 0;
                        match blocks.last_mut() {
                            Some((last, block)) if *last == quote => block.push(piece),
                            _ => blocks.push((quote, vec![piece])),
                        }
                    }
                    // A quote block takes the line break on each side of it.
                    for index in 0..blocks.len() {
                        if blocks[index].0 {
                            continue;
                        }
                        let after_quote = index > 0;
                        let before_quote = index + 1 < blocks.len();
                        let pieces = &mut blocks[index].1;
                        if after_quote
                            && let Some(first) = pieces.first_mut()
                            && first.text.starts_with('\n')
                        {
                            first.text.remove(0);
                        }
                        if before_quote
                            && let Some(last) = pieces.last_mut()
                            && last.text.ends_with('\n')
                        {
                            last.text.pop();
                        }
                        pieces.retain(|piece| !piece.text.is_empty());
                    }
                    for (quote, pieces) in blocks {
                        if !pieces.is_empty() {
                            all_blocks.push(Block::Text { quote, pieces });
                        }
                    }
                }
            }
        }
        Self(all_blocks)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Draws every mention quietly and without a link, as a forwarded
    /// card shows its original.
    pub fn quiet(&mut self) {
        for block in &mut self.0 {
            if let Block::Text { pieces, .. } = block {
                for piece in pieces.iter_mut().filter(|piece| piece.pill.is_some()) {
                    piece.quiet = true;
                }
            }
        }
    }

    /// Each block: whether it is a quote, and its Pango markup with the
    /// spoilers in `revealed` shown.
    pub fn blocks(&self, revealed: &BTreeSet<usize>) -> Vec<(bool, String)> {
        self.0
            .iter()
            .map(|block| match block {
                Block::Notice(markup) => (false, markup.clone()),
                Block::Text { quote, pieces } => (*quote, markup(pieces, revealed)),
                Block::Code { language, code } => (false, code_markup(code, *language)),
            })
            .collect()
    }

    /// The hidden spoiler at byte `at` of block `block`'s label text.
    fn hidden_spoiler_at(
        &self,
        block: usize,
        at: usize,
        revealed: &BTreeSet<usize>,
    ) -> Option<usize> {
        let Some(Block::Text { pieces, .. }) = self.0.get(block) else {
            return None;
        };
        // A label's text is its pieces' text in order: markup only wraps it.
        let mut end = 0;
        for piece in pieces {
            end += piece.text.len();
            if at < end {
                return piece.spoiler.filter(|index| !revealed.contains(index));
            }
        }
        None
    }

    /// The bytes of block `block`'s label text that spoiler `index` covers.
    fn spoiler_range(&self, block: usize, index: usize) -> Option<Range<usize>> {
        let Some(Block::Text { pieces, .. }) = self.0.get(block) else {
            return None;
        };
        let mut range: Option<Range<usize>> = None;
        let mut at = 0;
        for piece in pieces {
            let end = at + piece.text.len();
            if piece.spoiler == Some(index) {
                range = Some(range.map_or(at..end, |range| range.start..end));
            }
            at = end;
        }
        range
    }

    /// The text a screen reader reads, each hidden spoiler named as its
    /// button.
    pub fn plain(&self) -> String {
        let mut lines = Vec::new();
        for block in &self.0 {
            match block {
                Block::Notice(markup) => {
                    // Tags out first: links (`<a>`) are GtkLabel markup, which
                    // Pango's parser rejects. Text is escaped, so every `<`
                    // opens a tag.
                    let mut plain = String::with_capacity(markup.len());
                    let mut tag = false;
                    for c in markup.chars() {
                        match c {
                            '<' => tag = true,
                            '>' if tag => tag = false,
                            c if !tag => plain.push(c),
                            _ => {}
                        }
                    }
                    lines.push(
                        pango::parse_markup(&plain, '\0')
                            .map(|(_, text, _)| text.to_string())
                            .unwrap_or_default(),
                    );
                }
                Block::Text { pieces, .. } => {
                    let mut line = String::new();
                    let mut spoiler = None;
                    for piece in pieces {
                        match piece.spoiler {
                            Some(index) if spoiler != Some(index) => line.push_str(SPOILER_NAME),
                            Some(_) => {}
                            None => line.push_str(&piece.text),
                        }
                        spoiler = piece.spoiler;
                    }
                    lines.push(line);
                }
                Block::Code { code, .. } => {
                    lines.push(code.clone());
                }
            }
        }
        lines.join("\n")
    }
}

/// Syntax-highlighted Pango markup for a fenced code block, cached by
/// `(is_light, language, code)` so scrolling through code-heavy channels
/// avoids re-running `code::highlight` and per-token allocations on every bind.
fn code_markup(code: &str, language: Language) -> String {
    thread_local! {
        static CACHE: RefCell<std::collections::HashMap<(bool, Language, String), String>> =
            RefCell::new(std::collections::HashMap::new());
    }
    let is_light = crate::settings::active_theme().is_light();
    let key = (is_light, language, code.to_owned());
    if let Some(hit) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return hit;
    }
    let mut out = String::with_capacity(code.len() + code.len() / 2);
    for span in code::highlight(code, language) {
        let escaped = glib::markup_escape_text(&code[span.start..span.end]);
        if let Some(hex) = caper_client::themes::syntax_color(span.kind, is_light) {
            if span.kind == TokenKind::Comment {
                out.push_str("<span foreground=\"");
                out.push_str(hex);
                out.push_str("\" style=\"italic\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            } else {
                out.push_str("<span foreground=\"");
                out.push_str(hex);
                out.push_str("\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            }
        } else {
            out.push_str(&escaped);
        }
    }
    CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(key, out.clone());
    });
    out
}

/// `pieces` as GtkLabel markup. A hidden spoiler is one link over its
/// text, without the links and pills inside it.
fn markup(pieces: &[Piece], revealed: &BTreeSet<usize>) -> String {
    with_theme_spans(|spans| markup_with_spans(pieces, revealed, spans))
}

fn markup_with_spans(pieces: &[Piece], revealed: &BTreeSet<usize>, spans: &ThemeSpans) -> String {
    let _ = spans.is_light;
    let mut out = String::new();
    // The hidden spoiler whose link is open.
    let mut open = None;
    for piece in pieces {
        let hidden = piece.spoiler.filter(|index| !revealed.contains(index));
        if open.is_some() && open != hidden {
            out.push_str("</span></a>");
            open = None;
        }
        if let Some(index) = hidden
            && open.is_none()
        {
            out.push_str(&format!(
                "<a href=\"{SPOILER_LINK}{index}\" title=\"{SPOILER_NAME}\" class=\"spoiler\"><span {}>",
                spans.hidden
            ));
            open = Some(index);
        }
        let mut close = Vec::new();
        if hidden.is_none() {
            if piece.spoiler.is_some() {
                out.push_str(&format!("<span {}>", spans.revealed));
                close.push("</span>");
            }
            if piece.style & CODE != 0 {
                out.push_str(&format!("<span {}>", spans.inline_code));
                close.push("</span>");
            } else {
                if let Some(href) = &piece.link {
                    out.push_str(&format!("<a href=\"{}\">", glib::markup_escape_text(href)));
                    close.push("</a>");
                    if piece.pill.is_none() {
                        out.push_str(&format!("<span {URL_PILL}>"));
                        close.push("</span>");
                    }
                }
                if piece.quiet && piece.pill.is_some() {
                    if let Some(rgb) = piece.pill_color {
                        out.push_str(&format!(
                            "<span background=\"#{rgb:06x}\" bgalpha=\"15%\" underline=\"none\">"
                        ));
                    } else {
                        out.push_str(&format!("<span {}>", spans.quiet_mention));
                    }
                    close.push("</span>");
                } else if let Some(person) = &piece.pill {
                    if let Some(id) = person {
                        out.push_str(&format!(
                            "<a href=\"{PERSON}{}\"{}>",
                            glib::markup_escape_text(id),
                            // Accent pills darken under the pointer (style.css).
                            if piece.pill_color.is_none() {
                                " class=\"mention\""
                            } else {
                                ""
                            }
                        ));
                        close.push("</a>");
                    }
                    if let Some(rgb) = piece.pill_color {
                        out.push_str(&format!(
                            "<span background=\"#{rgb:06x}\" bgalpha=\"20%\" foreground=\"#{rgb:06x}\" weight=\"500\" underline=\"none\">"
                        ));
                    } else {
                        out.push_str(&format!("<span {}>", spans.mention));
                    }
                    close.push("</span>");
                }
            }
        }
        for (bit, open, end) in [
            (BOLD, "<b>", "</b>"),
            (ITALIC, "<i>", "</i>"),
            (UNDERLINE, "<u>", "</u>"),
            (STRIKETHROUGH, "<s>", "</s>"),
        ] {
            if piece.style & bit != 0 {
                out.push_str(open);
                close.push(end);
            }
        }
        out.push_str(&glib::markup_escape_text(&piece.text));
        for tag in close.into_iter().rev() {
            out.push_str(tag);
        }
    }
    if open.is_some() {
        out.push_str("</span></a>");
    }
    out
}

/// Plain `text` up to byte `end` as Pango markup, its resolved mentions
/// (those wholly before `end`) drawn quietly: a reply quote and the
/// "Replying to" excerpt.
pub fn quiet_mentions(text: &str, end: usize, mentions: &[Mention]) -> String {
    let end = end.min(text.len());
    if mentions.is_empty() || !text[..end].contains('@') {
        return glib::markup_escape_text(&text[..end]).to_string();
    }
    with_theme_spans(|spans| {
        let quiet_mention = spans.quiet_mention.as_str();
        let mut out = String::new();
        let mut at = 0;
        for (range, _) in caper_client::mentions::highlights(text, mentions) {
            if range.end > end {
                break;
            }
            out.push_str(&glib::markup_escape_text(&text[at..range.start]));
            out.push_str(&format!(
                "<span {quiet_mention}>{}</span>",
                glib::markup_escape_text(&text[range.clone()])
            ));
            at = range.end;
        }
        out.push_str(&glib::markup_escape_text(&text[at..end]));
        out
    })
}

type LinkHandler = Rc<dyn Fn(&gtk::Label, &str) -> glib::Propagation>;

#[derive(Default)]
struct Shown {
    body: RefCell<Body>,
    theme_id: RefCell<String>,
    revealed: RefCell<BTreeSet<usize>>,
    labels: RefCell<Vec<gtk::Label>>,
    link: RefCell<Option<LinkHandler>>,
    /// The hidden spoiler under the pointer.
    hovered: Cell<Option<usize>>,
    /// Whether any label currently carries hover Pango attributes.
    hover_painted: Cell<bool>,
    /// Whether the current body has any unrevealed spoiler (skips Pango hit-testing on motion).
    has_hidden_spoilers: Cell<bool>,
}

impl Shown {
    fn render(&self) {
        let body = self.body.borrow();
        let revealed = self.revealed.borrow();
        let has_hidden = body.0.iter().any(|block| match block {
            Block::Text { pieces, .. } => pieces.iter().any(|piece| {
                piece
                    .spoiler
                    .is_some_and(|index| !revealed.contains(&index))
            }),
            Block::Notice(_) | Block::Code { .. } => false,
        });
        self.has_hidden_spoilers.set(has_hidden);
        let blocks = body.blocks(&revealed);
        drop(revealed);
        drop(body);
        for (label, (_, markup)) in self.labels.borrow().iter().zip(blocks) {
            label.set_markup(&markup);
        }
        self.paint_hover();
    }

    /// The spoiler under the pointer, at byte `at` of block `block`'s label.
    fn hover(&self, block: usize, at: Option<usize>) {
        // Leave a selection as it is while the pointer drags across a spoiler.
        if self
            .labels
            .borrow()
            .iter()
            .any(|label| label.selection_bounds().is_some())
        {
            return;
        }
        let hovered = at.and_then(|at| {
            self.body
                .borrow()
                .hidden_spoiler_at(block, at, &self.revealed.borrow())
        });
        if self.hovered.replace(hovered) != hovered {
            self.paint_hover();
        }
    }

    /// As web's `.chat-text-spoiler[role="button"]:hover`: the hovered hidden
    /// spoiler's wash lightens toward the text colour. The wash is Pango
    /// markup, which CSS can't recolour, so the label's own attributes
    /// (drawn over its markup) carry it; its links stay as they are.
    fn paint_hover(&self) {
        let hovered = self.hovered.get();
        if hovered.is_none() && !self.hover_painted.get() {
            return;
        }
        let body = self.body.borrow();
        let wash = hovered.map(|_| spoiler_hover_wash());
        let mut any_painted = false;
        for (block, label) in self.labels.borrow().iter().enumerate() {
            let range = hovered
                .filter(|index| !self.revealed.borrow().contains(index))
                .and_then(|index| body.spoiler_range(block, index));
            let Some((range, wash)) = range.zip(wash) else {
                label.set_attributes(None);
                continue;
            };
            any_painted = true;
            let attrs = pango::AttrList::new();
            let mut background = pango::AttrColor::new_background(wash.0, wash.1, wash.2);
            background.set_start_index(range.start as u32);
            background.set_end_index(range.end as u32);
            attrs.insert(background);
            // The hidden text keeps matching its wash.
            let mut foreground = pango::AttrColor::new_foreground(wash.0, wash.1, wash.2);
            foreground.set_start_index(range.start as u32);
            foreground.set_end_index(range.end as u32);
            attrs.insert(foreground);
            label.set_attributes(Some(&attrs));
        }
        self.hover_painted.set(any_painted);
    }
}

/// A hovered hidden spoiler's wash: web's
/// `color-mix(in srgb, var(--border-solid) 82%, var(--text))`.
fn spoiler_hover_wash() -> (u16, u16, u16) {
    crate::settings::with_active_theme(|theme| {
        CACHED_SPOILER_WASH.with(|slot| {
            let mut slot = slot.borrow_mut();
            if let Some((id, wash)) = slot.as_ref()
                && *id == theme.id
            {
                return *wash;
            }
            let rgb = |hex: &str| {
                let rgba = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
                [rgba.red(), rgba.green(), rgba.blue()]
            };
            let (border, text) = (rgb(&theme.borders.default), rgb(&theme.text.primary));
            let mix = |i: usize| ((border[i] * 0.82 + text[i] * 0.18) * 65535.0).round() as u16;
            let wash = (mix(0), mix(1), mix(2));
            *slot = Some((theme.id.clone(), wash));
            wash
        })
    })
}

/// A message body's labels: one per block, quote blocks with a bar, and fenced
/// code blocks in styled cards with language label and copy button.
pub struct View {
    pub root: gtk::Box,
    shown: Rc<Shown>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            root: gtk::Box::new(gtk::Orientation::Vertical, 0),
            shown: Rc::default(),
        }
    }
}

impl View {
    /// `link` opens any link but a spoiler's, from the label it is in.
    pub fn connect_link(&self, link: impl Fn(&gtk::Label, &str) -> glib::Propagation + 'static) {
        self.shown.link.replace(Some(Rc::new(link)));
    }

    pub fn set(&self, body: &Body) {
        let theme_id = crate::settings::active_theme_id();
        if *self.shown.body.borrow() == *body && !self.shown.labels.borrow().is_empty() {
            if *self.shown.theme_id.borrow() != theme_id {
                self.shown.theme_id.replace(theme_id);
                self.shown.render();
            }
            return;
        }
        // Fast path for recycling the common single prose/quote block during
        // ListView scrolling: reuse the existing gtk::Label and its controllers
        // instead of tearing down and recreating GTK widgets and closures.
        if let [block] = body.0.as_slice()
            && !matches!(block, Block::Code { .. })
            && self.shown.labels.borrow().len() == 1
            && self
                .root
                .first_child()
                .is_some_and(|c| c.is::<gtk::Label>())
        {
            let quote = matches!(block, Block::Text { quote: true, .. });
            if let Some(label) = self.shown.labels.borrow().first() {
                if quote {
                    label.add_css_class("message-quote");
                } else {
                    label.remove_css_class("message-quote");
                }
            }
            self.shown.body.replace(body.clone());
            self.shown.theme_id.replace(theme_id);
            self.shown.revealed.borrow_mut().clear();
            self.shown.hovered.set(None);
            self.shown.render();
            return;
        }
        self.shown.body.replace(body.clone());
        self.shown.theme_id.replace(theme_id);
        self.shown.revealed.borrow_mut().clear();
        self.shown.hover_painted.set(false);
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        let mut labels = Vec::new();
        for block in &body.0 {
            match block {
                Block::Code { language, code } => {
                    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    card.add_css_class("message-code-block");
                    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    header.add_css_class("message-code-header");
                    let lang = gtk::Label::new(Some(language.display_name()));
                    lang.set_xalign(0.0);
                    lang.set_hexpand(true);
                    lang.add_css_class("message-code-lang");
                    let copy = gtk::Button::with_label("Copy");
                    copy.add_css_class("flat");
                    copy.add_css_class("message-code-copy");
                    let raw = code.clone();
                    copy.connect_clicked(move |button| {
                        if let Some(display) = gdk::Display::default() {
                            display.clipboard().set_text(&raw);
                        }
                        button.set_label("Copied");
                        let weak = button.downgrade();
                        glib::timeout_add_local_once(
                            std::time::Duration::from_millis(1600),
                            move || {
                                if let Some(button) = weak.upgrade() {
                                    button.set_label("Copy");
                                }
                            },
                        );
                    });
                    header.append(&lang);
                    header.append(&copy);
                    card.append(&header);

                    let label = gtk::Label::builder()
                        .xalign(0.0)
                        .selectable(true)
                        .css_classes(["message-code-body"])
                        .build();
                    let scroll = gtk::ScrolledWindow::builder()
                        .hscrollbar_policy(gtk::PolicyType::Automatic)
                        .vscrollbar_policy(gtk::PolicyType::Never)
                        .propagate_natural_height(true)
                        .child(&label)
                        .build();
                    card.append(&scroll);
                    self.root.append(&card);
                    labels.push(label);
                }
                Block::Notice(_) | Block::Text { .. } => {
                    let quote = matches!(block, Block::Text { quote: true, .. });
                    let label = gtk::Label::builder()
                        .xalign(0.0)
                        .wrap(true)
                        .wrap_mode(pango::WrapMode::WordChar)
                        .selectable(true)
                        .css_classes(["body"])
                        .build();
                    if quote {
                        label.add_css_class("message-quote");
                    }
                    let shown = Rc::downgrade(&self.shown);
                    label.connect_activate_link(move |label, uri| {
                        let Some(shown) = shown.upgrade() else {
                            return glib::Propagation::Proceed;
                        };
                        if let Some(index) = uri.strip_prefix(SPOILER_LINK) {
                            if let Ok(index) = index.parse() {
                                shown.revealed.borrow_mut().insert(index);
                                shown.hovered.set(None);
                                // Not inside the label's own link handling.
                                glib::idle_add_local_once(move || shown.render());
                            }
                            return glib::Propagation::Stop;
                        }
                        let link = shown.link.borrow().clone();
                        link.map_or(glib::Propagation::Proceed, |link| link(label, uri))
                    });
                    let motion = gtk::EventControllerMotion::new();
                    let block = labels.len();
                    let shown = Rc::downgrade(&self.shown);
                    motion.connect_motion(move |motion, x, y| {
                        let Some(shown) = shown.upgrade() else {
                            return;
                        };
                        if !shown.has_hidden_spoilers.get() && !shown.hover_painted.get() {
                            return;
                        }
                        let Some(label) = motion.widget().and_downcast::<gtk::Label>() else {
                            return;
                        };
                        let (left, top) = label.layout_offsets();
                        let (inside, at, _) = label.layout().xy_to_index(
                            ((x - f64::from(left)) * f64::from(pango::SCALE)) as i32,
                            ((y - f64::from(top)) * f64::from(pango::SCALE)) as i32,
                        );
                        shown.hover(block, inside.then_some(at as usize));
                    });
                    let shown = Rc::downgrade(&self.shown);
                    motion.connect_leave(move |_| {
                        if let Some(shown) = shown.upgrade()
                            && (shown.has_hidden_spoilers.get() || shown.hover_painted.get())
                        {
                            shown.hover(block, None);
                        }
                    });
                    label.add_controller(motion);
                    self.root.append(&label);
                    labels.push(label);
                }
            }
        }
        self.shown.hovered.set(None);
        self.shown.labels.replace(labels);
        self.shown.render();
    }

    /// The selected text, in whichever label has a selection.
    pub fn selected(&self) -> Option<String> {
        self.shown.labels.borrow().iter().find_map(|label| {
            let (start, end) = label.selection_bounds()?;
            let (start, end) = (start.min(end), start.max(end));
            Some(
                label
                    .text()
                    .chars()
                    .skip(start as usize)
                    .take((end - start) as usize)
                    .collect::<String>(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(name: &str) -> Mention {
        Mention {
            kind: "user".into(),
            id: Some("id".into()),
            username: Some(name.into()),
            color: None,
        }
    }

    /// The markup of a message with a single block, all spoilers hidden.
    fn message(text: &str, mentions: &[Mention]) -> String {
        let blocks = Body::message(text, mentions).blocks(&BTreeSet::new());
        assert_eq!(blocks.len(), 1, "{text}");
        blocks[0].1.clone()
    }

    #[test]
    fn formatting_hides_delimiters_and_escapes_text() {
        assert_eq!(
            message("**bold** and _it_ <x> & y", &[]),
            "<b>bold</b> and <i>it</i> &lt;x&gt; &amp; y"
        );
        assert_eq!(
            message("__under__ ~~struck~~ **__both__**", &[]),
            "<u>under</u> <s>struck</s> <b><u>both</u></b>"
        );
    }

    #[test]
    fn links_keep_their_underscores_and_escape_hrefs() {
        assert_eq!(
            message("see https://caper.chat/a_b_c?x=1&y=2.", &[]),
            format!(
                "see <a href=\"https://caper.chat/a_b_c?x=1&amp;y=2\"><span {URL_PILL}>https://caper.chat/a_b_c?x=1&amp;y=2</span></a>."
            )
        );
    }

    #[test]
    fn only_resolved_mentions_become_pills() {
        let mention = theme_spans().mention;
        // A token starts after whitespace or a bracket, so `**@maya**` is not one.
        let text = "hi @Maya and @nobody, **see @maya** **@maya**";
        assert_eq!(
            message(text, &[user("maya")]),
            format!(
                "hi <a href=\"{PERSON}id\" class=\"mention\"><span {mention}>@Maya</span></a> and @nobody, <b>see </b><a href=\"{PERSON}id\" class=\"mention\"><span {mention}><b>@maya</b></span></a> <b>@maya</b>"
            )
        );
        assert_eq!(
            message(text, &[]),
            "hi @Maya and @nobody, <b>see @maya</b> <b>@maya</b>"
        );
    }

    #[test]
    fn links_are_found_between_mentions() {
        let mention = theme_spans().mention;
        let markup = message("@maya www.caper.chat", &[user("maya")]);
        assert!(markup.starts_with(&format!(
            "<a href=\"{PERSON}id\" class=\"mention\"><span {mention}>@maya</span></a> <a href=\""
        )));
        assert!(markup.ends_with(&format!("<span {URL_PILL}>www.caper.chat</span></a>")));
    }

    /// A contiguous spoiler is one link, with no links or pills inside it
    /// until it is revealed.
    #[test]
    fn spoilers_hide_until_revealed_together() {
        let spans = theme_spans();
        let text = "a ||b **c** www.caper.chat @maya|| d ||e||";
        let body = Body::message(text, &[user("maya")]);
        let hidden = |index: usize| {
            format!(
                "<a href=\"{SPOILER_LINK}{index}\" title=\"{SPOILER_NAME}\" class=\"spoiler\"><span {}>",
                spans.hidden
            )
        };
        assert_eq!(
            body.blocks(&BTreeSet::new())[0].1,
            format!(
                "a {}b <b>c</b> www.caper.chat @maya</span></a> d {}e</span></a>",
                hidden(0),
                hidden(1)
            )
        );
        let revealed = &body.blocks(&BTreeSet::from([0]))[0].1;
        assert!(revealed.starts_with(&format!(
            "a <span {}>b </span><span {}><b>c</b></span>",
            spans.revealed, spans.revealed
        )));
        assert!(revealed.contains(&format!(
            "<span {}><a href=\"{PERSON}id\" class=\"mention\"><span {}>@maya</span></a></span>",
            spans.revealed, spans.mention
        )));
        assert!(revealed.contains(&format!(
            "<span {URL_PILL}>www.caper.chat</span></a></span>"
        )));
        assert!(revealed.ends_with(&format!(" d {}e</span></a>", hidden(1))));
        assert_eq!(body.plain(), format!("a {SPOILER_NAME} d {SPOILER_NAME}"));
        // Hover finds a spoiler by its byte in the label's text ("a b c
        // www.caper.chat @maya d e"), and paints its whole run.
        let none = BTreeSet::new();
        assert_eq!(body.hidden_spoiler_at(0, 0, &none), None);
        assert_eq!(body.hidden_spoiler_at(0, 26, &none), None);
        assert_eq!(body.hidden_spoiler_at(0, 2, &none), Some(0));
        assert_eq!(body.hidden_spoiler_at(0, 29, &none), Some(1));
        assert_eq!(body.hidden_spoiler_at(0, 2, &BTreeSet::from([0])), None);
        assert_eq!(body.spoiler_range(0, 0), Some(2..26));
        assert_eq!(body.spoiler_range(0, 1), Some(29..30));
    }

    /// Consecutive quoted lines are one block, which takes the line break on
    /// each side of it.
    #[test]
    fn quoted_lines_form_blocks() {
        let body = Body::message("before\n> one\n> **two**\nafter\n\n> again", &[]);
        assert_eq!(
            body.blocks(&BTreeSet::new()),
            [
                (false, "before".to_owned()),
                (true, "one\n<b>two</b>".to_owned()),
                (false, "after\n".to_owned()),
                (true, "again".to_owned()),
            ]
        );
        assert_eq!(body.plain(), "before\none\ntwo\nafter\n\nagain");
        // `>` without text after it is not a quote.
        assert_eq!(message("> \n>", &[]), "&gt; \n&gt;");
    }
}
