//! Custom emoji (`caper_client::custom_emoji`): the reaction pickers'
//! catalog, the **Add emoji** dialog, and Manage space → **Emoji**, where a
//! space's emoji are listed with who added each, renamed and removed. A
//! child of `app`.

use super::App;
use super::admin::{actions, button, heading, hint};
use crate::images::{Avatar, AvatarView};
use crate::ui::label;
use caper_client::custom_emoji::{self as custom, Operation, Outcome, SpaceEmojiList};
use caper_client::pictures::Prepared;
use caper_client::worker::Command;
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// The open Add emoji dialog and the shown Emoji section.
#[derive(Default)]
pub(super) struct EmojiUi {
    add: Option<AddDialog>,
    section: Option<Section>,
    /// Fences preparing: only the latest picked file counts.
    request: u64,
}

type IntroKey = (Option<(String, String, bool)>, bool);

struct AddDialog {
    window: gtk::Window,
    intro: gtk::Box,
    intro_key: Option<IntroKey>,
    choose: gtk::Button,
    preview: gtk::Image,
    name: gtk::Entry,
    spaces: gtk::Box,
    selected_space: Rc<RefCell<Option<String>>>,
    chooser_key: Vec<(String, String, bool)>,
    error: gtk::Label,
    save: gtk::Button,
    /// The space asked for when it opened.
    initial: Option<String>,
    picture: Option<Arc<Prepared>>,
    /// An upload kept after a name clash (picture, space, asset), so only
    /// the name is sent again.
    uploaded: Option<(Arc<Prepared>, String, String)>,
    preparing: bool,
    saving: bool,
}

/// Each emoji (id, name, picture ready), emoji sharing flag, the one being
/// renamed and the one asking to be removed, and whether a change is on its way.
type Drawn = (
    Vec<(String, String, bool)>,
    bool,
    bool,
    Option<String>,
    Option<String>,
    bool,
);

struct Section {
    space: String,
    add: gtk::Button,
    guide: gtk::Label,
    sharing_row: gtk::Box,
    sharing_switch: gtk::Switch,
    syncing_switch: Rc<Cell<bool>>,
    error: gtk::Label,
    list: gtk::Box,
    loaded: Option<SpaceEmojiList>,
    editing: Option<String>,
    draft: String,
    confirming: Option<String>,
    pending: bool,
    /// What the list last drew, so a picture arriving redraws it once.
    shown: Option<Drawn>,
}

impl App {
    fn send_emoji(&self, operation: Operation) {
        let state = self.state.borrow();
        let Some(token) = state.token.clone() else {
            return;
        };
        self.worker.send(Command::Emoji {
            epoch: state.epoch,
            token,
            operation,
        });
    }

    /// What a reaction picker adds: your spaces' emoji (loaded again as it
    /// opens; the last list shows meanwhile) and Add emoji, which goes to
    /// `here`, the message's space, when you may add there.
    pub(super) fn reaction_custom(self: &Rc<Self>, here: Option<String>) -> crate::picker::Custom {
        self.send_emoji(Operation::Catalog);
        let weak = Rc::downgrade(self);
        let weak_search = Rc::downgrade(self);
        let here_search = here.clone();
        let space_id = here.clone();
        crate::picker::Custom {
            space_id,
            add: Rc::new(move |shown| {
                if let Some(app) = weak.upgrade() {
                    let spaces = custom::catalog().unwrap_or_default();
                    app.open_add_emoji(custom::add_space(
                        &spaces,
                        here.as_deref(),
                        shown.as_deref(),
                    ));
                }
            }),
            search: Rc::new(move |query| {
                if let Some(app) = weak_search.upgrade() {
                    app.send_emoji(Operation::Search {
                        query,
                        space: here_search.clone(),
                    });
                }
            }),
        }
    }

