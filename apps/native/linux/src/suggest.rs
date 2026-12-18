//! A composer's `:` emoji and `@` mention suggestions: one popup above the
//! composer, as on the egui desktop. Arrows move the highlight, Enter or Tab
//! accepts it without sending, Escape dismisses it for that token, and a
//! click accepts a row. The grammar and ranking live in `caper_client`.

use crate::images::{Avatar, AvatarView, Images};
use crate::ui::{Composer, label};
use caper_client::emoji::{self, Entry};
use caper_client::mentions::{self, Candidate, Person, Specials};
use gtk::{gdk, glib, prelude::*};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// The composer token that opens suggestions; at most one kind is active.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Emoji(emoji::Token),
    Mention(mentions::Token),
}

impl Token {
    fn at(text: &str, caret: usize) -> Option<Self> {
        emoji::token(text, caret)
            .map(Self::Emoji)
            .or_else(|| mentions::token(text, caret).map(Self::Mention))
    }

    fn end(&self) -> usize {
        match self {
            Self::Emoji(token) => token.end,
            Self::Mention(token) => token.end,
        }
    }

    fn insert(&self, text: &str, choice: &Choice) -> Option<(String, usize)> {
        match (self, choice) {
            (Self::Emoji(token), Choice::Emoji(entry)) => emoji::insert(text, token, &entry.emoji),
            (Self::Mention(token), Choice::Mention(candidate)) => {
                mentions::insert(text, token, candidate.name())
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
enum Choice {
    Emoji(&'static Entry),
    Mention(Candidate),
}

#[derive(Default)]
struct State {
    token: Option<Token>,
    choices: Vec<Choice>,
    selected: usize,
    /// Escape hides the token ending at this caret in this text.
    dismissed: Option<(String, usize)>,
    rows: Vec<gtk::Box>,
    /// Whether any `@mention` tag is currently applied in the buffer.
    has_mention_tags: bool,
    /// Last `(text, caret, has_selection, focused)` processed so back-to-back
    /// `changed` + `cursor-position` signals don't duplicate work.
    last_refresh: Option<(String, usize, bool, bool)>,
}

/// One composer's popup. `people` answers who `@` can suggest now.
pub struct Popup {
    popover: gtk::Popover,
    list: gtk::Box,
    view: gtk::TextView,
    field: gtk::Widget,
    images: Rc<Images>,
    /// `None` while the app is busy: the popup refreshes once it is idle.
    people: Box<dyn Fn() -> Option<(Vec<Person>, Specials)>>,
    state: RefCell<State>,
    /// The composer's highlighted complete mentions.
    tag: gtk::TextTag,
}

impl Popup {
    pub fn new(
        composer: &Composer,
        images: Rc<Images>,
        people: impl Fn() -> Option<(Vec<Person>, Specials)> + 'static,
    ) -> Rc<Self> {
        let popover = gtk::Popover::new();
        popover.set_autohide(false);
        popover.set_has_arrow(false);
        popover.set_can_focus(false);
        popover.set_position(gtk::PositionType::Top);
        popover.add_css_class("suggestions");
        crate::ui::track_hover(&popover, |widget| widget.has_css_class("suggestion"));
        let list = role_box("list-box", "Suggestions");
        list.set_orientation(gtk::Orientation::Vertical);
        popover.set_child(Some(&list));
        popover.set_parent(&composer.root);
        let tag = gtk::TextTag::builder().name("mention").build();
        let theme = crate::settings::active_theme();
        tag.set_foreground(Some(&theme.text.primary));
        tag.set_background(Some("rgba(85, 122, 56, 0.28)"));
        composer.view.buffer().tag_table().add(&tag);
        let popup = Rc::new(Self {
            popover,
            list,
            view: composer.view.clone(),
            field: composer
                .view
                .parent()
                .and_then(|scroller| scroller.parent())
                .unwrap_or_else(|| composer.view.clone().upcast()),
            images,
            people: Box::new(people),
            state: RefCell::default(),
            tag,
        });
        let buffer = composer.view.buffer();
        let weak = Rc::downgrade(&popup);
        buffer.connect_changed(move |_| {
            if let Some(popup) = weak.upgrade() {
                popup.state.borrow_mut().last_refresh = None;
                popup.refresh();
            }
        });
        let weak = Rc::downgrade(&popup);
        buffer.connect_notify_local(Some("cursor-position"), move |_, _| {
            if let Some(popup) = weak.upgrade() {
                popup.refresh();
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(&popup);
        focus.connect_leave(move |_| {
            if let Some(popup) = weak.upgrade() {
                popup.hide();
            }
        });
        composer.view.add_controller(focus);
        popup
    }

    /// Re-applies active theme colors to the composer's `@mention` highlight tag.
    pub fn apply_theme(&self) {
        let theme = crate::settings::active_theme();
        self.tag.set_foreground(Some(&theme.text.primary));
    }

    fn text(&self) -> String {
        let buffer = self.view.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string()
    }

    pub fn hide(&self) {
        let mut state = self.state.borrow_mut();
        state.token = None;
        state.last_refresh = None;
        self.popover.popdown();
    }

    /// Recomputes the token at the caret and redraws the popup.
    pub fn refresh(self: &Rc<Self>) {
        let buffer = self.view.buffer();
        let text = self.text();
        let caret = usize::try_from(buffer.cursor_position()).unwrap_or_default();
        let has_selection = buffer.has_selection();
        let focused = self.view.has_focus();
        {
            let state = self.state.borrow();
            if state.last_refresh.as_ref().is_some_and(|(t, c, s, f)| {
                *t == text && *c == caret && *s == has_selection && *f == focused
            }) {
                return;
            }
        }
        let has_at = text.contains('@');
        let had_tags = self.state.borrow().has_mention_tags;
        let maybe_people = if has_at {
            let Some(result) = (self.people)() else {
                let popup = self.clone();
                glib::idle_add_local_once(move || popup.refresh());
                return;
            };
            let applied = self.highlight(&text, &result.0, result.1);
            self.state.borrow_mut().has_mention_tags = applied;
            Some(result)
        } else {
            if had_tags {
                buffer.remove_tag(&self.tag, &buffer.start_iter(), &buffer.end_iter());
                self.state.borrow_mut().has_mention_tags = false;
            }
            None
        };
        let mut state = self.state.borrow_mut();
        state.last_refresh = Some((text.clone(), caret, has_selection, focused));
        if let Some((dismissed, at)) = &state.dismissed
            && (*dismissed != text || *at != caret || has_selection)
        {
            state.dismissed = None;
        }
        let token = (!has_selection && focused)
            .then(|| Token::at(&text, caret))
            .flatten()
            .filter(|token| state.dismissed.as_ref() != Some(&(text.clone(), token.end())));
        let choices: Vec<Choice> = match &token {
            Some(Token::Emoji(token)) => emoji::suggestions(&token.query)
                .into_iter()
                .map(Choice::Emoji)
                .collect(),
            Some(Token::Mention(token)) => match &maybe_people {
                Some((people, specials)) => mentions::suggestions(people, *specials, &token.query)
                    .into_iter()
                    .map(Choice::Mention)
                    .collect(),
                None => Vec::new(),
            },
            None => Vec::new(),
        };
        if token != state.token {
            state.selected = 0;
        }
        let mention = matches!(token, Some(Token::Mention(_)));
        state.token = token;
        if choices.is_empty() {
            state.choices.clear();
            drop(state);
            self.popover.popdown();
            return;
        }
        state.selected = state.selected.min(choices.len() - 1);
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let parent = self
            .popover
            .parent()
            .map(|parent| parent.width())
            .unwrap_or(400);
        let width = if mention {
            parent - 12
        } else {
            parent.min(272) - 12
        };
        let _warm = self
            .images
            .warm_emoji(choices.iter().filter_map(|choice| match choice {
                Choice::Emoji(entry) => Some(*entry),
                Choice::Mention(_) => None,
            }));
        state.rows = choices
            .iter()
            .enumerate()
            .map(|(index, choice)| {
                let row = self.row(choice, width);
                let click = gtk::GestureClick::new();
                let weak = Rc::downgrade(self);
                click.connect_released(move |_, _, _, _| {
                    if let Some(popup) = weak.upgrade() {
                        popup.accept(Some(index));
                    }
                });
                row.add_controller(click);
                let motion = gtk::EventControllerMotion::new();
                let weak = Rc::downgrade(self);
                motion.connect_motion(move |_, _, _| {
                    if let Some(popup) = weak.upgrade() {
                        popup.select(index);
                    }
                });
                row.add_controller(motion);
                self.list.append(&row);
                row
            })
            .collect();
        state.choices = choices;
        let selected = state.selected;
        drop(state);
        self.select(selected);
        // Mentions span the composer; emoji start at the field's left edge.
        let left = if mention {
            0
        } else {
            self.field
                .compute_point(
                    &self.popover.parent().expect("popover has a parent"),
                    &gtk::graphene::Point::zero(),
                )
                .map_or(0, |point| point.x() as i32)
        };
        self.popover
            .set_pointing_to(Some(&gdk::Rectangle::new(left, 0, width + 12, 1)));
        crate::ui::hands(&self.popover);
        crate::ui::arrive(&self.popover);
        self.popover.popup();
    }

    fn row(&self, choice: &Choice, width: i32) -> gtk::Box {
        // As web's listbox: each row is an option named by what it shows.
        let name = match choice {
            Choice::Emoji(entry) => format!(":{}:", entry.name.replace(' ', "_")),
            Choice::Mention(Candidate::Person(person)) => {
                format!("{}, @{}", person.display_name, person.username)
            }
            Choice::Mention(Candidate::Everyone) => "@everyone".into(),
            Choice::Mention(Candidate::Here) => "@here".into(),
            Choice::Mention(Candidate::Feedback(name)) => format!("@{name}"),
        };
        let row = role_box("option", &name);
        row.set_spacing(12);
        row.add_css_class("suggestion");
        row.set_size_request(width, 44);
        let (title, detail) = match choice {
            Choice::Emoji(entry) => {
                row.append(&self.images.emoji_image(entry, 24));
                let name = label(&format!(":{}:", entry.name.replace(' ', "_")), &[]);
                name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                row.append(&name);
                return row;
            }
            Choice::Mention(Candidate::Person(person)) => {
                let view = AvatarView::new(24, false);
                view.set(
                    &self.images,
                    &Avatar::new(
                        &person.display_name,
                        person.avatar_id,
                        &person.avatar_asset,
                        &person.avatar_url,
                    ),
                );
                view.root.set_valign(gtk::Align::Center);
                row.append(&view.root);
                (
                    person.display_name.clone(),
                    if person.invited {
                        format!("@{} · Already invited", person.username)
                    } else {
                        format!("@{}", person.username)
                    },
                )
            }
            Choice::Mention(Candidate::Everyone) => {
                row.append(&at_sign());
                ("@everyone".into(), "Everyone in this channel".into())
            }
            Choice::Mention(Candidate::Here) => {
                row.append(&at_sign());
                ("@here".into(), "Everyone online in this channel".into())
            }
            Choice::Mention(Candidate::Feedback(name)) => {
                row.append(&at_sign());
                (format!("@{name}"), mentions::FEEDBACK_LABEL.into())
            }
        };
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        for (value, classes) in [(title, &[][..]), (detail, &["muted", "small"][..])] {
            let line = label(&value, classes);
            line.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.append(&line);
        }
        row.append(&text);
        row
    }

    fn select(&self, index: usize) {
        let mut state = self.state.borrow_mut();
        state.selected = index;
        for (position, row) in state.rows.iter().enumerate() {
            if position == index {
                row.add_css_class("selected");
            } else {
                row.remove_css_class("selected");
            }
        }
    }

    /// The composer's key, while the popup shows: whether it was handled.
    pub fn key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
        let (count, selected) = {
            let state = self.state.borrow();
            (state.choices.len(), state.selected)
        };
        if count == 0 || !self.popover.is_visible() || !modifiers.is_empty() {
            return false;
        }
        match key {
            gdk::Key::Down | gdk::Key::KP_Down => self.select((selected + 1) % count),
            gdk::Key::Up | gdk::Key::KP_Up => self.select((selected + count - 1) % count),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::Tab => self.accept(None),
            gdk::Key::Escape => {
                let text = self.text();
                let mut state = self.state.borrow_mut();
                state.dismissed = state.token.as_ref().map(|token| (text, token.end()));
                drop(state);
                self.hide();
            }
            _ => return false,
        }
        true
    }

    /// Inserts the chosen row (`None`: the highlighted one).
    fn accept(self: &Rc<Self>, index: Option<usize>) {
        let text = self.text();
        let inserted = {
            let state = self.state.borrow();
            let choice = state.choices.get(index.unwrap_or(state.selected));
            state
                .token
                .as_ref()
                .zip(choice)
                .and_then(|(token, choice)| token.insert(&text, choice))
        };
        let Some((value, caret)) = inserted else {
            return;
        };
        let popup = self.clone();
        // Not inside the click's or key's own handler: the buffer change
        // re-enters `refresh`.
        glib::idle_add_local_once(move || {
            let buffer = popup.view.buffer();
            buffer.set_text(&value);
            let caret = i32::try_from(caret).unwrap_or(i32::MAX);
            buffer.place_cursor(&buffer.iter_at_offset(caret));
            popup.view.grab_focus();
            popup.hide();
        });
    }

    /// Tints complete mentions of people this composer knows.
    fn highlight(&self, text: &str, people: &[Person], specials: Specials) -> bool {
        let buffer = self.view.buffer();
        buffer.remove_tag(&self.tag, &buffer.start_iter(), &buffer.end_iter());
        let mut applied = false;
        for Range { start, end } in mentions::draft_highlights(text, people, specials) {
            let offset = |byte: usize| i32::try_from(text[..byte].chars().count()).unwrap_or(0);
            buffer.apply_tag(
                &self.tag,
                &buffer.iter_at_offset(offset(start)),
                &buffer.iter_at_offset(offset(end)),
            );
            applied = true;
        }
        applied
    }
}

fn at_sign() -> gtk::Label {
    let at = label("@", &["muted"]);
    at.set_size_request(24, 24);
    at
}

/// A box with the accessible `role` and name `name`.
fn role_box(role: &str, name: &str) -> gtk::Box {
    let xml = format!(
        "<interface><object class=\"GtkBox\" id=\"widget\"><property name=\"accessible-role\">{role}</property><accessibility><property name=\"label\">{}</property></accessibility></object></interface>",
        glib::markup_escape_text(name)
    );
    gtk::Builder::from_string(&xml)
        .object("widget")
        .expect("a GTK box")
}