    /// The custom emoji worker answered.
    pub(super) fn emoji_outcome(self: &Rc<Self>, outcome: Outcome) {
        match outcome {
            Outcome::Catalog(Ok(spaces)) => {
                custom::set_catalog(spaces);
                crate::picker::refresh();
                self.render_add_emoji();
            }
            // Failure: no custom categories, or the last list.
            Outcome::Catalog(Err(_)) => {}
            Outcome::Search { query, ids } => {
                crate::picker::set_semantic_search(query, ids);
            }
            Outcome::Space { space, result } => {
                if let Some(section) = self.emoji_ui.borrow_mut().section.as_mut()
                    && section.space == space
                {
                    match result {
                        Ok(list) => {
                            section.loaded = Some(list);
                            section.error.set_visible(false);
                        }
                        Err(error) => {
                            section.error.set_label(&error);
                            section.error.set_visible(true);
                        }
                    }
                }
                self.render_emoji_section();
            }
            Outcome::Prepared { request, result } => {
                let mut ui = self.emoji_ui.borrow_mut();
                if request != ui.request {
                    return;
                }
                let Some(add) = ui.add.as_mut() else { return };
                add.preparing = false;
                let mut suggested = None;
                match result {
                    Ok(picked) => {
                        add.error.set_visible(false);
                        let first = picked
                            .preview
                            .as_ref()
                            .and_then(|frames| frames.first())
                            .and_then(|(image, _)| crate::media::texture(image));
                        add.preview.set_paintable(first.as_ref());
                        if add.name.text().trim().is_empty() {
                            suggested = Some((add.name.clone(), picked.name));
                        }
                        add.picture = Some(picked.picture);
                    }
                    Err(error) => {
                        add.error.set_label(&error);
                        add.error.set_visible(true);
                    }
                }
                drop(ui);
                // Outside the borrow: typing into the field renders the dialog.
                if let Some((field, name)) = suggested {
                    field.set_text(&name);
                }
                self.render_add_emoji();
            }
            Outcome::Added {
                space,
                uploaded,
                result,
            } => {
                let mut ui = self.emoji_ui.borrow_mut();
                let mut close = None;
                if let Some(add) = ui.add.as_mut() {
                    add.saving = false;
                    add.uploaded = uploaded.and_then(|asset| {
                        add.picture
                            .clone()
                            .map(|picture| (picture, space.clone(), asset))
                    });
                    match &result {
                        Ok(_) => close = Some(add.window.clone()),
                        Err(error) => {
                            add.error.set_label(error);
                            add.error.set_visible(true);
                        }
                    }
                }
                let reload = result.is_ok()
                    && ui
                        .section
                        .as_ref()
                        .is_some_and(|section| section.space == space);
                drop(ui);
                if let Some(window) = close {
                    window.close();
                }
                if result.is_ok() {
                    crate::picker::refresh();
                    self.send_emoji(Operation::Catalog);
                }
                if reload {
                    self.send_emoji(Operation::Space(space));
                }
                self.render_add_emoji();
            }
            Outcome::Changed { space, result } => {
                if let Some(section) = self.emoji_ui.borrow_mut().section.as_mut()
                    && section.space == space
                {
                    section.pending = false;
                    match result {
                        Ok(()) => {
                            section.editing = None;
                            section.confirming = None;
                        }
                        Err(error) => {
                            section.error.set_label(&error);
                            section.error.set_visible(true);
                        }
                    }
                }
                self.send_emoji(Operation::Space(space));
                self.send_emoji(Operation::Catalog);
                self.render_emoji_section();
            }
        }
    }

    /// Signed out, or the account changed: nothing of the last one stays.
    pub(super) fn forget_emoji(&self) {
        custom::clear();
        let add = {
            let mut ui = self.emoji_ui.borrow_mut();
            ui.section = None;
            ui.add.take()
        };
        if let Some(add) = add {
            add.window.close();
        }
    }

    // ---- Add emoji ----------------------------------------------------------

    /// Opens Add emoji, with `space` chosen when given.
    pub(super) fn open_add_emoji(self: &Rc<Self>, space: Option<String>) {
        if let Some(add) = self.emoji_ui.borrow().add.as_ref() {
            add.window.present();
            return;
        }
        self.send_emoji(Operation::Catalog);
        let (window, root, _) = self.admin_shell(custom::TITLE, 400);
        let intro = gtk::Box::new(gtk::Orientation::Vertical, 0);
        intro.append(&hint(custom::DESCRIPTION));
        root.append(&intro);

        root.append(&heading(custom::CHOOSE_STEP));
        let picture_card = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        picture_card.add_css_class("add-emoji-picture-card");
        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        frame.add_css_class("add-emoji-preview");
        frame.set_valign(gtk::Align::Center);
        let preview: gtk::Image = crate::app::named("GtkImage", "Preview");
        preview.set_pixel_size(76);
        preview.set_hexpand(true);
        preview.set_vexpand(true);
        frame.append(&preview);
        picture_card.append(&frame);
        let meta = gtk::Box::new(gtk::Orientation::Vertical, 10);
        meta.set_valign(gtk::Align::Center);
        meta.set_hexpand(true);
        let picture_hint = hint(custom::CHOOSE_HINT);
        picture_hint.add_css_class("add-emoji-hint");
        meta.append(&picture_hint);
        let choose = button("Choose picture", "");
        choose.set_halign(gtk::Align::Start);
        meta.append(&choose);
        picture_card.append(&meta);
        root.append(&picture_card);

        let name_label = heading(custom::NAME_STEP);
        root.append(&name_label);
        let name_line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        name_line.add_css_class("token-field");
        name_line.add_css_class("add-emoji-name");
        name_line.append(&label(":", &["muted"]));
        let name = gtk::Entry::new();
        name.set_placeholder_text(Some(custom::NAME_PLACEHOLDER));
        name.set_max_length(34);
        name.set_hexpand(true);
        name.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
        name_label.set_mnemonic_widget(Some(&name));
        name_line.append(&name);
        name_line.append(&label(":", &["muted"]));
        root.append(&name_line);
        let spaces = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.append(&spaces);
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_xalign(0.0);
        error.set_visible(false);
        root.append(&error);
        let cancel = button("Cancel", "");
        let save = button("Save", "primary");
        root.append(&actions(&cancel, &save));
        window.set_child(Some(&root));

        let weak = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let app = Rc::downgrade(self);
        choose.connect_clicked(move |_| {
            if let Some(app) = app.upgrade() {
                app.choose_emoji_picture();
            }
        });
        let app = Rc::downgrade(self);
        save.connect_clicked(move |_| {
            if let Some(app) = app.upgrade() {
                app.save_emoji();
            }
        });
        let app = Rc::downgrade(self);
        name.connect_activate(move |_| {
            if let Some(app) = app.upgrade() {
                app.save_emoji();
            }
        });
        let app = Rc::downgrade(self);
        name.connect_changed(move |entry| {
            // Formatted as typed, like a channel name; setting it runs this again.
            let text = entry.text();
            let typed = custom::typed_name(&text);
            if typed != text {
                entry.set_text(&typed);
                entry.set_position(-1);
                return;
            }
            let Some(app) = app.upgrade() else { return };
            if let Ok(ui) = app.emoji_ui.try_borrow()
                && let Some(add) = ui.add.as_ref()
            {
                add.error.set_visible(false);
            }
            glib::idle_add_local_once(move || app.render_add_emoji());
        });
        let app = Rc::downgrade(self);
        let closing = window.clone();
        window.connect_close_request(move |_| {
            if let Some(app) = app.upgrade() {
                let mut ui = app.emoji_ui.borrow_mut();
                if ui.add.as_ref().is_some_and(|add| add.window == closing) {
                    ui.add = None;
                }
            }
            glib::Propagation::Proceed
        });
        self.emoji_ui.borrow_mut().add = Some(AddDialog {
            window: window.clone(),
            intro,
            intro_key: None,
            choose: choose.clone(),
            preview,
            name,
            spaces,
            selected_space: Rc::new(RefCell::new(space.clone())),
            chooser_key: Vec::new(),
            error,
            save,
            initial: space,
            picture: None,
            uploaded: None,
            preparing: false,
            saving: false,
        });
        self.render_add_emoji();
        window.present();
        choose.grab_focus();
    }

    /// The description (naming the space with its icon when known), the
    /// space chooser (shown only when the space isn't known and more than
    /// one allows adding), and what can be pressed now.
    pub(super) fn render_add_emoji(self: &Rc<Self>) {
        let mut ui = self.emoji_ui.borrow_mut();
        let Some(add) = ui.add.as_mut() else { return };
        let spaces = custom::catalog().unwrap_or_default();
        let allowed: Vec<_> = custom::creatable(&spaces);
        let known = add
            .initial
            .as_deref()
            .and_then(|id| allowed.iter().find(|space| space.id == id).copied());
        let target = known.or_else(|| (allowed.len() == 1).then(|| allowed[0]));
        let chosen = target.or_else(|| {
            let selected = add.selected_space.borrow();
            selected
                .as_deref()
                .and_then(|id| allowed.iter().find(|space| space.id == id).copied())
                .or_else(|| allowed.first().copied())
        });
        let chosen_sharing = chosen.is_some_and(|space| space.emoji_sharing);
        let next_intro = Some((
            target.map(|space| {
                let avatar = Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url);
                (
                    space.id.clone(),
                    space.name.clone(),
                    self.images.picture_ready(&avatar),
                )
            }),
            chosen_sharing,
        ));
        if add.intro_key != next_intro {
            add.intro_key = next_intro;
            super::clear(&add.intro);
            if let Some(space) = target {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                row.add_css_class("add-emoji-target-row");
                row.set_valign(gtk::Align::Center);
                let tile = AvatarView::new(22, false);
                tile.set(
                    &self.images,
                    &Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url),
                );
                tile.root.set_valign(gtk::Align::Center);
                row.append(&tile.root);
                let text = gtk::Label::new(None);
                let scope = if space.emoji_sharing {
                    "can react with it, anywhere in Caper."
                } else {
                    "can react with it in this space."
                };
                text.set_markup(&format!(
                    "Everyone in <b>{}</b> {scope}",
                    glib::markup_escape_text(&space.name)
                ));
                text.set_wrap(true);
                text.set_xalign(0.0);
                text.set_valign(gtk::Align::Center);
                text.set_hexpand(true);
                text.add_css_class("muted");
                row.append(&text);
                add.intro.append(&row);
            } else {
                add.intro.append(&hint(if chosen_sharing {
                    custom::DESCRIPTION_SHARED
                } else {
                    custom::DESCRIPTION
                }));
            }
        }
        let show_chooser = known.is_none() && allowed.len() > 1;
        if show_chooser {
            let mut selected = add.selected_space.borrow_mut();
            if !selected
                .as_deref()
                .is_some_and(|id| allowed.iter().any(|space| space.id == id))
            {
                *selected = allowed.first().map(|space| space.id.clone());
            }
            let current = selected.clone();
            drop(selected);
            let next_chooser: Vec<(String, String, bool)> = allowed
                .iter()
                .map(|space| {
                    let avatar = Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url);
                    (
                        space.id.clone(),
                        space.name.clone(),
                        self.images.picture_ready(&avatar),
                    )
                })
                .collect();
            if add.chooser_key != next_chooser {
                add.chooser_key = next_chooser;
                super::clear(&add.spaces);
                let step = heading(custom::SPACE_STEP);
                add.spaces.append(&step);
                let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
                card.add_css_class("add-emoji-spaces");
                let mut first_radio: Option<gtk::CheckButton> = None;
                for space in &allowed {
                    let radio = gtk::CheckButton::new();
                    radio.add_css_class("add-emoji-space-option");
                    if let Some(group) = first_radio.as_ref() {
                        radio.set_group(Some(group));
                    } else {
                        first_radio = Some(radio.clone());
                    }
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    row.set_valign(gtk::Align::Center);
                    let tile = AvatarView::new(22, false);
                    tile.set(
                        &self.images,
                        &Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url),
                    );
                    tile.root.set_valign(gtk::Align::Center);
                    row.append(&tile.root);
                    let title = label(&space.name, &[]);
                    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    title.set_xalign(0.0);
                    title.set_hexpand(true);
                    row.append(&title);
                    radio.set_child(Some(&row));
                    radio.set_active(current.as_deref() == Some(space.id.as_str()));
                    let selected_space = add.selected_space.clone();
                    let id = space.id.clone();
                    let weak_app = Rc::downgrade(self);
                    radio.connect_toggled(move |button| {
                        if button.is_active() {
                            *selected_space.borrow_mut() = Some(id.clone());
                            if let Some(app) = weak_app.upgrade() {
                                app.render_add_emoji();
                            }
                        }
                    });
                    card.append(&radio);
                }
                add.spaces.append(&card);
            }
            add.spaces.set_sensitive(!add.saving);
        } else if !add.chooser_key.is_empty() || add.spaces.first_child().is_some() {
            add.chooser_key.clear();
            super::clear(&add.spaces);
        }
        let busy = add.preparing || add.saving;
        add.choose.set_sensitive(!busy);
        add.choose.set_label(if add.preparing {
            "Preparing…"
        } else if add.picture.is_some() {
            "Choose another"
        } else {
            "Choose picture"
        });
        add.save
            .set_label(if add.saving { "Saving…" } else { "Save" });
        add.save.set_sensitive(
            !busy
                && add.picture.is_some()
                && !add.name.text().trim().is_empty()
                && !allowed.is_empty(),
        );
        add.name.set_sensitive(!add.saving);
    }

    fn choose_emoji_picture(self: &Rc<Self>) {
        if self.chooser.borrow().is_some() {
            return;
        }
        let parent = self
            .emoji_ui
            .borrow()
            .add
            .as_ref()
            .map(|add| add.window.clone());
        #[allow(deprecated)]
        let dialog = gtk::FileChooserNative::new(
            Some("Choose a picture"),
            parent.as_ref(),
            gtk::FileChooserAction::Open,
            Some("Choose"),
            Some("Cancel"),
        );
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Pictures"));
        for extension in caper_client::pictures::PICKER_EXTENSIONS {
            filter.add_suffix(extension);
        }
        #[allow(deprecated)]
        dialog.add_filter(&filter);
        let app = self.clone();
        #[allow(deprecated)]
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept
                && let Some(path) = dialog.file().and_then(|file| file.path())
            {
                app.prepare_emoji(path);
            }
            dialog.destroy();
            app.chooser.replace(None);
        });
        #[allow(deprecated)]
        dialog.show();
        self.chooser.replace(Some(dialog));
    }

    fn prepare_emoji(self: &Rc<Self>, path: PathBuf) {
        let request = {
            let mut ui = self.emoji_ui.borrow_mut();
            ui.request += 1;
            let request = ui.request;
            let Some(add) = ui.add.as_mut() else { return };
            add.preparing = true;
            add.error.set_visible(false);
            request
        };
        self.render_add_emoji();
        self.send_emoji(Operation::Prepare {
            request,
            path,
            animate: crate::images::motion(),
        });
    }

    fn save_emoji(self: &Rc<Self>) {
        let operation = {
            let mut ui = self.emoji_ui.borrow_mut();
            let Some(add) = ui.add.as_mut() else { return };
            if add.saving || add.preparing {
                return;
            }
            let name = custom::normalized_name(&add.name.text());
            let spaces = custom::catalog().unwrap_or_default();
            let allowed = custom::creatable(&spaces);
            let chosen = add
                .initial
                .clone()
                .filter(|id| allowed.iter().any(|space| space.id == *id))
                .or_else(|| {
                    add.selected_space
                        .borrow()
                        .clone()
                        .filter(|id| allowed.iter().any(|space| space.id == *id))
                })
                .or_else(|| allowed.first().map(|space| space.id.clone()));
            let failure = match (&add.picture, chosen) {
                (None, _) => Err(custom::CHOOSE_FIRST),
                _ if !custom::valid_name(&name) => Err(custom::NAME_RULE),
                (_, None) => Err(custom::NO_SPACE),
                (Some(picture), Some(space)) => Ok((picture.clone(), space)),
            };
            match failure {
                Err(message) => {
                    add.error.set_label(message);
                    add.error.set_visible(true);
                    return;
                }
                Ok((picture, space)) => {
                    add.saving = true;
                    add.error.set_visible(false);
                    let uploaded = add
                        .uploaded
                        .as_ref()
                        .filter(|(kept, kept_space, _)| {
                            Arc::ptr_eq(kept, &picture) && *kept_space == space
                        })
                        .map(|(_, _, asset)| asset.clone());
                    Operation::Add {
                        space,
                        picture,
                        uploaded,
                        name,
                    }
                }
            }
        };
        self.render_add_emoji();
        self.send_emoji(operation);
    }

    // ---- Manage space → Emoji ------------------------------------------------

    /// The Emoji section of Manage space for `space`, loading its list.
    pub(super) fn build_emoji_section(self: &Rc<Self>, body: &gtk::Box, space: &str) {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = heading(custom::SECTION_TITLE);
        title.set_hexpand(true);
        title.set_xalign(0.0);
        top.append(&title);
        let add = button(custom::TITLE, "");
        add.set_visible(false);
        top.append(&add);
        body.append(&top);
        let guide = hint(custom::SECTION_DESCRIPTION);
        body.append(&guide);
        let sharing_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        sharing_row.add_css_class("space-emoji-row");
        let sharing_label = label(custom::SHARING_LABEL, &[]);
        sharing_label.set_wrap(true);
        sharing_label.set_xalign(0.0);
        sharing_label.set_hexpand(true);
        let sharing_switch = gtk::Switch::new();
        sharing_switch.set_valign(gtk::Align::Center);
        sharing_row.append(&sharing_label);
        sharing_row.append(&sharing_switch);
        sharing_row.set_visible(false);
        body.append(&sharing_row);
        let syncing_switch = Rc::new(Cell::new(false));
        {
            let (app, id, syncing) = (
                Rc::downgrade(self),
                space.to_owned(),
                syncing_switch.clone(),
            );
            sharing_switch.connect_active_notify(move |sw| {
                if syncing.get() {
                    return;
                }
                let next = sw.is_active();
                if let Some(app) = app.upgrade() {
                    let send = {
                        let mut ui = app.emoji_ui.borrow_mut();
                        if let Some(section) = ui.section.as_mut()
                            && section.space == id
                            && !section.pending
                        {
                            section.pending = true;
                            section.error.set_visible(false);
                            true
                        } else {
                            false
                        }
                    };
                    if send {
                        app.send_emoji(Operation::SetSharing {
                            space: id.clone(),
                            emoji_sharing: next,
                        });
                        app.render_emoji_section();
                    }
                }
            });
        }
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_xalign(0.0);
        error.set_visible(false);
        body.append(&error);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.append(&list);
        let (app, id) = (Rc::downgrade(self), space.to_owned());
        add.connect_clicked(move |_| {
            if let Some(app) = app.upgrade() {
                app.open_add_emoji(Some(id.clone()));
            }
        });
        self.emoji_ui.borrow_mut().section = Some(Section {
            space: space.to_owned(),
            add,
            guide,
            sharing_row,
            sharing_switch,
            syncing_switch,
            error,
            list,
            loaded: None,
            editing: None,
            draft: String::new(),
            confirming: None,
            pending: false,
            shown: None,
        });
        self.send_emoji(Operation::Space(space.to_owned()));
    }

    /// Draws the section's list from the last load; a picture arriving
    /// redraws it.
    pub(super) fn render_emoji_section(self: &Rc<Self>) {
        let me = self
            .state
            .borrow()
            .account
            .as_ref()
            .map(|account| account.id.clone());
        let mut ui = self.emoji_ui.borrow_mut();
        let Some(section) = ui.section.as_mut() else {
            return;
        };
        // Manage space closed: the section went with it.
        if section.list.root().is_none() {
            ui.section = None;
            return;
        }
        let Some(list) = section.loaded.clone() else {
            return;
        };
        section.add.set_visible(list.can_create);
        section.guide.set_label(if list.emoji_sharing {
            custom::SECTION_DESCRIPTION_SHARED
        } else {
            custom::SECTION_DESCRIPTION
        });
        section.sharing_row.set_visible(list.can_manage);
        section.syncing_switch.set(true);
        section.sharing_switch.set_active(list.emoji_sharing);
        section.sharing_switch.set_sensitive(!section.pending);
        section.syncing_switch.set(false);
        let shown = (
            list.emojis
                .iter()
                .map(|emoji| {
                    (
                        emoji.id.clone(),
                        emoji.name.clone(),
                        self.images.custom_emoji_ready(Some(&emoji.emoji())),
                    )
                })
                .collect::<Vec<_>>(),
            list.emoji_sharing,
            list.can_manage,
            section.editing.clone(),
            section.confirming.clone(),
            section.pending,
        );
        if section.shown.as_ref() == Some(&shown) {
            return;
        }
        section.shown = Some(shown);
        super::clear(&section.list);
        if list.emojis.is_empty() {
            section.list.append(&hint(custom::SECTION_EMPTY));
        }
        for emoji in &list.emojis {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.add_css_class("space-emoji-row");
            let picture =
                self.images
                    .reaction_emoji(&emoji.emoji().key(), Some(&emoji.emoji()), 32, "24pt");
            picture.set_size_request(32, 32);
            row.append(&picture);
            if section.editing.as_deref() == Some(emoji.id.as_str()) {
                let entry: gtk::Entry =
                    crate::app::named("GtkEntry", &format!("New name for :{}:", emoji.name));
                entry.set_text(&section.draft);
                entry.set_max_length(34);
                entry.set_hexpand(true);
                entry.set_sensitive(!section.pending);
                row.append(&entry);
                let save: gtk::Button = crate::app::named("GtkButton", "Save name");
                save.set_child(Some(&self.images.icon_image(
                    crate::images::Icon::Check,
                    "#b9bcbe",
                    16,
                )));
                save.add_css_class("flat");
                save.set_sensitive(!section.pending);
                let cancel: gtk::Button = crate::app::named("GtkButton", "Cancel rename");
                cancel.set_child(Some(&self.images.icon_image(
                    crate::images::Icon::Close,
                    "#b9bcbe",
                    16,
                )));
                cancel.add_css_class("flat");
                row.append(&save);
                row.append(&cancel);
                let app = Rc::downgrade(self);
                entry.connect_changed(move |entry| {
                    let text = entry.text();
                    let typed = custom::typed_name(&text);
                    if typed != text {
                        entry.set_text(&typed);
                        entry.set_position(-1);
                        return;
                    }
                    if let Some(app) = app.upgrade()
                        && let Some(section) = app.emoji_ui.borrow_mut().section.as_mut()
                    {
                        section.draft = entry.text().into();
                    }
                });
                let rename = {
                    let (app, id) = (Rc::downgrade(self), emoji.id.clone());
                    move || {
                        if let Some(app) = app.upgrade() {
                            app.rename_emoji(&id);
                        }
                    }
                };
                let again = rename.clone();
                entry.connect_activate(move |_| again());
                save.connect_clicked(move |_| rename());
                let app = Rc::downgrade(self);
                cancel.connect_clicked(move |_| {
                    if let Some(app) = app.upgrade() {
                        if let Some(section) = app.emoji_ui.borrow_mut().section.as_mut() {
                            section.editing = None;
                        }
                        app.render_emoji_section();
                    }
                });
                let focus = entry.clone();
                glib::idle_add_local_once(move || {
                    focus.grab_focus();
                });
            } else {
                let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                text.set_hexpand(true);
                let name = label(&format!(":{}:", emoji.name), &["author"]);
                name.set_xalign(0.0);
                text.append(&name);
                let by = label(&emoji.added_by(), &["muted", "small"]);
                by.set_xalign(0.0);
                text.append(&by);
                row.append(&text);
                if list.editable(emoji, me.as_deref()) {
                    if section.confirming.as_deref() == Some(emoji.id.as_str()) {
                        let remove = button("Remove", "danger");
                        remove.set_sensitive(!section.pending);
                        let (app, id) = (Rc::downgrade(self), emoji.id.clone());
                        remove.connect_clicked(move |_| {
                            if let Some(app) = app.upgrade() {
                                app.remove_emoji(&id);
                            }
                        });
                        let keep = button("Cancel", "");
                        let app = Rc::downgrade(self);
                        keep.connect_clicked(move |_| {
                            if let Some(app) = app.upgrade() {
                                if let Some(section) = app.emoji_ui.borrow_mut().section.as_mut() {
                                    section.confirming = None;
                                }
                                app.render_emoji_section();
                            }
                        });
                        row.append(&keep);
                        row.append(&remove);
                    } else {
                        for (icon, verb) in [
                            (crate::images::Icon::Pencil, "Rename"),
                            (crate::images::Icon::Trash, "Remove"),
                        ] {
                            let tool: gtk::Button =
                                crate::app::named("GtkButton", &format!("{verb} :{}:", emoji.name));
                            tool.set_child(Some(&self.images.icon_image(icon, "#b9bcbe", 16)));
                            tool.add_css_class("flat");
                            tool.set_tooltip_text(Some(verb));
                            let (app, id, name) =
                                (Rc::downgrade(self), emoji.id.clone(), emoji.name.clone());
                            tool.connect_clicked(move |_| {
                                let Some(app) = app.upgrade() else { return };
                                if let Some(section) = app.emoji_ui.borrow_mut().section.as_mut() {
                                    section.error.set_visible(false);
                                    if verb == "Rename" {
                                        section.draft.clone_from(&name);
                                        section.editing = Some(id.clone());
                                        section.confirming = None;
                                    } else {
                                        section.confirming = Some(id.clone());
                                        section.editing = None;
                                    }
                                }
                                app.render_emoji_section();
                            });
                            row.append(&tool);
                        }
                    }
                }
            }
            section.list.append(&row);
        }
    }

    fn rename_emoji(self: &Rc<Self>, id: &str) {
        let operation = {
            let mut ui = self.emoji_ui.borrow_mut();
            let Some(section) = ui.section.as_mut() else {
                return;
            };
            let name = custom::normalized_name(&section.draft);
            if !custom::valid_name(&name) {
                section.error.set_label(custom::NAME_RULE);
                section.error.set_visible(true);
                return;
            }
            section.pending = true;
            section.error.set_visible(false);
            Operation::Rename {
                space: section.space.clone(),
                id: id.to_owned(),
                name,
            }
        };
        self.send_emoji(operation);
        self.render_emoji_section();
    }

    fn remove_emoji(self: &Rc<Self>, id: &str) {
        let operation = {
            let mut ui = self.emoji_ui.borrow_mut();
            let Some(section) = ui.section.as_mut() else {
                return;
            };
            section.pending = true;
            section.error.set_visible(false);
            Operation::Remove {
                space: section.space.clone(),
                id: id.to_owned(),
            }
        };
        self.send_emoji(operation);
        self.render_emoji_section();
    }
}
